use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

use darkslide_core::types::{Adjustments, ImageType, ProcessedImage};
use darkslide_lib::adjustments_hash::hash_adjustments_hex;
use darkslide_lib::db::Db;
use darkslide_lib::photos::commands::{
    PhotosSaveItem, acquire_photos_image_internal, pack_photos_thumbnails_batch,
    persist_adjustments_for_origin, save_photos_all_internal, save_photos_image_internal,
};
use darkslide_lib::photos::mock::MockPhotosBackend;
use darkslide_lib::photos::types::EditingInputResult;
use darkslide_lib::photos::{PhotosService, stable_uuid_for_asset};
use darkslide_lib::render::service::render_preview;
use darkslide_lib::types::AppState;
use lru::LruCache;
use tempfile::TempDir;

fn test_lru<K: std::hash::Hash + Eq, V>(cap: usize) -> Arc<Mutex<LruCache<K, V>>> {
    Arc::new(Mutex::new(LruCache::new(NonZeroUsize::new(cap).unwrap())))
}

fn make_state(db: Arc<Db>, mock: Arc<MockPhotosBackend>) -> AppState {
    let photos_service = Arc::new(PhotosService::new(mock, db.clone()));
    AppState {
        base_images: Arc::new(Mutex::new(HashMap::new())),
        base_images_cache: test_lru(16),
        thumbnails: test_lru(500),
        lut_cache: Arc::new(Mutex::new(HashMap::new())),
        exif_cache: test_lru(darkslide_lib::types::EXIF_CACHE_CAPACITY),
        db_instance: db,
        gpu: Arc::new(darkslide_core::GpuState::init().expect("gpu init")),
        active_image_id: Arc::new(Mutex::new(None)),
        photos_service,
        active_photos_acquire: Arc::new(Mutex::new(None)),
    }
}

fn write_test_jpg_with_exif(dir: &TempDir, name: &str) -> std::path::PathBuf {
    let path = dir.path().join(name);
    let source = ProcessedImage {
        width: 32,
        height: 32,
        rgba: vec![110; 32 * 32 * 4].into(),
    };
    let jpg = darkslide_core::encode(&source, ImageType::JPG(95)).unwrap();
    let fake_exif: Vec<u8> = vec![
        b'I', b'I', 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x01, 0x03, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let with_exif = darkslide_core::exif::inject_exif(jpg, &fake_exif);
    std::fs::write(&path, with_exif).unwrap();
    path
}

#[tokio::test]
async fn previewing_unedited_photos_creates_zero_db_rows_and_show_original_preserves_edits() {
    let dir = TempDir::new().unwrap();
    let db = Arc::new(Db::open(dir.path().join("test.sqlite")).unwrap());
    let mock = Arc::new(MockPhotosBackend::default());
    let state = make_state(db.clone(), mock.clone());

    let asset_id = "LAZY-DB-ASSET/L0/001";
    let uid = stable_uuid_for_asset(asset_id);
    let img_path = write_test_jpg_with_exif(&dir, "lazy.jpg");
    mock.editing_inputs.lock().unwrap().insert(
        asset_id.to_string(),
        EditingInputResult {
            source_url: img_path,
            external_edit: false,
            is_live_photo: false,
        },
    );

    acquire_photos_image_internal(&uid.to_string(), asset_id, false, |_| {}, &state)
        .await
        .expect("acquire");

    // 1. Previewing unedited Photos asset creates ZERO DB rows.
    let mut neutral_with_wb = Adjustments::default();
    neutral_with_wb.as_shot_wb.kelvin = Some(5500);
    let _ = render_preview(uid, &neutral_with_wb, &state)
        .await
        .expect("preview neutral");
    assert!(
        db.find_image_by_photos_asset_id(asset_id)
            .await
            .unwrap()
            .is_none(),
        "browsing unedited Photos must not insert DB rows"
    );

    // 2. First non-default adjustment lazily creates the DB row.
    let mut edited = neutral_with_wb.clone();
    edited.light.exposure = 1.2;
    let _ = render_preview(uid, &edited, &state)
        .await
        .expect("preview edited");
    let rec = db
        .find_image_by_photos_asset_id(asset_id)
        .await
        .unwrap()
        .expect("lazy DB row created on first edit");
    assert_eq!(rec.adjustments.light.exposure, 1.2);

    // 3. Holding `\` (`showOriginal` renders default adjustments via preview) must NOT clobber saved DB edits.
    let _ = render_preview(uid, &neutral_with_wb, &state)
        .await
        .expect("preview showOriginal");
    let after_show_orig = db
        .find_image_by_photos_asset_id(asset_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        after_show_orig.adjustments.light.exposure, 1.2,
        "showOriginal preview must not overwrite saved Photos adjustments"
    );

    // 4. Explicit reset via `persist_adjustments_for_origin(..., from_preview=false)` DOES persist reset.
    persist_adjustments_for_origin(uid, &neutral_with_wb, false, &state)
        .await
        .expect("explicit reset");
    let after_reset = db
        .find_image_by_photos_asset_id(asset_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after_reset.adjustments.light.exposure, 0.0);
}

#[tokio::test]
async fn repeat_save_preserves_exif_and_save_all_handles_unacquired_assets() {
    let dir = TempDir::new().unwrap();
    let db = Arc::new(Db::open(dir.path().join("test.sqlite")).unwrap());
    let mock = Arc::new(MockPhotosBackend::default());
    let state = make_state(db.clone(), mock.clone());

    let aid1 = "SAVE-REPEAT/L0/001";
    let uid1 = stable_uuid_for_asset(aid1);
    let aid2 = "SAVE-UNACQUIRED/L0/001";
    let uid2 = stable_uuid_for_asset(aid2);

    let p1 = write_test_jpg_with_exif(&dir, "p1.jpg");
    let p2 = write_test_jpg_with_exif(&dir, "p2.jpg");
    mock.editing_inputs.lock().unwrap().insert(
        aid1.to_string(),
        EditingInputResult {
            source_url: p1,
            external_edit: false,
            is_live_photo: false,
        },
    );
    mock.editing_inputs.lock().unwrap().insert(
        aid2.to_string(),
        EditingInputResult {
            source_url: p2,
            external_edit: false,
            is_live_photo: false,
        },
    );

    // Acquire only asset 1; leave asset 2 unacquired.
    acquire_photos_image_internal(&uid1.to_string(), aid1, false, |_| {}, &state)
        .await
        .unwrap();

    // First save on asset 1.
    let mut adj1 = Adjustments::default();
    adj1.light.exposure = 0.8;
    let h1 = save_photos_image_internal(&uid1.to_string(), aid1, &adj1, &state)
        .await
        .expect("save 1");
    assert_eq!(h1, hash_adjustments_hex(&adj1));

    // Repeat save on asset 1 (retained input was consumed on save 1).
    let mut adj1_v2 = adj1.clone();
    adj1_v2.light.exposure = 1.4;
    let h1_v2 = save_photos_image_internal(&uid1.to_string(), aid1, &adj1_v2, &state)
        .await
        .expect("repeat save 1");
    assert_ne!(h1, h1_v2);

    // Verify EXIF was preserved in committed JPEG bytes.
    {
        let commits = mock.commits.lock().unwrap();
        assert_eq!(commits.len(), 2);
        let exif = darkslide_core::exif::extract_exif(&commits[1].rendered_bytes, "out.jpg");
        assert!(exif.is_some(), "committed Photos JPEG must preserve EXIF");
    }

    // Save All including unacquired asset 2 + a failing missing asset.
    let mut adj2 = Adjustments::default();
    adj2.light.contrast = 25;
    let mut progress_seen = Vec::new();
    let results = save_photos_all_internal(
        vec![
            PhotosSaveItem {
                id: uid2.to_string(),
                asset_id: aid2.to_string(),
                adjustments: adj2.clone(),
            },
            PhotosSaveItem {
                id: stable_uuid_for_asset("MISSING").to_string(),
                asset_id: "MISSING".to_string(),
                adjustments: Adjustments::default(),
            },
        ],
        |done, total| progress_seen.push((done, total)),
        &state,
    )
    .await;

    assert_eq!(progress_seen, vec![(1, 2), (2, 2)]);
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].error, None);
    assert_eq!(
        results[0].committed_hash.as_deref(),
        Some(hash_adjustments_hex(&adj2).as_str())
    );
    assert!(results[1].error.is_some());
}

#[test]
fn pack_photos_thumbnails_batch_encodes_hits_and_misses() {
    let packed = pack_photos_thumbnails_batch(&[
        ("A/L0/001".to_string(), Some((2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]))),
        ("B/L0/001".to_string(), None),
    ]);
    let count = u32::from_le_bytes(packed[0..4].try_into().unwrap());
    assert_eq!(count, 2);

    let len1 = u32::from_le_bytes(packed[4..8].try_into().unwrap()) as usize;
    assert_eq!(&packed[8..8 + len1], b"A/L0/001");
    let off = 8 + len1;
    assert_eq!(u32::from_le_bytes(packed[off..off + 4].try_into().unwrap()), 2);
    assert_eq!(u32::from_le_bytes(packed[off + 4..off + 8].try_into().unwrap()), 1);
    assert_eq!(&packed[off + 8..off + 16], &[1, 2, 3, 4, 5, 6, 7, 8]);

    let off2 = off + 16;
    let len2 = u32::from_le_bytes(packed[off2..off2 + 4].try_into().unwrap()) as usize;
    assert_eq!(&packed[off2 + 4..off2 + 4 + len2], b"B/L0/001");
    let off2_wh = off2 + 4 + len2;
    assert_eq!(u32::from_le_bytes(packed[off2_wh..off2_wh + 4].try_into().unwrap()), 0);
    assert_eq!(u32::from_le_bytes(packed[off2_wh + 4..off2_wh + 8].try_into().unwrap()), 0);
}
