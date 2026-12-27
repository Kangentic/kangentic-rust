//! Makes a pasted picture smaller before it is attached.
//!
//! The browser decodes and encodes, behind [`Images`]. What to do with the answers is [`compress`].

use js_sys::{Array, Uint8Array};
use kangentic_i18n::t;
use kangentic_shared_content::board::image_fidelity::{IMAGE_LONG_EDGE_CAP, ImageDimensions, resize_target};
use kangentic_shared_types::Number;
use kangentic_ui_helpers_board::open::{TimedToastInput, ToastVariant};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, File, FilePropertyBag, ImageBitmap, ImageEncodeOptions, OffscreenCanvas,
    OffscreenCanvasRenderingContext2d,
};

use super::attachment_utils::{is_image_media_type, resolve_media_type};
use crate::outside::Outside;
use crate::page;

/// A picture smaller than this stays as it is.
pub const MIN_COMPRESS_BYTES: f64 = 500.0 * 1024.0;
/// The first quality that gets a picture under this is taken.
pub const TARGET_BYTES: f64 = 1.5 * 1024.0 * 1024.0;
pub const QUALITY_LADDER: [f64; 3] = [0.85, 0.75, 0.6];

/// The browser's pictures.
pub trait Images {
    type File;
    type Bitmap;
    type Encoded;
    type Error: std::fmt::Debug;

    fn decode(&self, file: &Self::File) -> impl Future<Output = Result<Self::Bitmap, Self::Error>>;

    /// Width and height in pixels.
    fn size(&self, bitmap: &Self::Bitmap) -> (f64, f64);

    /// Draws the picture at a size and gives it as `media_type`.
    fn encode(
        &self,
        bitmap: &Self::Bitmap,
        size: ImageDimensions,
        media_type: &str,
        quality: Option<f64>,
    ) -> impl Future<Output = Result<Self::Encoded, Self::Error>>;

    fn byte_length(&self, encoded: &Self::Encoded) -> f64;

    /// A WebP file with this name.
    fn file(&self, encoded: Self::Encoded, name: &str) -> Result<Self::File, Self::Error>;
}

/// What the browser says about a file.
#[derive(Debug, Clone, PartialEq)]
pub struct PastedFile {
    pub name: String,
    pub browser_type: String,
    pub byte_length: f64,
}

fn rename_to_webp(original: &str) -> String {
    let stem = original.rfind('.').map_or(original, |dot| &original[..dot]);
    format!("{stem}.webp")
}

/// The name and the type of a file that should be WebP. A browser that cannot write it gives a PNG without a word, as a
/// WebKit may, and an agent would be told that a PNG is a WebP.
fn named_as_written(webp_name: &str, given: &str) -> (String, &'static str) {
    if given == "image/png" {
        let stem = webp_name.strip_suffix(".webp").unwrap_or(webp_name);
        return (format!("{stem}.png"), "image/png");
    }
    (webp_name.to_owned(), "image/webp")
}

fn drawn_size(size: (f64, f64), long_edge: f64) -> ImageDimensions {
    resize_target(size.0, size.1, long_edge).unwrap_or(ImageDimensions {
        width: Number::new(size.0),
        height: Number::new(size.1),
    })
}

/// The smaller file, or `None` when the picture stays as it is.
pub async fn compress<Tools: Images>(
    images: &Tools,
    outside: &dyn Outside,
    file: &Tools::File,
    about: &PastedFile,
) -> Option<Tools::File> {
    let media_type = resolve_media_type(&about.name, &about.browser_type);
    let is_left_alone = !is_image_media_type(&media_type)
        || matches!(media_type.as_str(), "image/gif" | "image/svg+xml")
        || about.byte_length < MIN_COMPRESS_BYTES;
    if is_left_alone {
        return None;
    }
    match encode_smaller(images, outside, file, &media_type, &about.name).await {
        Ok(smaller) => smaller,
        Err(error) => {
            tracing::error!(?error, "a pasted picture could not be made smaller");
            outside.add_toast(warning(
                t!("Couldn't compress image"),
                t!("Sending the original instead."),
            ));
            None
        }
    }
}

fn warning(title: String, message: String) -> TimedToastInput {
    TimedToastInput {
        title,
        message: Some(message),
        variant: ToastVariant::Warning,
        reported: None,
    }
}

async fn encode_smaller<Tools: Images>(
    images: &Tools,
    outside: &dyn Outside,
    file: &Tools::File,
    media_type: &str,
    name: &str,
) -> Result<Option<Tools::File>, Tools::Error> {
    let bitmap = images.decode(file).await?;
    let size = images.size(&bitmap);
    if media_type == "image/png" && resize_target(size.0, size.1, IMAGE_LONG_EDGE_CAP).is_none() {
        return Ok(None);
    }
    let size = drawn_size(size, IMAGE_LONG_EDGE_CAP);
    let [first, others @ ..] = QUALITY_LADDER;
    let mut encoded = images.encode(&bitmap, size, "image/webp", Some(first)).await?;
    for quality in others {
        if images.byte_length(&encoded) <= TARGET_BYTES {
            break;
        }
        encoded = images.encode(&bitmap, size, "image/webp", Some(quality)).await?;
    }
    if images.byte_length(&encoded) > TARGET_BYTES {
        outside.add_toast(warning(
            t!("Image sent at lower quality"),
            t!("It was still large after compression."),
        ));
    }
    let name = if name.is_empty() { "image.webp" } else { name };
    images.file(encoded, &rename_to_webp(name)).map(Some)
}

/// The browser this page runs in.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserImages;

/// A decoded picture. It gives its memory back when it is dropped.
#[derive(Debug)]
pub struct DecodedImage(ImageBitmap);

impl Drop for DecodedImage {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Images for BrowserImages {
    type File = File;
    type Bitmap = DecodedImage;
    type Encoded = Blob;
    type Error = JsValue;

    async fn decode(&self, file: &File) -> Result<DecodedImage, JsValue> {
        let window = page::window().ok_or("no window")?;
        let bitmap = JsFuture::from(window.create_image_bitmap_with_blob(file)?).await?;
        Ok(DecodedImage(bitmap.dyn_into()?))
    }

    fn size(&self, bitmap: &DecodedImage) -> (f64, f64) {
        (f64::from(bitmap.0.width()), f64::from(bitmap.0.height()))
    }

    async fn encode(
        &self,
        bitmap: &DecodedImage,
        size: ImageDimensions,
        media_type: &str,
        quality: Option<f64>,
    ) -> Result<Blob, JsValue> {
        let (width, height) = (size.width.get(), size.height.get());
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "whole pixels of a picture the browser holds"
        )]
        let canvas = OffscreenCanvas::new(width as u32, height as u32)?;
        let context = canvas
            .get_context("2d")?
            .ok_or("OffscreenCanvas 2d context unavailable")?;
        let context: OffscreenCanvasRenderingContext2d = context.dyn_into()?;
        context.set_image_smoothing_enabled(true);
        // `web-sys` has no setter for it.
        js_sys::Reflect::set(&context, &"imageSmoothingQuality".into(), &"high".into())?;
        context.draw_image_with_image_bitmap_and_dw_and_dh(&bitmap.0, 0.0, 0.0, width, height)?;
        let options = ImageEncodeOptions::new();
        options.set_type(media_type);
        if let Some(quality) = quality {
            options.set_quality(quality);
        }
        let blob = JsFuture::from(canvas.convert_to_blob_with_options(&options)?).await?;
        blob.dyn_into()
    }

    fn byte_length(&self, encoded: &Blob) -> f64 {
        encoded.size()
    }

    fn file(&self, encoded: Blob, name: &str) -> Result<File, JsValue> {
        let (name, media_type) = named_as_written(name, &encoded.type_());
        let options = FilePropertyBag::new();
        options.set_type(media_type);
        options.set_last_modified(js_sys::Date::now());
        File::new_with_blob_sequence_and_options(&Array::of1(&encoded), &name, &options)
    }
}

/// The file to attach for a pasted one.
#[derive(Debug, Clone)]
pub struct CompressResult {
    pub file: File,
    pub compressed: bool,
}

/// Makes a pasted picture smaller, or leaves the file as it is.
pub async fn compress_clipboard_image(outside: &dyn Outside, input: File) -> CompressResult {
    let about = PastedFile {
        name: input.name(),
        browser_type: input.type_(),
        byte_length: input.size(),
    };
    match compress(&BrowserImages, outside, &input, &about).await {
        Some(file) => CompressResult {
            file,
            compressed: true,
        },
        None => CompressResult {
            file: input,
            compressed: false,
        },
    }
}

/// The picture as WebP, no longer than `long_edge` on its longest side.
///
/// # Errors
/// When the browser cannot decode or encode it.
pub async fn compress_image(input: &File, long_edge: f64, quality: f64) -> Result<Blob, JsValue> {
    let bitmap = BrowserImages.decode(input).await?;
    let size = drawn_size(BrowserImages.size(&bitmap), long_edge);
    BrowserImages
        .encode(&bitmap, size, "image/webp", Some(quality))
        .await
}

/// The bytes of the picture as PNG, or `None` when the browser cannot read it.
pub async fn encode_image_file_as_png(input: &File) -> Option<Vec<u8>> {
    let bitmap = BrowserImages.decode(input).await.ok()?;
    let size = drawn_size(BrowserImages.size(&bitmap), IMAGE_LONG_EDGE_CAP);
    let encoded = BrowserImages.encode(&bitmap, size, "image/png", None).await;
    let bytes = JsFuture::from(encoded.ok()?.array_buffer()).await.ok()?;
    Some(Uint8Array::new(&bytes).to_vec())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use futures_util::FutureExt;

    use super::*;

    /// A browser whose pictures are only sizes.
    struct Fake {
        size: Option<(f64, f64)>,
        /// The length each encoding comes out at, in turn.
        lengths: RefCell<Vec<f64>>,
        drawn: RefCell<Vec<(f64, f64, Option<f64>)>>,
    }

    impl Fake {
        fn new(size: Option<(f64, f64)>, lengths: &[f64]) -> Self {
            Self {
                size,
                lengths: RefCell::new(lengths.iter().rev().copied().collect()),
                drawn: RefCell::default(),
            }
        }
    }

    impl Images for Fake {
        type File = String;
        type Bitmap = (f64, f64);
        type Encoded = f64;
        type Error = &'static str;

        async fn decode(&self, _: &String) -> Result<(f64, f64), &'static str> {
            self.size.ok_or("GPU process crashed")
        }

        fn size(&self, bitmap: &(f64, f64)) -> (f64, f64) {
            *bitmap
        }

        async fn encode(
            &self,
            _: &(f64, f64),
            size: ImageDimensions,
            media_type: &str,
            quality: Option<f64>,
        ) -> Result<f64, &'static str> {
            assert_eq!(media_type, "image/webp");
            let drawn = (size.width.get(), size.height.get(), quality);
            self.drawn.borrow_mut().push(drawn);
            Ok(self.lengths.borrow_mut().pop().unwrap_or_default())
        }

        fn byte_length(&self, encoded: &f64) -> f64 {
            *encoded
        }

        fn file(&self, _: f64, name: &str) -> Result<String, &'static str> {
            Ok(name.to_owned())
        }
    }

    #[derive(Default)]
    struct Told(RefCell<Vec<(String, Option<String>)>>);

    impl Outside for Told {
        fn add_toast(&self, toast: TimedToastInput) {
            assert_eq!(toast.variant, ToastVariant::Warning);
            self.0.borrow_mut().push((toast.title, toast.message));
        }
    }

    type Toasts = Vec<(String, Option<String>)>;

    fn run(images: &Fake, media_type: &str, name: &str, byte_length: f64) -> (Option<String>, Toasts) {
        let outside = Told::default();
        let about = PastedFile {
            name: name.to_owned(),
            browser_type: media_type.to_owned(),
            byte_length,
        };
        let file = compress(images, &outside, &name.to_owned(), &about).now_or_never();
        (file.flatten(), outside.0.into_inner())
    }

    const LARGE: f64 = MIN_COMPRESS_BYTES + 1.0;

    #[test]
    fn a_file_is_named_after_what_the_browser_wrote() {
        let of = |given| named_as_written("shot.webp", given);
        assert_eq!(of("image/webp"), ("shot.webp".to_owned(), "image/webp"));
        assert_eq!(of("image/png"), ("shot.png".to_owned(), "image/png"));
    }

    /// The cases of `tests/unit/image-compress.test.ts`.
    #[test]
    fn a_picture_that_is_fine_stays_as_it_is() {
        let cases = [
            ("image/gif", "animation.gif", (4000.0, 2000.0), LARGE),
            ("image/svg+xml", "diagram.svg", (4000.0, 2000.0), LARGE),
            ("image/png", "screenshot.png", (1000.0, 800.0), LARGE),
            ("image/png", "screenshot.png", (1800.0, 900.0), LARGE),
            (
                "image/jpeg",
                "small.jpg",
                (4000.0, 2000.0),
                MIN_COMPRESS_BYTES - 1.0,
            ),
            ("application/pdf", "report.pdf", (4000.0, 2000.0), LARGE),
        ];
        for (media_type, name, size, byte_length) in cases {
            let images = Fake::new(Some(size), &[]);
            assert_eq!(
                run(&images, media_type, name, byte_length),
                (None, vec![]),
                "{name}"
            );
            assert!(images.drawn.borrow().is_empty(), "{name}");
        }
    }

    #[test]
    fn a_large_picture_shrinks_to_the_longest_side() {
        let cases = [
            ("photo.jpg", (1000.0, 800.0), (1000.0, 800.0), "photo.webp"),
            ("wide.jpg", (4000.0, 2000.0), (2000.0, 1000.0), "wide.webp"),
            ("tall.jpg", (1500.0, 4000.0), (750.0, 2000.0), "tall.webp"),
        ];
        for (name, size, drawn, renamed) in cases {
            let images = Fake::new(Some(size), &[1000.0]);
            let (file, toasts) = run(&images, "image/jpeg", name, LARGE);
            assert_eq!((file.as_deref(), toasts), (Some(renamed), vec![]));
            assert_eq!(*images.drawn.borrow(), [(drawn.0, drawn.1, Some(0.85))]);
        }
    }

    #[test]
    fn a_picture_that_stays_large_goes_down_the_qualities() {
        let too_large = TARGET_BYTES + 1.0;
        let images = Fake::new(Some((4000.0, 2000.0)), &[too_large, TARGET_BYTES]);
        assert_eq!(
            run(&images, "image/jpeg", "", LARGE),
            (Some("image.webp".to_owned()), vec![])
        );
        let qualities = |images: &Fake| {
            images
                .drawn
                .borrow()
                .iter()
                .map(|drawn| drawn.2)
                .collect::<Vec<_>>()
        };
        assert_eq!(qualities(&images), [Some(0.85), Some(0.75)]);

        let images = Fake::new(Some((4000.0, 2000.0)), &[too_large; 3]);
        let (file, toasts) = run(&images, "image/jpeg", "a.b.jpg", LARGE);
        assert_eq!(file.as_deref(), Some("a.b.webp"));
        assert_eq!(qualities(&images), QUALITY_LADDER.map(Some));
        let message = "It was still large after compression.".to_owned();
        assert_eq!(
            toasts,
            [("Image sent at lower quality".to_owned(), Some(message))]
        );
    }

    #[test]
    fn a_picture_the_browser_cannot_read_is_sent_as_it_is() {
        let (file, toasts) = run(&Fake::new(None, &[]), "image/png", "corrupt.png", LARGE);
        assert_eq!(file, None);
        let message = "Sending the original instead.".to_owned();
        assert_eq!(toasts, [("Couldn't compress image".to_owned(), Some(message))]);
    }
}
