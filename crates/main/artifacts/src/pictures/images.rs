//! A picture as a file: its PNG, its JPEG, and the smaller one an agent sees.

use std::sync::Arc;

use crate::pictures::picture::{
    BitmapOrder, BitmapShape, PictureThreads, RgbaPicture, Stop, encode_png, scale_down,
};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportLevel, ran_for_bucket,
};
use kangentic_shared_domain::js;
use serde::Serialize;
use tokio::time::Instant;

use super::LabeledFrame;
use super::talk::is_empty;
use crate::blocking;
use crate::canvas::motion_steps::strip_picture;
use crate::error::{Result, failed};

/// Claude refuses a side past 2000 pixels once a conversation holds many pictures.
const MAX_SHOWN_SIDE: f64 = 2000.0;
const MAX_SHOWN_BYTES: usize = 3_500_000;
/// An answer past 1 MiB never reaches an agent on a host, and base64 makes a picture a third larger.
const MAX_SHOWN_BYTES_OVER_LINK: usize = 700_000;
const SHOWN_JPEG_QUALITY: u8 = 85;
const MOTION_STRIP_SIDE: f64 = 2000.0;

/// What a PNG is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PicturePurpose {
    Agent,
    AgentSized,
    MotionStep,
    MotionStrip,
    Copy,
    LinkOriginal,
}

impl PicturePurpose {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::AgentSized => "agent_sized",
            Self::MotionStep => "motion_step",
            Self::MotionStrip => "motion_strip",
            Self::Copy => "copy",
            Self::LinkOriginal => "link_original",
        }
    }
}

/// Makes the PNGs, on the threads of the picture worker.
pub struct PicturePngs {
    threads: Arc<PictureThreads>,
    reporter: ChokepointReporter,
}

impl PicturePngs {
    #[must_use]
    pub fn new(threads: Arc<PictureThreads>, reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            threads,
            reporter: ChokepointReporter::new("artifact_picture_png", reports),
        }
    }

    /// `imagePng(image, purpose)`. When the thread fails, that is reported, and the PNG is made without it. An
    /// empty picture is no bytes.
    ///
    /// # Errors
    /// When the pixels do not match the size.
    pub async fn png(
        &self,
        picture: &Arc<RgbaPicture>,
        purpose: PicturePurpose,
    ) -> Result<Vec<u8>> {
        if is_empty(picture) {
            return Ok(Vec::new());
        }
        let RgbaPicture {
            width,
            height,
            rgba,
        } = &**picture;
        if rgba.len() as u64 == u64::from(*width) * u64::from(*height) * 4 {
            let shape = BitmapShape {
                width: *width,
                height: *height,
                order: BitmapOrder::Rgba,
            };
            let started = Instant::now();
            match self.threads.encode(rgba.clone(), shape).await {
                Ok(png) => return Ok(png),
                Err(error) => {
                    let mut tags = error.tags();
                    tags.insert("stage".to_owned(), "encode".to_owned());
                    let ran = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
                    let detail_tags = [
                        ("caller".to_owned(), purpose.as_str().to_owned()),
                        ("ran_for".to_owned(), ran_for_bucket(ran).to_string()),
                    ];
                    let details = ChokepointDetails {
                        tags,
                        detail_tags: detail_tags.into(),
                        level: ReportLevel::Warning,
                        ..ChokepointDetails::default()
                    };
                    let error = Caught::named("PictureThreadError", &error.to_string());
                    self.reporter.report(&error, details);
                }
            }
        }
        let picture = Arc::clone(picture);
        blocking(move || encode_png(&picture).map_err(|error| failed(&error.to_string()))).await
    }
}

/// `image.toJPEG(quality)`. The bytes are not those of Chromium's encoder.
///
/// # Errors
/// When the pixels do not match the size.
pub(super) fn jpeg(picture: &RgbaPicture, quality: u8) -> Result<Vec<u8>> {
    let colors: Vec<u8> = picture
        .rgba
        .chunks_exact(4)
        .flat_map(|pixel| pixel.iter().take(3))
        .copied()
        .collect();
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, quality)
        .encode(
            &colors,
            picture.width,
            picture.height,
            ExtendedColorType::Rgb8,
        )
        .map_err(|error| failed(&error.to_string()))?;
    Ok(bytes)
}

fn resized(picture: &RgbaPicture, width: u32, height: u32) -> Result<RgbaPicture> {
    scale_down(picture, width, height, &Stop::default())
        .map(std::borrow::Cow::into_owned)
        .map_err(|error| failed(&error.to_string()))
}

/// `image.resize({ width })`: Electron keeps the shape, and works it out in single precision.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "the sides of a picture are small whole numbers"
)]
pub(super) fn resized_to_width(picture: &RgbaPicture, width: u32) -> Result<RgbaPicture> {
    let shape = picture.width as f32 / picture.height.max(1) as f32;
    let height = (width as f32 * (1.0 / shape)).round().max(1.0) as u32;
    resized(picture, width, height)
}

/// `motionStrip(frames)`: the pictures of a motion check side by side, no side past 2000 pixels. `None` for no
/// pictures, or for one whose pixels do not match its size. It keeps its thread busy.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a width that gets smaller stays in its range"
)]
pub fn motion_strip(frames: &[LabeledFrame]) -> Option<RgbaPicture> {
    let widest = f64::from(frames.iter().map(|frame| frame.image.width).max()?);
    let tallest = f64::from(frames.iter().map(|frame| frame.image.height).max()?);
    let count = u32::try_from(frames.len()).ok()?;
    let scale = (MOTION_STRIP_SIDE / (widest * f64::from(count)).max(tallest)).min(1.0);
    let sized = frames.iter().map(|frame| {
        if scale < 1.0 {
            let width = js::round(f64::from(frame.image.width) * scale).max(1.0) as u32;
            resized_to_width(&frame.image, width).ok()
        } else {
            Some(RgbaPicture::clone(&frame.image))
        }
    });
    strip_picture(&sized.collect::<Option<Vec<_>>>()?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ShownPictureType {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
}

/// The picture an agent sees in the answer to its call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownPicture {
    pub base64: String,
    pub mime_type: ShownPictureType,
    pub width: u32,
    pub height: u32,
}

/// `shownPicture(image, fullPng, overLink)`: the picture small enough for an answer, or `None` when even its
/// JPEG is too large. `full_png` is the PNG of the picture as it is, which the caller may have already.
/// `sized_png` makes that of a smaller one, see [`PicturePngs::png`].
///
/// # Errors
/// When a PNG cannot be made.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a side that gets smaller stays in its range"
)]
pub async fn shown_picture<Full, Sized>(
    picture: &Arc<RgbaPicture>,
    full_png: impl FnOnce() -> Full + Send,
    over_link: bool,
    sized_png: impl FnOnce(Arc<RgbaPicture>) -> Sized + Send,
) -> Result<Option<ShownPicture>>
where
    Full: Future<Output = Result<Vec<u8>>> + Send,
    Sized: Future<Output = Result<Vec<u8>>> + Send,
{
    let limit = if over_link {
        MAX_SHOWN_BYTES_OVER_LINK
    } else {
        MAX_SHOWN_BYTES
    };
    let longest = f64::from(picture.width.max(picture.height).max(1));
    let scale = (MAX_SHOWN_SIDE / longest).min(1.0);
    let side = |side: u32| js::round(f64::from(side) * scale).max(1.0) as u32;
    let (width, height) = (side(picture.width), side(picture.height));
    let (sized, png) = if scale < 1.0 {
        let full = Arc::clone(picture);
        let sized = Arc::new(blocking(move || resized(&full, width, height)).await?);
        let png = sized_png(Arc::clone(&sized)).await?;
        (sized, png)
    } else {
        (Arc::clone(picture), full_png().await?)
    };
    let shown = |bytes: Vec<u8>, mime_type| ShownPicture {
        base64: BASE64_STANDARD.encode(bytes),
        mime_type,
        width,
        height,
    };
    if png.len() <= limit {
        return Ok(Some(shown(png, ShownPictureType::Png)));
    }
    let jpeg = blocking(move || jpeg(&sized, SHOWN_JPEG_QUALITY)).await?;
    Ok((jpeg.len() <= limit).then(|| shown(jpeg, ShownPictureType::Jpeg)))
}
