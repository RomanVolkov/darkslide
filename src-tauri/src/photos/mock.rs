use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::photos::PhotosBackend;
use crate::photos::types::{EditingInputResult, PhotosAuthStatus, PhotosThumbnail, RawPhotosAsset};

#[derive(Debug, Clone)]
pub struct CommitCall {
    pub asset_id: String,
    pub rendered_bytes: Vec<u8>,
    pub darkslide_uuid: String,
}

/// Deterministic in-memory `PhotosBackend` for unit and integration tests.
pub struct MockPhotosBackend {
    pub auth_status: Mutex<PhotosAuthStatus>,
    pub request_auth_result: Mutex<Result<PhotosAuthStatus, String>>,
    pub assets: Mutex<Vec<RawPhotosAsset>>,
    pub list_error: Mutex<Option<String>>,
    pub thumbnails: Mutex<HashMap<String, PhotosThumbnail>>,
    pub editing_inputs: Mutex<HashMap<String, EditingInputResult>>,
    pub progress_steps: Mutex<Vec<f64>>,
    pub acquire_error: Mutex<Option<String>>,
    pub commit_error: Mutex<Option<String>>,
    pub cancelled_thumbnails: Mutex<Vec<String>>,
    pub cancelled_acquires: Mutex<Vec<String>>,
    pub released_count: Mutex<usize>,
    pub commits: Mutex<Vec<CommitCall>>,
    pub retained_inputs: Mutex<HashMap<String, PathBuf>>,
}

impl Default for MockPhotosBackend {
    fn default() -> Self {
        Self {
            auth_status: Mutex::new(PhotosAuthStatus::Authorized),
            request_auth_result: Mutex::new(Ok(PhotosAuthStatus::Authorized)),
            assets: Mutex::new(Vec::new()),
            list_error: Mutex::new(None),
            thumbnails: Mutex::new(HashMap::new()),
            editing_inputs: Mutex::new(HashMap::new()),
            progress_steps: Mutex::new(vec![0.5, 1.0]),
            acquire_error: Mutex::new(None),
            commit_error: Mutex::new(None),
            cancelled_thumbnails: Mutex::new(Vec::new()),
            cancelled_acquires: Mutex::new(Vec::new()),
            released_count: Mutex::new(0),
            commits: Mutex::new(Vec::new()),
            retained_inputs: Mutex::new(HashMap::new()),
        }
    }
}

impl PhotosBackend for MockPhotosBackend {
    fn auth_status(&self) -> PhotosAuthStatus {
        *self.auth_status.lock().unwrap()
    }

    fn request_auth(&self) -> Result<PhotosAuthStatus, String> {
        let res = self.request_auth_result.lock().unwrap().clone();
        if let Ok(status) = res {
            *self.auth_status.lock().unwrap() = status;
        }
        res
    }

    fn list_all_assets(&self) -> Result<Vec<RawPhotosAsset>, String> {
        if let Some(ref err) = *self.list_error.lock().unwrap() {
            return Err(err.clone());
        }
        Ok(self.assets.lock().unwrap().clone())
    }

    fn fetch_thumbnail(&self, asset_id: &str, max_dim: u32) -> Result<PhotosThumbnail, String> {
        if let Some(thumb) = self.thumbnails.lock().unwrap().get(asset_id).cloned() {
            return Ok(thumb);
        }
        let dim = max_dim.clamp(1, 32);
        Ok(PhotosThumbnail {
            width: dim,
            height: dim,
            rgba: vec![128u8; (dim * dim * 4) as usize],
        })
    }

    fn cancel_thumbnail(&self, asset_id: &str) {
        self.cancelled_thumbnails
            .lock()
            .unwrap()
            .push(asset_id.to_owned());
    }

    fn acquire_editing_input(
        &self,
        asset_id: &str,
        on_progress: Box<dyn Fn(f64) + Send + Sync>,
    ) -> Result<EditingInputResult, String> {
        if let Some(ref err) = *self.acquire_error.lock().unwrap() {
            return Err(err.clone());
        }
        let steps = self.progress_steps.lock().unwrap().clone();
        for p in steps {
            on_progress(p);
        }
        let input = self
            .editing_inputs
            .lock()
            .unwrap()
            .get(asset_id)
            .cloned()
            .ok_or_else(|| format!("mock editing input missing for {asset_id}"))?;
        self.retained_inputs
            .lock()
            .unwrap()
            .insert(asset_id.to_owned(), input.source_url.clone());
        Ok(input)
    }

    fn cancel_editing_input(&self, asset_id: &str) {
        self.cancelled_acquires
            .lock()
            .unwrap()
            .push(asset_id.to_owned());
    }

    fn release_editing_inputs(&self) {
        self.retained_inputs.lock().unwrap().clear();
        *self.released_count.lock().unwrap() += 1;
    }

    fn commit_edit(
        &self,
        asset_id: &str,
        rendered_jpeg_path: &Path,
        darkslide_uuid: &str,
    ) -> Result<(), String> {
        if let Some(ref err) = *self.commit_error.lock().unwrap() {
            return Err(err.clone());
        }
        // Mirror real PhotoKit behavior: consume retained input if present,
        // or lazily re-acquire if absent/consumed by a previous save.
        let mut retained = self.retained_inputs.lock().unwrap();
        if retained.remove(asset_id).is_none()
            && !self.editing_inputs.lock().unwrap().contains_key(asset_id)
        {
            return Err(format!("cannot lazily acquire input for {asset_id}"));
        }
        drop(retained);

        let rendered_bytes = std::fs::read(rendered_jpeg_path).map_err(|e| e.to_string())?;
        self.commits.lock().unwrap().push(CommitCall {
            asset_id: asset_id.to_owned(),
            rendered_bytes,
            darkslide_uuid: darkslide_uuid.to_owned(),
        });
        Ok(())
    }
}
