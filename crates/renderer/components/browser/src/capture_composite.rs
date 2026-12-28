//! The screenshot Send takes: the page, with the strokes that still show above it.

use std::rc::Rc;

use futures_util::FutureExt;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_common::page::document;
use kangentic_ui_utils_text::page::Timers;
use wasm_bindgen::JsCast as _;
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

use crate::guest_capture::{EMPTY_PNG_DATA_URL, capture_guest_frame_with_retry};
use crate::use_drawing_overlay::{DrawPoint, STROKE_COLOR, STROKE_WIDTH, Stroke, trace_stroke};
use crate::webview_types::{Answer, GuestImage, Webview};

/// About ten seconds in all, before Send says that the page gave nothing.
const SEND_CAPTURE_ATTEMPTS: u32 = 3;

/// A picture to draw strokes on.
#[derive(Debug, Clone, PartialEq)]
pub struct Composite {
    pub image: GuestImage,
    /// In the picture's own pixels.
    pub strokes: Vec<Stroke>,
    pub line_width: f64,
}

/// Draws on a picture.
pub trait CompositeCanvas {
    /// The result as a PNG data URL, in the size of the picture.
    fn draw(&self, composite: Composite) -> Answer<String>;
}

fn error(message: impl Into<String>) -> CaughtError {
    CaughtError {
        name: Some("Error".to_owned()),
        message: message.into(),
        ..CaughtError::default()
    }
}

/// `overlay` is the size of the canvas the strokes were drawn on.
fn composite_of(image: GuestImage, strokes: &[Stroke], overlay: (f64, f64)) -> Composite {
    let has_strokes = !strokes.is_empty() && overlay.0 > 0.0 && overlay.1 > 0.0;
    if !has_strokes {
        return Composite {
            image,
            strokes: Vec::new(),
            line_width: STROKE_WIDTH,
        };
    }
    let (scale_x, scale_y) = (image.width / overlay.0, image.height / overlay.1);
    let scaled = |point: &DrawPoint| DrawPoint {
        x: point.x * scale_x,
        y: point.y * scale_y,
    };
    let strokes = strokes.iter().filter(|stroke| !stroke.is_empty());
    Composite {
        strokes: strokes
            .map(|stroke| stroke.iter().map(scaled).collect())
            .collect(),
        line_width: STROKE_WIDTH * scale_x.max(scale_y),
        image,
    }
}

/// The PNG in base64.
///
/// # Errors
/// When the page gave no picture, or as the page fails.
pub async fn composite_capture(
    webview: &dyn Webview,
    timers: &Rc<dyn Timers>,
    canvas: &dyn CompositeCanvas,
    strokes: &[Stroke],
    overlay: (f64, f64),
) -> Result<String, CaughtError> {
    let frame = capture_guest_frame_with_retry(webview, timers, SEND_CAPTURE_ATTEMPTS).await?;
    let image = frame.ok_or_else(|| error(t!("The page gave no screenshot")))?;
    let data_url = canvas.draw(composite_of(image, strokes, overlay)).await?;
    Ok(strip_data_url(&data_url).to_owned())
}

/// The base64 of a PNG data URL.
#[must_use]
pub(crate) fn strip_data_url(data_url: &str) -> &str {
    data_url
        .strip_prefix(EMPTY_PNG_DATA_URL)
        .unwrap_or(data_url)
}

/// [`CompositeCanvas`] on the app's own page.
#[derive(Debug, Clone, Copy, Default)]
pub struct PageCanvas;

impl CompositeCanvas for PageCanvas {
    fn draw(&self, composite: Composite) -> Answer<String> {
        draw(composite).boxed_local()
    }
}

/// The canvas and what draws on it.
fn canvas_of(width: f64, height: f64) -> Option<(HtmlCanvasElement, CanvasRenderingContext2d)> {
    let canvas = document()?.create_element("canvas").ok()?;
    let canvas: HtmlCanvasElement = canvas.dyn_into().ok()?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a picture has whole pixels"
    )]
    let size = (width as u32, height as u32);
    canvas.set_width(size.0);
    canvas.set_height(size.1);
    let context = canvas.get_context("2d").ok()??.dyn_into().ok()?;
    Some((canvas, context))
}

async fn draw(composite: Composite) -> Result<String, CaughtError> {
    let GuestImage {
        data_url,
        width,
        height,
    } = composite.image;
    let drawing = canvas_of(width, height);
    let (canvas, context) = drawing.ok_or_else(|| error("Could not get 2d canvas context"))?;

    let unreadable = || error("Failed to decode webview capture data URL");
    let image = HtmlImageElement::new().map_err(|_| unreadable())?;
    image.set_src(&data_url);
    JsFuture::from(image.decode())
        .await
        .map_err(|_| unreadable())?;
    context
        .draw_image_with_html_image_element_and_dw_and_dh(&image, 0.0, 0.0, width, height)
        .map_err(|_| unreadable())?;

    context.set_stroke_style_str(STROKE_COLOR);
    context.set_line_width(composite.line_width);
    context.set_line_cap("round");
    context.set_line_join("round");
    for stroke in &composite.strokes {
        trace_stroke(&context, stroke);
    }
    let data_url = canvas.to_data_url_with_type("image/png");
    data_url.map_err(|_| error("Could not get 2d canvas context"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: f64, height: f64) -> GuestImage {
        GuestImage {
            data_url: String::new(),
            width,
            height,
        }
    }

    #[test]
    fn strokes_are_drawn_as_large_as_the_picture_is() {
        let stroke = vec![
            DrawPoint { x: 10.0, y: 20.0 },
            DrawPoint { x: 30.0, y: 40.0 },
        ];
        let strokes = [stroke, Vec::new()];
        let drawn = composite_of(image(800.0, 900.0), &strokes, (400.0, 300.0));
        assert_eq!(
            drawn.strokes,
            [[
                DrawPoint { x: 20.0, y: 60.0 },
                DrawPoint { x: 60.0, y: 120.0 }
            ]]
        );
        // The larger of the two scales.
        assert_eq!(drawn.line_width, 9.0);
        assert!(
            composite_of(image(800.0, 900.0), &strokes, (0.0, 300.0))
                .strokes
                .is_empty()
        );
    }

    #[test]
    fn only_a_png_loses_its_prefix() {
        assert_eq!(strip_data_url("data:image/png;base64,AAAA"), "AAAA");
        assert_eq!(
            strip_data_url("data:image/jpeg;base64,AAAA"),
            "data:image/jpeg;base64,AAAA"
        );
    }
}
