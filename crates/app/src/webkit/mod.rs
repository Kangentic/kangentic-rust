//! What the window needs where WebKit draws it, on Linux and macOS. On Windows WebView2 has a call of its own for each.

#[cfg(target_os = "linux")]
mod on_linux;
#[cfg(target_os = "macos")]
mod on_mac;

#[cfg(target_os = "linux")]
pub use on_linux::{
    before_windows, capture, drag_window, draw_without_graphics_card, font_families, has_graphics_card,
    is_wayland, keep_moving, media_type, paste, remember_drops, remember_presses, turn_on_microphone,
    variable_of_the_window,
};
#[cfg(target_os = "macos")]
pub use on_mac::{capture, dropped_files, font_families, paste};

/// The quality that the original asks for.
const JPEG_QUALITY: u8 = 90;
