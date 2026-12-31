//! What the window needs where WebKit draws it: on macOS, outside of a package. The browsers of the other systems
//! have a call of their own for each.

mod on_mac;

pub use on_mac::{capture, dropped_files, font_families, paste};

/// The quality that the original asks for.
const JPEG_QUALITY: u8 = 90;
