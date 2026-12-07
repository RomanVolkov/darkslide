use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Classified result of macOS `RunEvent::Opened` URLs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenedBatch {
    /// Normal filesystem files (e.g. Finder "Open With -> Darkslide").
    Files(Vec<PathBuf>),
    /// Ephemeral temporary file handed off by Photos.app ("Edit With -> Darkslide").
    PhotosExternalEdit(PathBuf),
}

/// Shared state for buffering macOS `RunEvent::Opened` handoffs that arrive
/// during cold launch before the frontend has registered its event listeners.
#[derive(Default)]
pub struct PendingOpenState {
    external_edit: Mutex<Option<String>>,
    frontend_ready: AtomicBool,
}

impl PendingOpenState {
    pub fn mark_frontend_ready(&self) {
        self.frontend_ready.store(true, Ordering::SeqCst);
    }

    pub fn is_frontend_ready(&self) -> bool {
        self.frontend_ready.load(Ordering::SeqCst)
    }

    pub fn set_pending_external_edit(&self, path: String) {
        *self.external_edit.lock().unwrap() = Some(path);
    }

    pub fn take_pending_external_edit(&self) -> Option<String> {
        self.mark_frontend_ready();
        self.external_edit.lock().unwrap().take()
    }
}

/// Returns `true` when `path` resides inside Apple Photos' external-edit
/// sandbox/temporary handoff directories.
pub fn is_photos_external_edit_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    if s.contains("ExternalEditSessions") {
        return true;
    }
    // macOS Photos.app exports Edit With temp files inside its container:
    // ~/Library/Containers/com.apple.Photos/Data/...
    if s.contains("Containers/com.apple.Photos/") {
        return true;
    }
    // Some macOS versions use Group Containers or temporary photos external-edit folders
    // under com.apple.Photos.
    if s.contains("com.apple.Photos/") && (s.contains("/tmp/") || s.contains("/Caches/") || s.contains("/T/")) {
        return true;
    }
    false
}

fn is_supported_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(darkslide_core::is_supported_image_extension)
        .unwrap_or(false)
}

/// Classify macOS `RunEvent::Opened` URLs into either an ephemeral Apple Photos
/// "Edit With" handoff or a regular list of disk image files.
///
/// Non-`file://` URLs and unsupported file types are ignored.
pub fn classify_opened_urls(urls: &[tauri::Url]) -> Option<OpenedBatch> {
    let mut disk_files = Vec::new();

    for url in urls {
        if url.scheme() != "file" {
            continue;
        }
        let Ok(path) = url.to_file_path() else {
            continue;
        };

        if is_photos_external_edit_path(&path) {
            if is_supported_image_path(&path) {
                return Some(OpenedBatch::PhotosExternalEdit(path));
            }
            continue;
        }

        if is_supported_image_path(&path) {
            disk_files.push(path);
        }
    }

    if disk_files.is_empty() {
        None
    } else {
        Some(OpenedBatch::Files(disk_files))
    }
}
