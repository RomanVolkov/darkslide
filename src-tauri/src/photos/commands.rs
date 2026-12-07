use tauri::Emitter;
use uuid::Uuid;

use darkslide_core::types::{Adjustments, ImageType};

use crate::adjustments_hash::is_user_unedited;
use crate::photos::types::{
    AcquiredPhotosImage, DownloadProgressEvent, PhotosAssetMeta, PhotosAuthStatus,
};
use crate::render;
use crate::types::{AppState, ImageOrigin, LoadProgress};
use crate::utils;

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotosSaveItem {
    pub id: String,
    pub asset_id: String,
    pub adjustments: Adjustments,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotosSaveResult {
    pub id: String,
    pub asset_id: String,
    pub committed_hash: Option<String>,
    pub error: Option<String>,
}

/// Persist adjustments respecting the image's `ImageOrigin`:
/// - `ExternalTemp`: never writes to SQLite.
/// - `Disk`: updates the existing disk record.
/// - `Photos`: lazily creates a row only on the first non-default edit. When
///   `from_preview == true` (preview render, including `showOriginal` `\`),
///   neutral/default adjustments are never written so browsing unedited Photos
///   creates zero DB rows and holding `\` never clobbers saved edits.
pub async fn persist_adjustments_for_origin(
    uid: Uuid,
    adjustments: &Adjustments,
    from_preview: bool,
    state: &AppState,
) -> Result<(), String> {
    let origin = state
        .base_images
        .lock()
        .unwrap()
        .get(&uid.to_string())
        .cloned();

    match origin {
        Some(ImageOrigin::ExternalTemp(_)) => Ok(()),
        Some(ImageOrigin::Photos { asset_id, .. }) => {
            let unedited = is_user_unedited(adjustments);
            if from_preview && unedited {
                return Ok(());
            }
            if unedited {
                // Explicit `update_adjustments` (e.g. Reset or Undo back to neutral):
                // update only if a DB record already exists; never create a row for unedited assets.
                if state
                    .db_instance
                    .find_image_by_photos_asset_id(&asset_id)
                    .await?
                    .is_some()
                {
                    state
                        .db_instance
                        .upsert_photos_image_record(uid, &asset_id, adjustments)
                        .await?;
                }
                return Ok(());
            }
            state
                .db_instance
                .upsert_photos_image_record(uid, &asset_id, adjustments)
                .await?;
            Ok(())
        }
        Some(ImageOrigin::Disk(_)) | None => {
            state.db_instance.update_adjustments(uid, adjustments).await
        }
    }
}

/// Pack a batch of PhotoKit thumbnails into a single binary payload:
/// `[count: u32 LE]` then for each item:
/// `[asset_id_len: u32 LE][asset_id_utf8][width: u32 LE][height: u32 LE][rgba_bytes...]`
/// Failed/cancelled items are encoded with `width = 0, height = 0` and empty rgba.
pub fn pack_photos_thumbnails_batch(items: &[(String, Option<(u32, u32, Vec<u8>)>)]) -> Vec<u8> {
    let total_bytes: usize = 4
        + items
            .iter()
            .map(|(aid, img)| {
                4 + aid.len() + 8 + img.as_ref().map(|(_, _, rgba)| rgba.len()).unwrap_or(0)
            })
            .sum::<usize>();
    let mut buf = Vec::with_capacity(total_bytes);
    buf.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for (aid, img) in items {
        let aid_bytes = aid.as_bytes();
        buf.extend_from_slice(&(aid_bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(aid_bytes);
        match img {
            Some((w, h, rgba)) => {
                buf.extend_from_slice(&w.to_le_bytes());
                buf.extend_from_slice(&h.to_le_bytes());
                buf.extend_from_slice(rgba);
            }
            None => {
                buf.extend_from_slice(&0u32.to_le_bytes());
                buf.extend_from_slice(&0u32.to_le_bytes());
            }
        }
    }
    buf
}

pub async fn acquire_photos_image_internal<F>(
    id: &str,
    asset_id: &str,
    is_prefetch: bool,
    on_progress: F,
    state: &AppState,
) -> Result<AcquiredPhotosImage, String>
where
    F: Fn(f64) + Send + Sync + 'static,
{
    let uid = Uuid::parse_str(id).map_err(|e| e.to_string())?;

    if !is_prefetch {
        let prev = {
            let mut active = state.active_photos_acquire.lock().unwrap();
            let old = active.take();
            *active = Some(asset_id.to_owned());
            old
        };
        if let Some(prev_aid) = prev
            && prev_aid != asset_id
        {
            state.photos_service.cancel_acquire(&prev_aid);
        }
    }

    let res = state
        .photos_service
        .acquire_asset(uid, asset_id, on_progress)
        .await;

    if !is_prefetch {
        let mut active = state.active_photos_acquire.lock().unwrap();
        if active.as_deref() == Some(asset_id) {
            *active = None;
        }
    }

    let (acquired, input) = res?;

    state.base_images.lock().unwrap().insert(
        id.to_owned(),
        ImageOrigin::Photos {
            asset_id: asset_id.to_owned(),
            source_url: input.source_url,
        },
    );

    Ok(acquired)
}

/// Render full-res JPEG (preserving EXIF) and commit back to Apple Photos.
/// If the asset has not yet been acquired into `base_images`, acquires it lazily first.
pub async fn save_photos_image_internal(
    id: &str,
    asset_id: &str,
    adjustments: &Adjustments,
    state: &AppState,
) -> Result<String, String> {
    let uid = Uuid::parse_str(id).map_err(|e| e.to_string())?;

    let is_loaded = state.base_images.lock().unwrap().contains_key(id);
    if !is_loaded {
        let _ = acquire_photos_image_internal(id, asset_id, true, |_| {}, state).await?;
    }

    let _permit = crate::EXPORT_SEMAPHORE
        .acquire()
        .await
        .map_err(|e| e.to_string())?;

    let img = render::render_image(uid, adjustments, None, false, state).await?;
    let encoded = tokio::task::spawn_blocking(move || darkslide_core::encode(&img, ImageType::JPG(95)))
        .await
        .map_err(|e| e.to_string())??;
    let with_exif = utils::inject_exif(uid, encoded, state).await;

    let tmp_path = std::env::temp_dir().join(format!("darkslide-photos-{}.jpg", Uuid::new_v4()));
    tokio::fs::write(&tmp_path, &with_exif)
        .await
        .map_err(|e| e.to_string())?;

    let commit_res = state
        .photos_service
        .commit_edit(uid, asset_id, &tmp_path, adjustments)
        .await;

    let _ = tokio::fs::remove_file(&tmp_path).await;
    commit_res
}

pub async fn save_photos_all_internal<F>(
    items: Vec<PhotosSaveItem>,
    mut on_progress: F,
    state: &AppState,
) -> Vec<PhotosSaveResult>
where
    F: FnMut(usize, usize),
{
    let total = items.len();
    let mut results = Vec::with_capacity(total);
    for (idx, item) in items.into_iter().enumerate() {
        let res = save_photos_image_internal(&item.id, &item.asset_id, &item.adjustments, state)
            .await;
        match res {
            Ok(committed_hash) => results.push(PhotosSaveResult {
                id: item.id,
                asset_id: item.asset_id,
                committed_hash: Some(committed_hash),
                error: None,
            }),
            Err(err) => results.push(PhotosSaveResult {
                id: item.id,
                asset_id: item.asset_id,
                committed_hash: None,
                error: Some(err),
            }),
        }
        on_progress(idx + 1, total);
    }
    results
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn photos_auth_status(state: tauri::State<'_, AppState>) -> PhotosAuthStatus {
    state.photos_service.auth_status()
}

#[tauri::command]
pub async fn photos_request_auth(
    state: tauri::State<'_, AppState>,
) -> Result<PhotosAuthStatus, String> {
    state.photos_service.request_auth().await
}

#[tauri::command]
pub fn photos_open_privacy_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Photos")
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("Apple Photos settings are only available on macOS".into())
    }
}

#[tauri::command]
pub async fn photos_list_all(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<PhotosAssetMeta>, String> {
    state.photos_service.list_all_assets().await
}

#[tauri::command]
pub async fn photos_fetch_thumbnails_batch(
    asset_ids: Vec<String>,
    max_dim: u32,
    state: tauri::State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let mut handles = Vec::with_capacity(asset_ids.len());
    for aid in asset_ids {
        let svc = state.photos_service.clone();
        handles.push(tokio::spawn(async move {
            let res = svc.fetch_thumbnail(aid.clone(), max_dim).await.ok();
            (aid, res.map(|t| (t.width, t.height, t.rgba)))
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(item) = h.await {
            results.push(item);
        }
    }

    Ok(tauri::ipc::Response::new(pack_photos_thumbnails_batch(
        &results,
    )))
}

#[tauri::command]
pub fn photos_cancel_thumbnails(asset_ids: Vec<String>, state: tauri::State<'_, AppState>) {
    for aid in &asset_ids {
        state.photos_service.cancel_thumbnail(aid);
    }
}

#[tauri::command]
pub async fn photos_acquire_image(
    app: tauri::AppHandle,
    id: String,
    asset_id: String,
    is_prefetch: Option<bool>,
    state: tauri::State<'_, AppState>,
) -> Result<AcquiredPhotosImage, String> {
    let id_for_evt = id.clone();
    let aid_for_evt = asset_id.clone();
    let app_clone = app.clone();
    acquire_photos_image_internal(
        &id,
        &asset_id,
        is_prefetch.unwrap_or(false),
        move |progress| {
            let _ = app_clone.emit(
                "photos-download-progress",
                DownloadProgressEvent {
                    id: id_for_evt.clone(),
                    asset_id: aid_for_evt.clone(),
                    progress,
                },
            );
        },
        &state,
    )
    .await
}

#[tauri::command]
pub fn photos_cancel_acquire(asset_id: String, state: tauri::State<'_, AppState>) {
    state.photos_service.cancel_acquire(&asset_id);
    let mut active = state.active_photos_acquire.lock().unwrap();
    if active.as_deref() == Some(asset_id.as_str()) {
        *active = None;
    }
}

#[tauri::command]
pub async fn photos_save_image(
    id: String,
    asset_id: String,
    adjustments: Adjustments,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    save_photos_image_internal(&id, &asset_id, &adjustments, &state).await
}

#[tauri::command]
pub async fn photos_save_all(
    app: tauri::AppHandle,
    items: Vec<PhotosSaveItem>,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<PhotosSaveResult>, String> {
    let results = save_photos_all_internal(
        items,
        |done, total| {
            let _ = app.emit("save-progress", LoadProgress { done, total });
        },
        &state,
    )
    .await;
    Ok(results)
}
