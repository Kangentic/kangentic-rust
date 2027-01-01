//! The pixels of a picture, and the PNG made from them.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_shared_content::artifacts::local_artifacts::MAX_ARTIFACT_FILE_BYTES;
use kangentic_shared_domain::js;

use super::{MAX_PICTURE_EDGE, MAX_PICTURE_PIXELS};

/// Each time the PNG is too large, its longest edge gets this much shorter.
const SHRINK_STEP: f64 = 0.7;
const SMALLEST_EDGE: u32 = 256;

/// Why there is no PNG.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PictureError {
    /// `PictureFileError`: the file is at fault, and not the app.
    #[error("{0}")]
    File(&'static str),
    #[error("A PNG of the picture does not fit one file of a version.")]
    DoesNotFit,
    #[error("The bitmap does not match its size.")]
    WrongSize,
    #[error("The PNG could not be written: {0}")]
    Encoding(String),
    /// Nobody waits for the picture any more. The original ends the thread.
    #[error("The picture was given up.")]
    Stopped,
}

/// Tells a piece of work that nobody waits for it any more.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Fails once [`Stop::stop`] was called.
    pub fn check(&self) -> Result<(), PictureError> {
        if self.0.load(Ordering::Relaxed) {
            return Err(PictureError::Stopped);
        }
        Ok(())
    }
}

/// Four bytes for each pixel: red, green, blue and alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaPicture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A PNG and its size in pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedPicture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The order of the colors in a bitmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitmapOrder {
    Rgba,
    Bgra,
}

/// What a bitmap of the window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitmapShape {
    pub width: u32,
    pub height: u32,
    pub order: BitmapOrder,
}

/// How large a picture, and the PNG made from it, can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureLimits {
    pub max_pixels: u64,
    pub max_edge: u32,
    pub max_png_bytes: u64,
}

impl Default for PictureLimits {
    fn default() -> Self {
        Self {
            max_pixels: MAX_PICTURE_PIXELS,
            max_edge: MAX_PICTURE_EDGE,
            max_png_bytes: MAX_ARTIFACT_FILE_BYTES,
        }
    }
}

/// One picture of an HEIC file.
pub trait HeifImage {
    fn width(&self) -> u32;
    fn height(&self) -> u32;
    /// The pixels as red, green, blue and alpha with 8 bits each and no gap between two rows, or `None` when
    /// they cannot be read.
    fn pixels(&self) -> Option<Vec<u8>>;
}

/// Reads an HEIC file. The original uses libheif 1.23.7 through `libheif-js`.
pub trait HeifDecoder: Send + Sync {
    /// The top-level images in the order libheif lists them, or `None` when the file cannot be read.
    fn images<'a>(&self, bytes: &'a [u8]) -> Option<Vec<Box<dyn HeifImage + 'a>>>;
}

fn is_iso_media(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && bytes.get(4..8) == Some(b"ftyp".as_slice())
}

/// `decodeHeic(bytes, limits)`: the first image, also when the file says that another is its main one.
pub fn decode_heic(
    decoder: &dyn HeifDecoder,
    bytes: &[u8],
    limits: PictureLimits,
) -> Result<RgbaPicture, PictureError> {
    if !is_iso_media(bytes) {
        return Err(PictureError::File("The file is not an HEIC."));
    }
    let images = decoder.images(bytes);
    let images = images.ok_or(PictureError::File("The HEIC could not be read."))?;
    let image = images.first();
    let image = image.ok_or(PictureError::File("The HEIC holds no image."))?;
    let (width, height) = (image.width(), image.height());
    if width < 1 || height < 1 {
        return Err(PictureError::File("The picture has no size."));
    }
    if u64::from(width) * u64::from(height) > limits.max_pixels {
        return Err(PictureError::File(
            "The picture has more pixels than are drawn.",
        ));
    }
    let pixels = image.pixels();
    let rgba = pixels.ok_or(PictureError::File("The HEIC image could not be decoded."))?;
    check_size(&rgba, width, height)?;
    Ok(RgbaPicture {
        width,
        height,
        rgba,
    })
}

fn check_size(pixels: &[u8], width: u32, height: u32) -> Result<(), PictureError> {
    let expected = (u64::from(width) * u64::from(height)).checked_mul(4);
    if expected != Some(pixels.len() as u64) {
        return Err(PictureError::WrongSize);
    }
    Ok(())
}

/// `fittedSize(width, height, maxEdge)`: the size with the same shape whose longer edge fits. It never grows.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the result is between 1 and the edge that went in"
)]
pub fn fitted_size(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let scale = (f64::from(max_edge) / f64::from(width.max(height))).min(1.0);
    let fit = |edge: u32| js::round(f64::from(edge) * scale).max(1.0) as u32;
    (fit(width), fit(height))
}

/// Where each of `parts` equal parts of `whole` starts and ends. A part has at least one.
fn part_of(whole: u32, parts: u32, index: u32) -> (usize, usize) {
    let start = |index: u32| (u64::from(index) * u64::from(whole) / u64::from(parts)) as usize;
    let first = start(index);
    (first, start(index + 1).max(first + 1))
}

/// `scaleDown(picture, width, height)`: each new pixel is the average of those it covers.
pub fn scale_down<'a>(
    picture: &'a RgbaPicture,
    width: u32,
    height: u32,
    stop: &Stop,
) -> Result<Cow<'a, RgbaPicture>, PictureError> {
    check_size(&picture.rgba, picture.width, picture.height)?;
    if width >= picture.width && height >= picture.height {
        return Ok(Cow::Borrowed(picture));
    }
    let columns: Vec<_> = (0..width)
        .map(|column| part_of(picture.width, width, column))
        .collect();
    let stride = picture.width as usize * 4;
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for row in 0..height {
        stop.check()?;
        let (top, bottom) = part_of(picture.height, height, row);
        // A row past the last one is only asked for when the picture grows in this direction.
        let rows = picture
            .rgba
            .chunks_exact(stride)
            .skip(top)
            .take(bottom - top);
        let mut sums = vec![[0_u64; 4]; columns.len()];
        for source in rows {
            for (sum, &(left, right)) in sums.iter_mut().zip(&columns) {
                for pixel in source.chunks_exact(4).skip(left).take(right - left) {
                    for (total, value) in sum.iter_mut().zip(pixel) {
                        *total += u64::from(*value);
                    }
                }
            }
        }
        for (sum, (left, right)) in sums.iter().zip(&columns) {
            let count = ((bottom - top) * (right - left)) as u64;
            // `Math.round(sum / count)`. An average of bytes is a byte.
            let average =
                |total: &u64| u8::try_from((2 * total + count) / (2 * count)).unwrap_or(u8::MAX);
            rgba.extend(sum.iter().map(average));
        }
    }
    Ok(Cow::Owned(RgbaPicture {
        width,
        height,
        rgba,
    }))
}

/// `encodePng(picture)`: a PNG with no alpha when every pixel is opaque. Every row has the Paeth filter, and
/// the level is 6, as in the original. The bytes differ from its bytes, because the library is another one.
pub fn encode_png(picture: &RgbaPicture) -> Result<Vec<u8>, PictureError> {
    let RgbaPicture {
        width,
        height,
        rgba,
    } = picture;
    check_size(rgba, *width, *height)?;
    let is_opaque = rgba
        .chunks_exact(4)
        .all(|pixel| pixel.last() == Some(&u8::MAX));
    let (color, pixels) = if is_opaque {
        let colors = rgba.chunks_exact(4).flat_map(|pixel| pixel.iter().take(3));
        (png::ColorType::Rgb, Cow::Owned(colors.copied().collect()))
    } else {
        (png::ColorType::Rgba, Cow::Borrowed(rgba))
    };
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, *width, *height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_filter(png::Filter::Paeth);
    encoder.set_deflate_compression(png::DeflateCompression::Level(6));
    let written = encoder.write_header().and_then(|mut writer| {
        writer.write_image_data(&pixels)?;
        writer.finish()
    });
    written.map_err(|error| PictureError::Encoding(error.to_string()))?;
    Ok(bytes)
}

/// `bitmapPicture(pixels, shape)`: a bitmap of the window has its colors multiplied by their alpha. This takes
/// that back.
pub fn bitmap_picture(
    mut pixels: Vec<u8>,
    shape: BitmapShape,
) -> Result<RgbaPicture, PictureError> {
    check_size(&pixels, shape.width, shape.height)?;
    for pixel in pixels.chunks_exact_mut(4) {
        if shape.order == BitmapOrder::Bgra {
            pixel.swap(0, 2);
        }
        let Some((alpha, colors)) = pixel.split_last_mut() else {
            continue;
        };
        let alpha = u32::from(*alpha);
        if alpha == 255 || alpha == 0 {
            continue;
        }
        for color in colors {
            // `Math.min(255, Math.round((color * 255) / alpha))`
            let whole = (2 * u32::from(*color) * 255 + alpha) / (2 * alpha);
            *color = u8::try_from(whole).unwrap_or(u8::MAX);
        }
    }
    Ok(RgbaPicture {
        width: shape.width,
        height: shape.height,
        rgba: pixels,
    })
}

/// `pngThatFits(picture, limits)`: the largest PNG that is within the limits, tried from the largest down.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "an edge that gets shorter stays in its range"
)]
pub fn png_that_fits(
    picture: &RgbaPicture,
    limits: PictureLimits,
    stop: &Stop,
) -> Result<DecodedPicture, PictureError> {
    let mut edge = limits.max_edge.min(picture.width.max(picture.height));
    loop {
        stop.check()?;
        let (width, height) = fitted_size(picture.width, picture.height, edge);
        let png = encode_png(scale_down(picture, width, height, stop)?.as_ref())?;
        if png.len() as u64 <= limits.max_png_bytes {
            return Ok(DecodedPicture { png, width, height });
        }
        edge = (f64::from(edge) * SHRINK_STEP).floor() as u32;
        if edge < SMALLEST_EDGE {
            return Err(PictureError::DoesNotFit);
        }
    }
}

/// `pictureToPng(bytes, limits)`: a PNG of an HEIC file.
pub fn picture_to_png(
    decoder: &dyn HeifDecoder,
    bytes: &[u8],
    limits: PictureLimits,
    stop: &Stop,
) -> Result<DecodedPicture, PictureError> {
    png_that_fits(&decode_heic(decoder, bytes, limits)?, limits, stop)
}
