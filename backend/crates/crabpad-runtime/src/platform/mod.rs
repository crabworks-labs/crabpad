//! Platform boundaries for the standalone host. Unsupported platforms return explicit errors.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{clipboard_get, clipboard_set, reduced_motion, cursor_in_client, file_dialog_owner, pick_files};

#[cfg(not(windows))]
pub fn clipboard_get() -> Result<String, String> { Err("clipboard is not implemented on this platform".into()) }
#[cfg(not(windows))]
pub fn clipboard_set(_: &str) -> Result<(), String> { Err("clipboard is not implemented on this platform".into()) }

#[cfg(not(windows))]
pub fn cursor_in_client(_: &winit::window::Window) -> Result<[f32; 2], String> {
    Err("native drag coordinates are not implemented on this platform".into())
}

#[cfg(not(windows))]
pub fn reduced_motion() -> Result<bool,String> { Err("system motion preference is not implemented on this platform".into()) }

#[cfg(not(windows))]
pub fn file_dialog_owner(_: &winit::window::Window) -> Result<usize, String> {
    Err("native file picking is not implemented on this platform".into())
}
#[cfg(not(windows))]
pub fn pick_files(_: &crate::input::file_picker::PickerOptions) -> Result<Option<Vec<std::path::PathBuf>>, String> {
    Err("native file picking is not implemented on this platform".into())
}
