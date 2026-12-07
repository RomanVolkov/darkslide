use std::path::PathBuf;

use darkslide_core::types::Adjustments;

/// macOS PhotoKit authorization state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotosAuthStatus {
    NotDetermined,
    Authorized,
    Limited,
    Denied,
    Restricted,
}

impl PhotosAuthStatus {
    pub fn from_i32(code: i32) -> Self {
        match code {
            0 => Self::NotDetermined,
            1 => Self::Restricted,
            2 => Self::Denied,
            3 => Self::Authorized,
            4 => Self::Limited,
            _ => Self::Denied,
        }
    }

    pub fn is_readable(self) -> bool {
        matches!(self, Self::Authorized | Self::Limited)
    }
}

/// Raw asset metadata returned directly by the PhotoKit bridge (`list_all_assets`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RawPhotosAsset {
    pub asset_id: String,
    pub filename: String,
    pub created_at: i64,
    pub width: u32,
    pub height: u32,
    pub is_live_photo: bool,
}

/// Enriched asset metadata returned to the frontend by `photos_list_all`.
/// Carries a stable UUID (`id`) so React keys, selection, and undo history never mutate on acquire.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PhotosAssetMeta {
    pub id: String,
    pub asset_id: String,
    pub filename: String,
    pub created_at: i64,
    pub width: u32,
    pub height: u32,
    pub is_live_photo: bool,
    pub adjustments: Option<Adjustments>,
    pub committed_hash: Option<String>,
    pub is_dirty: bool,
}

/// Raw RGBA thumbnail returned by `PhotosBackend::fetch_thumbnail`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotosThumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Result returned by `PhotosBackend::acquire_editing_input`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EditingInputResult {
    pub source_url: PathBuf,
    pub external_edit: bool,
    pub is_live_photo: bool,
}

/// Enriched acquisition payload returned to the frontend by `photos_acquire_image`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AcquiredPhotosImage {
    pub id: String,
    pub asset_id: String,
    pub adjustments: Adjustments,
    pub committed_hash: Option<String>,
    pub external_edit: bool,
    pub is_live_photo: bool,
    pub is_dirty: bool,
}

/// Progress event emitted while an iCloud-offloaded Photos asset is downloading.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DownloadProgressEvent {
    pub id: String,
    pub asset_id: String,
    pub progress: f64,
}
