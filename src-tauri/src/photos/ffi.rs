#[cfg(not(target_os = "macos"))]
use std::path::Path;

#[cfg(not(target_os = "macos"))]
use crate::photos::PhotosBackend;
#[cfg(not(target_os = "macos"))]
use crate::photos::types::{EditingInputResult, PhotosAuthStatus, PhotosThumbnail, RawPhotosAsset};

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::path::Path;
    use std::ptr;

    use crate::photos::PhotosBackend;
    use crate::photos::types::{
        EditingInputResult, PhotosAuthStatus, PhotosThumbnail, RawPhotosAsset,
    };

    type DsProgressCb = extern "C" fn(f64, *mut c_void);

    unsafe extern "C" {
        fn ds_photos_abi_version() -> i32;
        fn ds_photos_free_bytes(ptr: *mut u8, len: usize);
        fn ds_photos_free_string(ptr: *mut c_char);
        fn ds_photos_auth_status() -> i32;
        fn ds_photos_request_auth() -> i32;
        fn ds_photos_list_all_assets(
            out_ptr: *mut *mut u8,
            out_len: *mut usize,
            out_err: *mut *mut c_char,
        ) -> i32;
        fn ds_photos_fetch_thumbnail(
            asset_id: *const c_char,
            max_dim: i32,
            out_width: *mut u32,
            out_height: *mut u32,
            out_ptr: *mut *mut u8,
            out_len: *mut usize,
            out_err: *mut *mut c_char,
        ) -> i32;
        fn ds_photos_cancel_thumbnail(asset_id: *const c_char);
        fn ds_photos_acquire_editing_input(
            asset_id: *const c_char,
            progress_cb: Option<DsProgressCb>,
            progress_ctx: *mut c_void,
            out_ptr: *mut *mut u8,
            out_len: *mut usize,
            out_err: *mut *mut c_char,
        ) -> i32;
        fn ds_photos_cancel_editing_input(asset_id: *const c_char);
        fn ds_photos_release_editing_inputs();
        fn ds_photos_commit_edit(
            asset_id: *const c_char,
            rendered_jpeg_path: *const c_char,
            darkslide_uuid: *const c_char,
            out_err: *mut *mut c_char,
        ) -> i32;
    }

    pub fn abi_version() -> i32 {
        unsafe { ds_photos_abi_version() }
    }

    /// Take ownership of a Swift-allocated byte buffer, copy it into a Rust `Vec<u8>`,
    /// and free the Swift buffer immediately.
    unsafe fn take_swift_bytes(ptr: *mut u8, len: usize) -> Vec<u8> {
        if ptr.is_null() || len == 0 {
            if !ptr.is_null() {
                unsafe { ds_photos_free_bytes(ptr, len) };
            }
            return Vec::new();
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
        let vec = slice.to_vec();
        unsafe { ds_photos_free_bytes(ptr, len) };
        vec
    }

    /// Take ownership of a `strdup`-allocated C string from Swift and free it.
    unsafe fn take_swift_string(ptr: *mut c_char) -> String {
        if ptr.is_null() {
            return "unknown Apple Photos error".to_string();
        }
        let msg = unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned();
        unsafe { ds_photos_free_string(ptr) };
        msg
    }

    struct ProgressTrampolineCtx {
        cb: Box<dyn Fn(f64) + Send + Sync>,
    }

    extern "C" fn progress_trampoline(progress: f64, ctx: *mut c_void) {
        if ctx.is_null() {
            return;
        }
        let holder = unsafe { &*(ctx as *const ProgressTrampolineCtx) };
        (holder.cb)(progress);
    }

    /// Production macOS backend backed by the statically linked `libDarkslidePhotos.a`.
    pub struct SwiftPhotosBackend;

    impl SwiftPhotosBackend {
        pub fn new() -> Self {
            Self
        }
    }

    impl PhotosBackend for SwiftPhotosBackend {
        fn auth_status(&self) -> PhotosAuthStatus {
            PhotosAuthStatus::from_i32(unsafe { ds_photos_auth_status() })
        }

        fn request_auth(&self) -> Result<PhotosAuthStatus, String> {
            Ok(PhotosAuthStatus::from_i32(unsafe { ds_photos_request_auth() }))
        }

        fn list_all_assets(&self) -> Result<Vec<RawPhotosAsset>, String> {
            let mut ptr: *mut u8 = ptr::null_mut();
            let mut len: usize = 0;
            let mut err: *mut c_char = ptr::null_mut();
            let rc = unsafe { ds_photos_list_all_assets(&mut ptr, &mut len, &mut err) };
            if rc != 0 {
                if !ptr.is_null() {
                    unsafe { ds_photos_free_bytes(ptr, len) };
                }
                return Err(unsafe { take_swift_string(err) });
            }
            let bytes = unsafe { take_swift_bytes(ptr, len) };
            serde_json::from_slice(&bytes).map_err(|e| format!("invalid assets json: {e}"))
        }

        fn fetch_thumbnail(&self, asset_id: &str, max_dim: u32) -> Result<PhotosThumbnail, String> {
            let c_id = CString::new(asset_id).map_err(|e| e.to_string())?;
            let mut width: u32 = 0;
            let mut height: u32 = 0;
            let mut ptr: *mut u8 = ptr::null_mut();
            let mut len: usize = 0;
            let mut err: *mut c_char = ptr::null_mut();
            let rc = unsafe {
                ds_photos_fetch_thumbnail(
                    c_id.as_ptr(),
                    max_dim as i32,
                    &mut width,
                    &mut height,
                    &mut ptr,
                    &mut len,
                    &mut err,
                )
            };
            if rc != 0 {
                if !ptr.is_null() {
                    unsafe { ds_photos_free_bytes(ptr, len) };
                }
                return Err(unsafe { take_swift_string(err) });
            }
            let rgba = unsafe { take_swift_bytes(ptr, len) };
            Ok(PhotosThumbnail {
                width,
                height,
                rgba,
            })
        }

        fn cancel_thumbnail(&self, asset_id: &str) {
            if let Ok(c_id) = CString::new(asset_id) {
                unsafe { ds_photos_cancel_thumbnail(c_id.as_ptr()) };
            }
        }

        fn acquire_editing_input(
            &self,
            asset_id: &str,
            on_progress: Box<dyn Fn(f64) + Send + Sync>,
        ) -> Result<EditingInputResult, String> {
            let c_id = CString::new(asset_id).map_err(|e| e.to_string())?;
            let ctx = Box::new(ProgressTrampolineCtx { cb: on_progress });
            let ctx_ptr = &*ctx as *const ProgressTrampolineCtx as *mut c_void;

            let mut ptr: *mut u8 = ptr::null_mut();
            let mut len: usize = 0;
            let mut err: *mut c_char = ptr::null_mut();
            let rc = unsafe {
                ds_photos_acquire_editing_input(
                    c_id.as_ptr(),
                    Some(progress_trampoline),
                    ctx_ptr,
                    &mut ptr,
                    &mut len,
                    &mut err,
                )
            };
            drop(ctx);

            if rc != 0 {
                if !ptr.is_null() {
                    unsafe { ds_photos_free_bytes(ptr, len) };
                }
                return Err(unsafe { take_swift_string(err) });
            }
            let bytes = unsafe { take_swift_bytes(ptr, len) };
            serde_json::from_slice(&bytes).map_err(|e| format!("invalid editing input json: {e}"))
        }

        fn cancel_editing_input(&self, asset_id: &str) {
            if let Ok(c_id) = CString::new(asset_id) {
                unsafe { ds_photos_cancel_editing_input(c_id.as_ptr()) };
            }
        }

        fn release_editing_inputs(&self) {
            unsafe { ds_photos_release_editing_inputs() };
        }

        fn commit_edit(
            &self,
            asset_id: &str,
            rendered_jpeg_path: &Path,
            darkslide_uuid: &str,
        ) -> Result<(), String> {
            let c_id = CString::new(asset_id).map_err(|e| e.to_string())?;
            let c_path = CString::new(rendered_jpeg_path.to_string_lossy().as_ref())
                .map_err(|e| e.to_string())?;
            let c_uuid = CString::new(darkslide_uuid).map_err(|e| e.to_string())?;
            let mut err: *mut c_char = ptr::null_mut();

            let rc = unsafe {
                ds_photos_commit_edit(c_id.as_ptr(), c_path.as_ptr(), c_uuid.as_ptr(), &mut err)
            };
            if rc != 0 {
                return Err(unsafe { take_swift_string(err) });
            }
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn swift_abi_version_links_and_returns_v1() {
            assert_eq!(abi_version(), 1);
        }

        #[test]
        fn swift_free_handles_null_pointers_safely() {
            unsafe {
                ds_photos_free_bytes(ptr::null_mut(), 0);
                ds_photos_free_string(ptr::null_mut());
            }
        }

        #[test]
        fn swift_cancel_and_release_are_safe_noops_for_unknown_assets() {
            let backend = SwiftPhotosBackend::new();
            backend.cancel_thumbnail("nonexistent-asset-id");
            backend.cancel_editing_input("nonexistent-asset-id");
            backend.release_editing_inputs();
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos::{SwiftPhotosBackend, abi_version};

#[cfg(not(target_os = "macos"))]
pub struct SwiftPhotosBackend;

#[cfg(not(target_os = "macos"))]
impl SwiftPhotosBackend {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(target_os = "macos"))]
impl PhotosBackend for SwiftPhotosBackend {
    fn auth_status(&self) -> PhotosAuthStatus {
        PhotosAuthStatus::Restricted
    }
    fn request_auth(&self) -> Result<PhotosAuthStatus, String> {
        Err("Apple Photos is only available on macOS".into())
    }
    fn list_all_assets(&self) -> Result<Vec<RawPhotosAsset>, String> {
        Err("Apple Photos is only available on macOS".into())
    }
    fn fetch_thumbnail(&self, _asset_id: &str, _max_dim: u32) -> Result<PhotosThumbnail, String> {
        Err("Apple Photos is only available on macOS".into())
    }
    fn cancel_thumbnail(&self, _asset_id: &str) {}
    fn acquire_editing_input(
        &self,
        _asset_id: &str,
        _on_progress: Box<dyn Fn(f64) + Send + Sync>,
    ) -> Result<EditingInputResult, String> {
        Err("Apple Photos is only available on macOS".into())
    }
    fn cancel_editing_input(&self, _asset_id: &str) {}
    fn release_editing_inputs(&self) {}
    fn commit_edit(
        &self,
        _asset_id: &str,
        _rendered_jpeg_path: &Path,
        _darkslide_uuid: &str,
    ) -> Result<(), String> {
        Err("Apple Photos is only available on macOS".into())
    }
}
