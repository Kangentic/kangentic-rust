//! The comparison behind the Diff mode: `pixel-diff-client.ts`.
//!
//! The original has a worker compare. Here the page does, for a few milliseconds at a time. So there is no worker
//! that can fail to start, and `pixel_diff_worker` is never reported.

use std::cell::RefCell;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared as SharedFuture, join};
use js_sys::{Promise, Uint8Array};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_common::page;
use kangentic_ui_hooks::read_as_data_url::read_as_data_url;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::DiffImageSide;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use wasm_bindgen::{Clamped, JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, ImageBitmap, ImageBitmapOptions, ImageData, ImageEncodeOptions, OffscreenCanvas,
    OffscreenCanvasRenderingContext2d, ResizeQuality, Response,
};

use crate::app::{ChangesApp, use_changes_app};
use crate::diff_content::load_image;
use crate::pixel_diff_canvas::{PixelDiffCanvas, pixel_diff_canvas};
use crate::pixel_diff_worker::{Comparison, Picture};

/// The color of a changed pixel: strong, and unlike any other color of the pane.
const PIXEL_DIFF_COLOR: [u8; 3] = [255, 60, 199];
pub const PIXEL_DIFF_COLOR_CSS: &str = "rgb(255 60 199)";

/// How long rows are compared before the page may do something else, in milliseconds.
const SLICE_MS: f64 = 8.0;

/// How much the results of earlier comparisons may take, with the pictures they belong to. The original keeps a
/// result as long as something else holds both pictures. [`Shared`] cannot tell that, so the oldest ones go.
const KEPT_BYTES: usize = 64 * 1024 * 1024;

/// A side of a change that is a picture.
#[derive(Clone, PartialEq)]
pub struct DecodedSide {
    side: Shared<DiffImageSide>,
    pub width: f64,
    pub height: f64,
}

impl DecodedSide {
    #[must_use]
    pub fn of(side: Option<&Shared<DiffImageSide>>) -> Option<Self> {
        let side = side?;
        match &**side {
            DiffImageSide::Image { width, height, .. } => Some(Self {
                width: width.get(),
                height: height.get(),
                side: side.clone(),
            }),
            _ => None,
        }
    }

    #[must_use]
    pub fn data_url(&self) -> &str {
        match &*self.side {
            DiffImageSide::Image { data_url, .. } => data_url,
            _ => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PixelDiffOutcome {
    Done {
        mask_url: Shared<String>,
        changed_pixels: f64,
        total_pixels: f64,
    },
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PixelDiffState {
    Idle,
    Pending,
    Settled(PixelDiffOutcome),
}

type Sides = (DecodedSide, DecodedSide);
type Running = SharedFuture<LocalBoxFuture<'static, PixelDiffOutcome>>;

/// The comparisons of one window.
#[derive(Default)]
pub(crate) struct PixelDiffs {
    /// The newest is the last.
    done: RefCell<Vec<(Sides, PixelDiffOutcome)>>,
    running: RefCell<Vec<(Sides, Running)>>,
}

fn weight((sides, outcome): &(Sides, PixelDiffOutcome)) -> usize {
    let mask = match outcome {
        PixelDiffOutcome::Done { mask_url, .. } => mask_url.len(),
        PixelDiffOutcome::Failed => 0,
    };
    sides.0.data_url().len() + sides.1.data_url().len() + mask
}

impl PixelDiffs {
    fn kept(&self, sides: &Sides) -> Option<PixelDiffOutcome> {
        let done = self.done.borrow();
        let found = done.iter().find(|(of, _)| of == sides);
        found.map(|(_, outcome)| outcome.clone())
    }

    fn keep(&self, sides: Sides, outcome: PixelDiffOutcome) {
        let mut done = self.done.borrow_mut();
        done.push((sides, outcome));
        let mut total: usize = done.iter().map(weight).sum();
        while total > KEPT_BYTES && done.len() > 1 {
            total -= weight(&done.remove(0));
        }
    }
}

/// `computePixelDiff`: everybody who asks for a pair while it is compared waits for the same comparison.
fn compute_pixel_diff(app: &ChangesApp, sides: &Sides, scalable: bool) -> Running {
    let diffs = app.pixel_diffs();
    if let Some(outcome) = diffs.kept(sides) {
        return async move { outcome }.boxed_local().shared();
    }
    let running = diffs.running.borrow();
    if let Some((_, running)) = running.iter().find(|(of, _)| of == sides) {
        return running.clone();
    }
    drop(running);
    let (before, after) = sides;
    let size = |side: &DecodedSide| (side.width, side.height);
    let Some(canvas) = pixel_diff_canvas(size(before), size(after), scalable) else {
        return async { PixelDiffOutcome::Failed }.boxed_local().shared();
    };
    let (of, compared) = (app.clone(), sides.clone());
    let work = app.start(async move {
        let outcome = run_pixel_diff(&of, &compared, scalable, canvas).await;
        let diffs = of.pixel_diffs();
        diffs
            .running
            .borrow_mut()
            .retain(|(sides, _)| *sides != compared);
        if outcome != PixelDiffOutcome::Failed {
            diffs.keep(compared, outcome.clone());
        }
        outcome
    });
    // It waits for a picture first, so it is still running here.
    let running = work.boxed_local().shared();
    let entry = (sides.clone(), running.clone());
    diffs.running.borrow_mut().push(entry);
    running
}

async fn run_pixel_diff(
    app: &ChangesApp,
    (before, after): &Sides,
    scalable: bool,
    canvas: PixelDiffCanvas,
) -> PixelDiffOutcome {
    let decoded = if scalable {
        let scale = canvas.scale;
        match join(vector_bitmap(before, scale), vector_bitmap(after, scale)).await {
            (Ok(before), Ok(after)) => (before, after),
            // As in the original, nobody hears of a drawing that does not load again.
            _ => return PixelDiffOutcome::Failed,
        }
    } else {
        match join(raster_bitmap(before), raster_bitmap(after)).await {
            (Ok(before), Ok(after)) => (before, after),
            _ => return failed(app, "Error"),
        }
    };
    match compare(decoded, canvas).await {
        Ok(outcome) => outcome,
        Err(error) => {
            let name = error.dyn_ref::<js_sys::Error>();
            let name = name.map_or_else(|| "Error".to_owned(), |error| String::from(error.name()));
            failed(app, &name)
        }
    }
}

fn failed(app: &ChangesApp, name: &str) -> PixelDiffOutcome {
    let error = CaughtError {
        name: Some(name.to_owned()),
        message: "The pixel diff worker could not compare a pair.".to_owned(),
        ..CaughtError::default()
    };
    let elsewhere = &app.elsewhere;
    elsewhere.report_renderer_failure("changes", "pixel_diff_compare", &error);
    PixelDiffOutcome::Failed
}

/// A picture that is decoded. It gives its memory back when it is dropped.
struct Bitmap(ImageBitmap);

impl Drop for Bitmap {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// The browser decodes a blob on a thread of its own, and an `<img>` on the page's.
async fn raster_bitmap(side: &DecodedSide) -> Result<Bitmap, JsValue> {
    let window = page::window().ok_or("no window")?;
    let response: Response = JsFuture::from(window.fetch_with_str(side.data_url()))
        .await?
        .dyn_into()?;
    let blob: Blob = JsFuture::from(response.blob()?).await?.dyn_into()?;
    let bitmap = JsFuture::from(window.create_image_bitmap_with_blob(&blob)?).await?;
    Ok(Bitmap(bitmap.dyn_into()?))
}

/// The size is given, because a drawing need not have one of its own.
async fn vector_bitmap(side: &DecodedSide, scale: f64) -> Result<Bitmap, JsValue> {
    let window = page::window().ok_or("no window")?;
    let image = load_image(side.data_url()).await?;
    let options = ImageBitmapOptions::new();
    options.set_resize_width(whole(side.width * scale));
    options.set_resize_height(whole(side.height * scale));
    options.set_resize_quality(ResizeQuality::High);
    let bitmap = window
        .create_image_bitmap_with_html_image_element_and_image_bitmap_options(&image, &options)?;
    Ok(Bitmap(JsFuture::from(bitmap).await?.dyn_into()?))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "whole pixels of a picture the browser holds"
)]
fn whole(pixels: f64) -> u32 {
    pixels as u32
}

fn canvas_context(
    width: u32,
    height: u32,
) -> Result<(OffscreenCanvas, OffscreenCanvasRenderingContext2d), JsValue> {
    let canvas = OffscreenCanvas::new(width, height)?;
    let context = canvas.get_context("2d")?;
    let context = context.ok_or_else(|| js_sys::Error::new("2d canvas context unavailable"))?;
    Ok((canvas, context.dyn_into()?))
}

/// The pixels of a picture on the canvas both share.
fn picture_of(bitmap: Bitmap, width: u32, height: u32) -> Result<Picture, JsValue> {
    let (_, context) = canvas_context(width, height)?;
    context.draw_image_with_image_bitmap(&bitmap.0, 0.0, 0.0)?;
    let size = (bitmap.0.width() as usize, bitmap.0.height() as usize);
    drop(bitmap);
    let whole = context.get_image_data(0.0, 0.0, f64::from(width), f64::from(height))?;
    let pixels = whole.data().0;
    Ok(Picture { size, pixels })
}

/// Lets the page do what waits, such as a key or a drawing.
async fn give_way() -> Result<(), JsValue> {
    let wait = Promise::new(&mut |resolve, _| {
        if let Some(window) = page::window() {
            // Fails only for something that is not a function.
            let _ = window.set_timeout_with_callback(&resolve);
        }
    });
    JsFuture::from(wait).await.map(drop)
}

async fn compare(
    (before, after): (Bitmap, Bitmap),
    canvas: PixelDiffCanvas,
) -> Result<PixelDiffOutcome, JsValue> {
    let (width, height) = (whole(canvas.width), whole(canvas.height));
    let before = picture_of(before, width, height)?;
    give_way().await?;
    let after = picture_of(after, width, height)?;
    give_way().await?;
    let size = (width as usize, height as usize);
    let comparison = Comparison::new(before, after, size, PIXEL_DIFF_COLOR);
    let mut comparison =
        comparison.ok_or_else(|| js_sys::Error::new("Image sizes do not match"))?;
    let mut began = page::now();
    while comparison.step() {
        if page::now() - began >= SLICE_MS {
            give_way().await?;
            began = page::now();
        }
    }
    let (canvas, context) = canvas_context(width, height)?;
    let mask =
        ImageData::new_with_u8_clamped_array_and_sh(Clamped(comparison.mask()), width, height)?;
    context.put_image_data(&mask, 0.0, 0.0)?;
    let options = ImageEncodeOptions::new();
    options.set_type("image/png");
    let blob = JsFuture::from(canvas.convert_to_blob_with_options(&options)?).await?;
    let bytes = JsFuture::from(blob.dyn_into::<Blob>()?.array_buffer()).await?;
    let mask_url = read_as_data_url(&Uint8Array::new(&bytes).to_vec(), "image/png");
    Ok(PixelDiffOutcome::Done {
        mask_url: Shared::new(mask_url),
        changed_pixels: f64::from(comparison.changed_pixels()),
        total_pixels: f64::from(width) * f64::from(height),
    })
}

/// How the comparison of two pictures stands. Idle while the Diff mode is off or a side is no picture.
pub fn use_pixel_diff(
    before: Option<&DecodedSide>,
    after: Option<&DecodedSide>,
    enabled: bool,
    scalable: bool,
) -> PixelDiffState {
    let app = use_changes_app();
    let mut settled = use_signal(|| None::<(Sides, PixelDiffOutcome)>);
    let sides = before.cloned().zip(after.cloned()).filter(|_| enabled);
    let of = app.clone();
    use_effect_on((sides.clone(), scalable), move |(sides, scalable)| {
        let sides = sides.clone()?;
        let running = compute_pixel_diff(&of, &sides, *scalable);
        let life = Life::default();
        let end = life.clone().end_on_drop();
        drop(of.start(async move {
            let outcome = running.await;
            if !life.is_over() {
                settled.set(Some((sides, outcome)));
            }
        }));
        Some(end)
    });
    let Some(sides) = sides else {
        return PixelDiffState::Idle;
    };
    if let Some(outcome) = app.pixel_diffs().kept(&sides) {
        return PixelDiffState::Settled(outcome);
    }
    match &*settled.read() {
        Some((of, outcome)) if *of == sides => PixelDiffState::Settled(outcome.clone()),
        _ => PixelDiffState::Pending,
    }
}

#[cfg(test)]
#[path = "pixel_diff_client_tests.rs"]
mod tests;
