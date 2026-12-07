pub mod commands;
pub mod ffi;
pub mod mock;
pub mod types;

use std::path::Path;
use std::sync::Arc;

use darkslide_core::types::Adjustments;
use uuid::Uuid;

use crate::adjustments_hash::{hash_adjustments_hex, is_user_unedited};
use crate::db::Db;
use crate::image_resolver::read_as_shot_wb;
use crate::photos::types::{
    AcquiredPhotosImage, EditingInputResult, PhotosAssetMeta, PhotosAuthStatus, PhotosThumbnail,
    RawPhotosAsset,
};

/// Fixed namespace UUID used to derive stable UUIDv5 identifiers from
/// `PHAsset.localIdentifier` for unedited Photos assets before any DB row exists.
pub const DARKSLIDE_PHOTOS_NAMESPACE: Uuid =
    Uuid::from_bytes([0x6b, 0xa7, 0xb8, 0x10, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30, 0xc8]);

pub fn stable_uuid_for_asset(asset_id: &str) -> Uuid {
    Uuid::new_v5(&DARKSLIDE_PHOTOS_NAMESPACE, asset_id.as_bytes())
}

/// Native Apple Photos bridge abstraction (implemented by `SwiftPhotosBackend`
/// on macOS and `MockPhotosBackend` in tests).
pub trait PhotosBackend: Send + Sync {
    fn auth_status(&self) -> PhotosAuthStatus;
    fn request_auth(&self) -> Result<PhotosAuthStatus, String>;
    fn list_all_assets(&self) -> Result<Vec<RawPhotosAsset>, String>;
    fn fetch_thumbnail(&self, asset_id: &str, max_dim: u32) -> Result<PhotosThumbnail, String>;
    fn cancel_thumbnail(&self, asset_id: &str);
    fn acquire_editing_input(
        &self,
        asset_id: &str,
        on_progress: Box<dyn Fn(f64) + Send + Sync>,
    ) -> Result<EditingInputResult, String>;
    fn cancel_editing_input(&self, asset_id: &str);
    fn release_editing_inputs(&self);
    fn commit_edit(
        &self,
        asset_id: &str,
        rendered_jpeg_path: &Path,
        darkslide_uuid: &str,
    ) -> Result<(), String>;
}

/// High-level coordinator combining `PhotosBackend` with local SQLite persistence.
pub struct PhotosService {
    backend: Arc<dyn PhotosBackend>,
    db: Arc<Db>,
}

impl PhotosService {
    pub fn new(backend: Arc<dyn PhotosBackend>, db: Arc<Db>) -> Self {
        Self { backend, db }
    }

    pub fn auth_status(&self) -> PhotosAuthStatus {
        self.backend.auth_status()
    }

    pub async fn request_auth(&self) -> Result<PhotosAuthStatus, String> {
        let backend = self.backend.clone();
        tokio::task::spawn_blocking(move || backend.request_auth())
            .await
            .map_err(|e| e.to_string())?
    }

    /// List all image assets in Apple Photos merged with any existing SQLite edit state.
    /// Does not trigger full-res downloads or create any SQLite rows.
    pub async fn list_all_assets(&self) -> Result<Vec<PhotosAssetMeta>, String> {
        let backend = self.backend.clone();
        let raw_assets = tokio::task::spawn_blocking(move || backend.list_all_assets())
            .await
            .map_err(|e| e.to_string())??;

        let asset_ids: Vec<String> = raw_assets.iter().map(|a| a.asset_id.clone()).collect();
        let db_records = self.db.find_images_by_photos_asset_ids(&asset_ids).await?;

        let merged = raw_assets
            .into_iter()
            .map(|raw| {
                if let Some(rec) = db_records.get(&raw.asset_id) {
                    let current_hash = hash_adjustments_hex(&rec.adjustments);
                    let is_dirty = match rec.last_committed_hash.as_deref() {
                        Some(committed) => committed != current_hash,
                        None => !is_user_unedited(&rec.adjustments),
                    };
                    PhotosAssetMeta {
                        id: rec.id.to_string(),
                        asset_id: raw.asset_id,
                        filename: raw.filename,
                        created_at: raw.created_at,
                        width: raw.width,
                        height: raw.height,
                        is_live_photo: raw.is_live_photo,
                        adjustments: Some(rec.adjustments.clone()),
                        committed_hash: rec.last_committed_hash.clone(),
                        is_dirty,
                    }
                } else {
                    PhotosAssetMeta {
                        id: stable_uuid_for_asset(&raw.asset_id).to_string(),
                        asset_id: raw.asset_id,
                        filename: raw.filename,
                        created_at: raw.created_at,
                        width: raw.width,
                        height: raw.height,
                        is_live_photo: raw.is_live_photo,
                        adjustments: None,
                        committed_hash: None,
                        is_dirty: false,
                    }
                }
            })
            .collect();

        Ok(merged)
    }

    pub async fn fetch_thumbnail(
        &self,
        asset_id: String,
        max_dim: u32,
    ) -> Result<PhotosThumbnail, String> {
        let backend = self.backend.clone();
        tokio::task::spawn_blocking(move || backend.fetch_thumbnail(&asset_id, max_dim))
            .await
            .map_err(|e| e.to_string())?
    }

    pub fn cancel_thumbnail(&self, asset_id: &str) {
        self.backend.cancel_thumbnail(asset_id);
    }

    pub fn cancel_acquire(&self, asset_id: &str) {
        self.backend.cancel_editing_input(asset_id);
    }

    pub fn release_editing_inputs(&self) {
        self.backend.release_editing_inputs();
    }

    /// Acquire the full-res editing input for an asset (downloading from iCloud if needed),
    /// reconcile external-edit conflicts, and read EXIF as-shot WB without creating a DB row
    /// for unedited assets.
    pub async fn acquire_asset<F>(
        &self,
        id: Uuid,
        asset_id: &str,
        on_progress: F,
    ) -> Result<(AcquiredPhotosImage, EditingInputResult), String>
    where
        F: Fn(f64) + Send + Sync + 'static,
    {
        let backend = self.backend.clone();
        let aid = asset_id.to_owned();
        let input = tokio::task::spawn_blocking(move || {
            backend.acquire_editing_input(&aid, Box::new(on_progress))
        })
        .await
        .map_err(|e| e.to_string())??;

        let source_url_for_wb = input.source_url.clone();
        let as_shot_wb = tokio::task::spawn_blocking(move || read_as_shot_wb(&source_url_for_wb))
            .await
            .map_err(|e| e.to_string())?;

        let existing = self.db.find_image_by_photos_asset_id(asset_id).await?;

        let (mut adjustments, committed_hash, is_dirty) = if input.external_edit {
            // Asset was modified externally in Photos.app / iOS since Darkslide's last edit:
            // reset any stale local adjustments so we start cleanly from the latest rendered image.
            let fresh = Adjustments {
                as_shot_wb,
                ..Adjustments::default()
            };
            if existing.is_some() {
                self.db.reset_photos_adjustments(asset_id, &fresh).await?;
            }
            (fresh, None, false)
        } else if let Some(rec) = existing {
            let mut adj = rec.adjustments;
            if adj.as_shot_wb.kelvin.is_none() && adj.as_shot_wb.neutral_rgb.is_none() {
                adj.as_shot_wb = as_shot_wb;
            }
            let current_hash = hash_adjustments_hex(&adj);
            let dirty = match rec.last_committed_hash.as_deref() {
                Some(h) => h != current_hash,
                None => !is_user_unedited(&adj),
            };
            (adj, rec.last_committed_hash, dirty)
        } else {
            let fresh = Adjustments {
                as_shot_wb,
                ..Adjustments::default()
            };
            (fresh, None, false)
        };

        adjustments.as_shot_wb = as_shot_wb;

        let acquired = AcquiredPhotosImage {
            id: id.to_string(),
            asset_id: asset_id.to_owned(),
            adjustments,
            committed_hash,
            external_edit: input.external_edit,
            is_live_photo: input.is_live_photo,
            is_dirty,
        };

        Ok((acquired, input))
    }

    /// Commit a rendered JPEG back to Apple Photos and persist `last_committed_hash`
    /// in SQLite. Returns the new committed hash.
    pub async fn commit_edit(
        &self,
        id: Uuid,
        asset_id: &str,
        rendered_jpeg_path: &Path,
        adjustments: &Adjustments,
    ) -> Result<String, String> {
        let backend = self.backend.clone();
        let aid = asset_id.to_owned();
        let path = rendered_jpeg_path.to_path_buf();
        let id_str = id.to_string();

        tokio::task::spawn_blocking(move || backend.commit_edit(&aid, &path, &id_str))
            .await
            .map_err(|e| e.to_string())??;

        let rec = self
            .db
            .upsert_photos_image_record(id, asset_id, adjustments)
            .await?;
        let committed_hash = hash_adjustments_hex(adjustments);
        self.db
            .set_last_committed_hash(rec.id, Some(&committed_hash))
            .await?;

        Ok(committed_hash)
    }
}
