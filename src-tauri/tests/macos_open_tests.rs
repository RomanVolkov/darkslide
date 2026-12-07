use std::path::Path;

use darkslide_lib::macos_open::{
    OpenedBatch, PendingOpenState, classify_opened_urls, is_photos_external_edit_path,
};
use tauri::Url;

#[test]
fn detects_photos_external_edit_container_path() {
    let path = Path::new(
        "/Users/alice/Library/Containers/com.apple.Photos/Data/tmp/ExternalEditSessions/1234/IMG_0001.JPG",
    );
    assert!(is_photos_external_edit_path(path));

    let container_only = Path::new(
        "/Users/alice/Library/Containers/com.apple.Photos/Data/Library/Caches/IMG_0002.tiff",
    );
    assert!(is_photos_external_edit_path(container_only));

    let session_only = Path::new("/var/folders/xx/yy/T/ExternalEditSessions/ABC/photo.heic");
    assert!(is_photos_external_edit_path(session_only));
}

#[test]
fn does_not_misclassify_normal_disk_paths() {
    assert!(!is_photos_external_edit_path(Path::new(
        "/Users/alice/Pictures/Vacation/IMG_0001.JPG"
    )));
    assert!(!is_photos_external_edit_path(Path::new(
        "/Users/alice/Desktop/photos/export.png"
    )));
}

#[test]
fn classifies_photos_external_edit_url_with_percent_encoding() {
    let url = Url::parse(
        "file:///Users/alice/Library/Containers/com.apple.Photos/Data/tmp/ExternalEditSessions/My%20Photo%201.jpg",
    )
    .unwrap();
    let batch = classify_opened_urls(&[url]);
    assert_eq!(
        batch,
        Some(OpenedBatch::PhotosExternalEdit(
            "/Users/alice/Library/Containers/com.apple.Photos/Data/tmp/ExternalEditSessions/My Photo 1.jpg".into()
        ))
    );
}

#[test]
fn classifies_normal_finder_files_and_filters_non_images_and_non_file_urls() {
    let urls = vec![
        Url::parse("https://example.com/photo.jpg").unwrap(),
        Url::parse("file:///Users/alice/Pictures/notes.txt").unwrap(),
        Url::parse("file:///Users/alice/Pictures/Summer%20Trip/a.jpg").unwrap(),
        Url::parse("file:///Users/alice/Pictures/Summer%20Trip/b.heic").unwrap(),
    ];
    let batch = classify_opened_urls(&urls);
    assert_eq!(
        batch,
        Some(OpenedBatch::Files(vec![
            "/Users/alice/Pictures/Summer Trip/a.jpg".into(),
            "/Users/alice/Pictures/Summer Trip/b.heic".into(),
        ]))
    );
}

#[test]
fn returns_none_when_no_supported_images_present() {
    let urls = vec![
        Url::parse("https://example.com/a.jpg").unwrap(),
        Url::parse("file:///Users/alice/readme.md").unwrap(),
    ];
    assert_eq!(classify_opened_urls(&urls), None);
}

#[test]
fn pending_open_state_buffers_cold_launch_and_marks_ready_on_take() {
    let state = PendingOpenState::default();
    assert!(!state.is_frontend_ready());

    state.set_pending_external_edit("/tmp/ExternalEditSessions/a.jpg".to_string());
    assert!(!state.is_frontend_ready());

    let taken = state.take_pending_external_edit();
    assert_eq!(taken.as_deref(), Some("/tmp/ExternalEditSessions/a.jpg"));
    assert!(state.is_frontend_ready());

    // Second take is empty
    assert_eq!(state.take_pending_external_edit(), None);
}
