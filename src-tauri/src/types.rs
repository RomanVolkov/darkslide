use std::{collections::HashMap, path::{Path, PathBuf}, sync::Arc, sync::Mutex};

use darkslide_core::types::ProcessedImage;
use lru::LruCache;

pub const BASE_IMAGES_CACHE_CAPACITY: usize = 16;
pub const THUMBNAILS_CACHE_CAPACITY: usize = 500;
pub const EXIF_CACHE_CAPACITY: usize = 200;

pub type LutCache = Arc<Mutex<HashMap<u32, (Arc<Vec<f32>>, usize)>>>;

/// Origin of an image loaded into Darkslide's in-memory workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageOrigin {
    /// Regular filesystem image tracked via xattr UUID + SQLite + Files sessions.
    Disk(PathBuf),
    /// Apple Photos library asset acquired via PhotoKit; edits live in SQLite keyed by `asset_id`.
    Photos {
        asset_id: String,
        source_url: PathBuf,
    },
    /// Ephemeral temporary file handed off by Photos.app "Edit With"; no xattr, DB, or session.
    ExternalTemp(PathBuf),
}

impl ImageOrigin {
    pub fn source_path(&self) -> &Path {
        match self {
            Self::Disk(p) => p.as_path(),
            Self::Photos { source_url, .. } => source_url.as_path(),
            Self::ExternalTemp(p) => p.as_path(),
        }
    }

    pub fn disk_path(&self) -> Option<&Path> {
        match self {
            Self::Disk(p) => Some(p.as_path()),
            Self::Photos { .. } | Self::ExternalTemp(_) => None,
        }
    }

    pub fn is_external_temp(&self) -> bool {
        matches!(self, Self::ExternalTemp(_))
    }

    pub fn photos_asset_id(&self) -> Option<&str> {
        match self {
            Self::Photos { asset_id, .. } => Some(asset_id.as_str()),
            Self::Disk(_) | Self::ExternalTemp(_) => None,
        }
    }
}

pub struct AppState {
    pub base_images: Arc<Mutex<HashMap<String, ImageOrigin>>>,
    pub base_images_cache: Arc<Mutex<LruCache<String, ProcessedImage>>>,
    pub thumbnails: Arc<Mutex<LruCache<String, Vec<u8>>>>,
    pub lut_cache: LutCache,
    pub exif_cache: Arc<Mutex<LruCache<String, Vec<u8>>>>,
    pub db_instance: Arc<crate::db::Db>,
    pub gpu: Arc<darkslide_core::GpuState>,
    pub active_image_id: Arc<Mutex<Option<uuid::Uuid>>>,
    pub photos_service: Arc<crate::photos::PhotosService>,
    pub active_photos_acquire: Arc<Mutex<Option<String>>>,
}

#[derive(serde::Serialize, Clone)]
pub struct LoadProgress {
    pub done: usize,
    pub total: usize,
}
