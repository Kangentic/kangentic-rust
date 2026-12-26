//! What the window needs where WebKit draws it, on Linux and macOS. On Windows WebView2 has a call of its own for each.

#[cfg(target_os = "linux")]
mod on_linux;
#[cfg(target_os = "macos")]
mod on_mac;

#[cfg(target_os = "linux")]
pub use on_linux::{
    before_windows, capture, drag_window, is_wayland, keep_moving, media_type, paste, remember_drops,
    remember_presses,
};
#[cfg(target_os = "macos")]
pub use on_mac::{capture, dropped_files, paste};

/// The quality that the original asks for.
const JPEG_QUALITY: u8 = 90;
