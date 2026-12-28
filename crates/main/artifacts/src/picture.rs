//! Makes a PNG of a picture: of an HEIC file, which the window cannot show, and of a bitmap the app holds.
//!
//! [`PictureThreads`] does the work on a thread of its own. An HEIC takes seconds, and one that is damaged can
//! crash or hang the code that reads it.
//!
//! Reading an HEIC itself is behind [`HeifDecoder`], which has no implementation yet. The original's libheif is
//! LGPL-3.0 and needs a C build, and the decoders written in Rust are still young.

mod decode;
mod threads;

pub use decode::{
    BitmapOrder, BitmapShape, DecodedPicture, HeifDecoder, HeifImage, PictureError, PictureLimits,
    RgbaPicture, Stop, bitmap_picture, decode_heic, encode_png, fitted_size, picture_to_png,
    png_that_fits, scale_down,
};
pub use threads::{
    ENCODE_TIMEOUT, PICTURE_THREAD_TIMEOUT, PictureJob, PictureThreadError, PictureThreads,
    PictureWork, PictureWorker,
};

/// `isHeic(extension)`: `extension` is in lower case and has its dot.
#[must_use]
pub fn is_heic(extension: &str) -> bool {
    matches!(extension, ".heic" | ".heif")
}

/// A picture file larger than this is not read.
pub const MAX_PICTURE_FILE_BYTES: u64 = 200 * 1024 * 1024;
/// A picture with more pixels than this is not drawn.
pub const MAX_PICTURE_PIXELS: u64 = 64_000_000;
/// The longest edge of the PNG.
pub const MAX_PICTURE_EDGE: u32 = 4096;
