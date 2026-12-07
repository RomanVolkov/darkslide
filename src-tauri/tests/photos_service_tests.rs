use std::sync::{Arc, Mutex};

use darkslide_core::types::{Adjustments, ImageType, ProcessedImage};
use darkslide_lib::adjustments_hash::hash_adjustments_hex;
use darkslide_lib::db::Db;
use darkslide_lib::photos::mock::MockPhotosBackend;
use darkslide_lib::photos::types::{EditingInputResult, PhotosAuthStatus, RawPhotosAsset};
use darkslide_lib::photos::{PhotosService, stable_uuid_for_asset};
use tempfile::TempDir;

fn write_test_jpg(dir: &TempDir, name: &str) -> std::path::PathBuf {
    let path = dir.path().join(name);
    let img = ProcessedImage {
        width: 16,
        height: 16,
        rgba: vec![120; 16 * 16 * 4].into(),
    };
    let bytes = darkslide_core::encode(&img, ImageType::JPG(90)).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

#[tokio::test]
async fn list_all_assets_merges_sqlite_state_and_preserves_stable_uuids() {
    let dir = TempDir::new().unwrap();
    let db = Arc::new(Db::open(dir.path().join("test.sqlite")).unwrap());
    let mock = Arc::new(MockPhotosBackend::default());

    let asset_unedited = "ASSET-UNEDITED/L0/001";
    let asset_dirty = "ASSET-DIRTY/L0/001";
    let asset_clean = "ASSET-CLEAN/L0/001";

    *mock.assets.lock().unwrap() = vec![
        RawPhotosAsset {
            asset_id: asset_unedited.into(),
            filename: "IMG_001.JPG".into(),
            created_at: 300,
            width: 4000,
            height: 3000,
            is_live_photo: false,
        },
        RawPhotosAsset {
            asset_id: asset_dirty.into(),
            filename: "IMG_002.HEIC".into(),
            created_at: 200,
            width: 4032,
            height: 3024,
            is_live_photo: true,
        },
        RawPhotosAsset {
            asset_id: asset_clean.into(),
            filename: "IMG_003.JPG".into(),
            created_at: 100,
            width: 2000,
            height: 1500,
            is_live_photo: false,
        },
    ];

    let dirty_uid = uuid::Uuid::new_v4();
    let mut dirty_adj = Adjustments::default();
    dirty_adj.light.exposure = 1.0;
    db.upsert_photos_image_record(dirty_uid, asset_dirty, &dirty_adj)
        .await
        .unwrap();

    let clean_uid = uuid::Uuid::new_v4();
    let mut clean_adj = Adjustments::default();
    clean_adj.light.contrast = 15;
    db.upsert_photos_image_record(clean_uid, asset_clean, &clean_adj)
        .await
        .unwrap();
    let clean_hash = hash_adjustments_hex(&clean_adj);
    db.set_last_committed_hash(clean_uid, Some(&clean_hash))
        .await
        .unwrap();

    let svc = PhotosService::new(mock, db.clone());
    let listed = svc.list_all_assets().await.expect("list assets");
    assert_eq!(listed.len(), 3);

    // Unedited asset gets deterministic UUIDv5 and creates no DB row.
    assert_eq!(listed[0].id, stable_uuid_for_asset(asset_unedited).to_string());
    assert!(listed[0].adjustments.is_none());
    assert!(!listed[0].is_dirty);
    assert!(
        db.find_image_by_photos_asset_id(asset_unedited)
            .await
            .unwrap()
            .is_none()
    );

    // Dirty asset reuses stored DB UUID and is marked dirty.
    assert_eq!(listed[1].id, dirty_uid.to_string());
    assert!(listed[1].is_live_photo);
    assert!(listed[1].is_dirty);
    assert_eq!(listed[1].adjustments.as_ref().unwrap().light.exposure, 1.0);

    // Committed asset matching hash is clean.
    assert_eq!(listed[2].id, clean_uid.to_string());
    assert!(!listed[2].is_dirty);
    assert_eq!(listed[2].committed_hash.as_deref(), Some(clean_hash.as_str()));
}

#[tokio::test]
async fn acquire_handles_external_edit_reset_and_emits_progress() {
    let dir = TempDir::new().unwrap();
    let db = Arc::new(Db::open(dir.path().join("test.sqlite")).unwrap());
    let mock = Arc::new(MockPhotosBackend::default());

    let asset_id = "ASSET-EXT/L0/001";
    let jpg_path = write_test_jpg(&dir, "ext.jpg");
    let uid = stable_uuid_for_asset(asset_id);

    let mut old_adj = Adjustments::default();
    old_adj.light.exposure = 2.0;
    db.upsert_photos_image_record(uid, asset_id, &old_adj)
        .await
        .unwrap();
    let old_hash = hash_adjustments_hex(&old_adj);
    db.set_last_committed_hash(uid, Some(&old_hash)).await.unwrap();

    mock.editing_inputs.lock().unwrap().insert(
        asset_id.to_string(),
        EditingInputResult {
            source_url: jpg_path,
            external_edit: true,
            is_live_photo: false,
        },
    );

    let progress = Arc::new(Mutex::new(Vec::<f64>::new()));
    let progress_cb = progress.clone();
    let svc = PhotosService::new(mock, db.clone());
    let (acquired, _) = svc
        .acquire_asset(uid, asset_id, move |p| {
            progress_cb.lock().unwrap().push(p);
        })
        .await
        .expect("acquire");

    assert!(acquired.external_edit);
    assert_eq!(acquired.adjustments.light.exposure, 0.0);
    assert_eq!(acquired.committed_hash, None);
    assert!(!acquired.is_dirty);
    assert_eq!(*progress.lock().unwrap(), vec![0.5, 1.0]);

    // DB record was reset cleanly as well.
    let db_rec = db
        .find_image_by_photos_asset_id(asset_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(db_rec.adjustments.light.exposure, 0.0);
    assert_eq!(db_rec.last_committed_hash, None);
}

#[tokio::test]
async fn repeat_commit_updates_hash_and_propagates_errors() {
    let dir = TempDir::new().unwrap();
    let db = Arc::new(Db::open(dir.path().join("test.sqlite")).unwrap());
    let mock = Arc::new(MockPhotosBackend::default());

    let asset_id = "ASSET-COMMIT/L0/001";
    let src_path = write_test_jpg(&dir, "src.jpg");
    let rendered_path = write_test_jpg(&dir, "rendered.jpg");
    let uid = stable_uuid_for_asset(asset_id);

    mock.editing_inputs.lock().unwrap().insert(
        asset_id.to_string(),
        EditingInputResult {
            source_url: src_path,
            external_edit: false,
            is_live_photo: false,
        },
    );

    let svc = PhotosService::new(mock.clone(), db.clone());
    let _ = svc.acquire_asset(uid, asset_id, |_| {}).await.unwrap();

    // First commit
    let mut adj1 = Adjustments::default();
    adj1.light.exposure = 0.5;
    let h1 = svc
        .commit_edit(uid, asset_id, &rendered_path, &adj1)
        .await
        .expect("commit 1");
    assert_eq!(h1, hash_adjustments_hex(&adj1));

    // Second commit on same photo (retained input was consumed, backend re-acquires cleanly)
    let mut adj2 = adj1.clone();
    adj2.light.exposure = 1.25;
    let h2 = svc
        .commit_edit(uid, asset_id, &rendered_path, &adj2)
        .await
        .expect("commit 2");
    assert_ne!(h1, h2);
    assert_eq!(mock.commits.lock().unwrap().len(), 2);

    let rec = db
        .find_image_by_photos_asset_id(asset_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rec.last_committed_hash.as_deref(), Some(h2.as_str()));

    // Error propagation
    *mock.commit_error.lock().unwrap() = Some("Photos permission revoked".into());
    let err = svc
        .commit_edit(uid, asset_id, &rendered_path, &adj2)
        .await
        .unwrap_err();
    assert!(err.contains("Photos permission revoked"));

    // Auth transitions
    *mock.auth_status.lock().unwrap() = PhotosAuthStatus::NotDetermined;
    assert_eq!(svc.auth_status(), PhotosAuthStatus::NotDetermined);
    *mock.request_auth_result.lock().unwrap() = Ok(PhotosAuthStatus::Limited);
    assert_eq!(svc.request_auth().await.unwrap(), PhotosAuthStatus::Limited);
    assert_eq!(svc.auth_status(), PhotosAuthStatus::Limited);
}
