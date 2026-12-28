//! How a screenshot of a Browser pane is asked for, so Chromium never hands back a tiled image.
//!
//! `Page.captureScreenshot` works out the size it was asked for and grows the view to it. A pane inside
//! another window cannot grow, so the picture stays the size of the pane, and Chromium fills the rest by
//! repeating it: the page, tiled in a grid. The size it asks for is
//!
//! - with a viewport override and no clip, the emulated view times the scale factors,
//! - with a clip, the clip times the scale factors times the clip's own scale,
//! - with no clip and `captureBeyondViewport`, a clip of the whole page,
//! - with none of those, nothing. The pane comes back as it is.
//!
//! So a capture of a pane never asks for more pixels than the pane holds, `widget x display scale`.
//!
//! Neither of those two numbers is read from Chromium when the capture is taken, and each can be wrong
//! either way. With no override the page reports the pane itself: `innerWidth x devicePixelRatio` is the
//! pane's pixel count to within two, and the planner lowers the recorded bound to it. Under an override
//! the page describes the emulated view, so the caller reads the pane when it takes the capture
//! ([`GuestCaptureSurface::current`]) and the planner lowers the bound to that.
//!
//! The page can also trail the browser's zoom. A clip is the page's CSS size times the browser's zoom,
//! and the page takes a new zoom only with its next drawn frame. See [`page_has_zoom`].
//!
//! Units:
//!
//! - A clip is in CSS pixels times the page zoom, and counts from the top of the document.
//! - `DOM.getBoxModel` answers in CSS pixels and counts from the top of the viewport.
//! - At clip scale 1 a capture has the page's own `devicePixelRatio`, so a density becomes a clip scale
//!   by dividing by it.
//! - What lies outside the viewport is painted only with `captureBeyondViewport`.

use serde::{Deserialize, Serialize};

use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    #[serde(serialize_with = "js::serialize")]
    pub width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    #[serde(serialize_with = "js::serialize")]
    pub x: f64,
    #[serde(serialize_with = "js::serialize")]
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CssRect {
    #[serde(serialize_with = "js::serialize")]
    pub x: f64,
    #[serde(serialize_with = "js::serialize")]
    pub y: f64,
    #[serde(serialize_with = "js::serialize")]
    pub width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub height: f64,
}

/// Where the recorded pane size came from: the pane's own report, or its window's size before it has
/// reported, which is too large. Only for the report a refused capture sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WidgetSource {
    Reported,
    Fallback,
}

/// The pane a page renders into. There is none for a page that is not in a pane.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestCaptureSurface {
    /// The pane's size, in the window's own units.
    pub widget: Size,
    pub widget_source: WidgetSource,
    /// Scale factor of the display the pane is on.
    #[serde(serialize_with = "js::serialize")]
    pub display_scale: f64,
    /// The pane's box read as the capture is taken, and only under a viewport override. The planner
    /// lowers its bound to it and never raises it. The refusal checks the image against `widget`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<Size>,
}

/// What the page says about itself, read just before the capture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageCaptureState {
    /// The page's zoom: window units per CSS pixel.
    #[serde(serialize_with = "js::serialize")]
    pub zoom: f64,
    /// Image pixels per CSS pixel of a capture with no clip.
    #[serde(serialize_with = "js::serialize")]
    pub device_pixel_ratio: f64,
    /// `innerWidth` and `innerHeight`, CSS pixels.
    pub viewport: Size,
    /// `scrollX` and `scrollY`, CSS pixels.
    pub scroll: Point,
    /// The whole document, CSS pixels.
    pub content: Size,
    /// A viewport override is on, so a capture with no clip asks for a size.
    pub emulated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CaptureTarget {
    Viewport,
    FullPage,
    /// A box as `DOM.getBoxModel` answers it: CSS pixels, relative to the viewport.
    Element {
        #[serde(rename = "box")]
        bounds: CssRect,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CaptureClip {
    #[serde(serialize_with = "js::serialize")]
    pub x: f64,
    #[serde(serialize_with = "js::serialize")]
    pub y: f64,
    #[serde(serialize_with = "js::serialize")]
    pub width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub height: f64,
    #[serde(serialize_with = "js::serialize")]
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturePlan {
    pub clip: Option<CaptureClip>,
    pub capture_beyond_viewport: bool,
    /// Image pixels per CSS pixel. Divide an image coordinate by it for a CSS one.
    #[serde(serialize_with = "js::serialize")]
    pub pixels_per_css_pixel: f64,
    /// The pane's pixels set the size, and not the page's own density.
    pub limited_by_pane: bool,
}

/// The density below which a capture counts as less than 1:1 and is worth a note to the agent. Just
/// under 1, so rounding at 1:1 stays quiet.
pub const BELOW_ONE_TO_ONE: f64 = 0.995;

/// Pixels two readings of one pane may differ by before they disagree. The pane's edge can land either
/// side of a pixel, and the page counts whole CSS pixels.
pub const SURFACE_BOUND_TOLERANCE_PX: f64 = 2.0;

/// How far the page's ratio may sit from the browser's zoom and still be the same zoom.
const ZOOM_AGREEMENT_TOLERANCE: f64 = 0.01;

/// The most pixels a capture of this pane can hold, as recorded.
#[must_use]
pub fn surface_pixel_bound(surface: &GuestCaptureSurface) -> Size {
    // Down, not to the nearest, because a bound one pixel past the real pane tiles a strip along that edge.
    Size {
        width: js::max(1.0, (surface.widget.width * surface.display_scale).floor()),
        height: js::max(1.0, (surface.widget.height * surface.display_scale).floor()),
    }
}

fn positive_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

/// The recorded bound, lowered to the page's own pixel count where the page says the pane is smaller.
///
/// Only ever lowered. Too few pixels cost resolution, and too many tile the image, which nothing after
/// this can catch when it fits a stale bound.
///
/// The page's count is close and not exact, within two pixels either way, so it is read twice. The
/// record stands unless it is past even the generous reading: a CSS pixel more than the page says, plus
/// the tolerance. Where it is past that, the bound becomes the careful one: a CSS pixel and a device
/// pixel less than the page says.
///
/// Not under an override, where the page's viewport is the emulated one.
fn within_page_pixels(recorded: Size, state: &PageCaptureState) -> Size {
    if state.emulated {
        return recorded;
    }
    let ratio = positive_or(state.device_pixel_ratio, 1.0);
    let cap = |recorded_pixels: f64, css_pixels: f64| {
        if !css_pixels.is_finite() || css_pixels <= 0.0 {
            return recorded_pixels;
        }
        let at_most = ((css_pixels + 1.0) * ratio).ceil();
        if at_most + SURFACE_BOUND_TOLERANCE_PX >= recorded_pixels {
            return recorded_pixels;
        }
        js::max(1.0, ((css_pixels - 1.0) * ratio).floor() - 1.0)
    };
    Size {
        width: cap(recorded.width, state.viewport.width),
        height: cap(recorded.height, state.viewport.height),
    }
}

/// The recorded bound, lowered where the pane read at capture time is smaller. A side that reads as no
/// size says nothing, and the record stands on it.
fn within_current_pane(recorded: Size, surface: &GuestCaptureSurface) -> Size {
    let Some(current) = surface.current else {
        return recorded;
    };
    let cap = |recorded_pixels: f64, current_side: f64| {
        if !current_side.is_finite() || current_side <= 0.0 {
            return recorded_pixels;
        }
        js::min(
            recorded_pixels,
            js::max(1.0, (current_side * surface.display_scale).floor()),
        )
    };
    Size {
        width: cap(recorded.width, current.width),
        height: cap(recorded.height, current.height),
    }
}

/// The bound a capture of this page is planned inside.
#[must_use]
pub fn planned_pixel_bound(surface: &GuestCaptureSurface, state: &PageCaptureState) -> Size {
    within_page_pixels(current_pane_pixel_bound(surface), state)
}

/// The bound as the pane read at capture time sets it, before the page's own count. A note uses it to
/// tell which of the two lowered it.
#[must_use]
pub fn current_pane_pixel_bound(surface: &GuestCaptureSurface) -> Size {
    within_current_pane(surface_pixel_bound(surface), surface)
}

/// The pane in window units as that bound sees it: the reading taken at capture time on a side where it
/// lowered the record, and the record on the other. Not rounded.
#[must_use]
pub fn current_pane_dip(surface: &GuestCaptureSurface) -> Size {
    let recorded = surface_pixel_bound(surface);
    let from_current = within_current_pane(recorded, surface);
    Size {
        width: match surface.current {
            Some(current) if from_current.width < recorded.width => current.width,
            _ => surface.widget.width,
        },
        height: match surface.current {
            Some(current) if from_current.height < recorded.height => current.height,
            _ => surface.widget.height,
        },
    }
}

/// The viewport override a page should have taken. A scale factor of 0 means the display's own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportOverride {
    #[serde(serialize_with = "js::serialize")]
    pub width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub device_scale_factor: f64,
}

/// Whether the page has laid itself out at the zoom the browser reports for it.
///
/// The ratio alone is not enough under an override: one with a scale factor of its own sends
/// `wanted / zoom`, so a page that has neither yet can show the same ratio by chance. The width catches
/// that, and alone it would miss a zoom that keeps the same layout width.
#[must_use]
pub fn page_has_zoom(
    state: &PageCaptureState,
    viewport_override: Option<ViewportOverride>,
    display_scale: f64,
) -> bool {
    let zoom = positive_or(state.zoom, 1.0);
    let scale_factor = positive_or(
        viewport_override.map_or(0.0, |applied| applied.device_scale_factor),
        positive_or(display_scale, 1.0),
    );
    let expected_ratio = scale_factor * zoom;
    if (state.device_pixel_ratio - expected_ratio).abs() > expected_ratio * ZOOM_AGREEMENT_TOLERANCE
    {
        return false;
    }
    // The page counts whole CSS pixels and the override is whole too, so each can round by one of its own.
    viewport_override
        .is_none_or(|applied| (state.viewport.width * zoom - applied.width).abs() <= zoom + 1.0)
}

/// The density at which `region` fills the pane's pixels on its tighter side.
fn density_to_fill(region: Size, bound: Option<Size>) -> f64 {
    bound.map_or(f64::INFINITY, |bound| {
        js::min(
            bound.width / js::max(1.0, region.width),
            bound.height / js::max(1.0, region.height),
        )
    })
}

fn clip_for(region: CssRect, density: f64, state: &PageCaptureState) -> CaptureClip {
    let zoom = positive_or(state.zoom, 1.0);
    CaptureClip {
        x: region.x * zoom,
        y: region.y * zoom,
        width: js::max(1.0, region.width) * zoom,
        height: js::max(1.0, region.height) * zoom,
        scale: density / positive_or(state.device_pixel_ratio, 1.0),
    }
}

fn within(region: CssRect, viewport: CssRect) -> bool {
    region.x >= viewport.x
        && region.y >= viewport.y
        && region.x + region.width <= viewport.x + viewport.width
        && region.y + region.height <= viewport.y + viewport.height
}

/// Plans one capture.
///
/// `density_scale` is the byte budget's downscale, 1 on a first attempt. It multiplies the density the
/// plan would use, and forces a clip, because a clip is the only thing that changes a capture's size.
///
/// With no `surface` nothing bounds the page (it has a window of its own), so it keeps its own density
/// and Chromium's own full page capture, which grows a real view correctly.
#[must_use]
pub fn plan_capture(
    state: &PageCaptureState,
    target: &CaptureTarget,
    surface: Option<&GuestCaptureSurface>,
    density_scale: f64,
) -> CapturePlan {
    let density_scale = js::min(1.0, positive_or(density_scale, 1.0));
    let natural_density = positive_or(state.device_pixel_ratio, 1.0);
    let bound = surface.map(|surface| planned_pixel_bound(surface, state));
    let viewport = CssRect {
        x: state.scroll.x,
        y: state.scroll.y,
        width: state.viewport.width,
        height: state.viewport.height,
    };
    let unclipped = |capture_beyond_viewport| CapturePlan {
        clip: None,
        capture_beyond_viewport,
        pixels_per_css_pixel: natural_density,
        limited_by_pane: false,
    };
    // On a pane, up to 1:1 even when the page itself is zoomed out below that, so an element on a
    // fitted desktop layout can still be read.
    let wanted = if bound.is_some() {
        js::max(1.0, natural_density)
    } else {
        natural_density
    };
    let clipped = |region: CssRect| {
        let fill = density_to_fill(
            Size {
                width: region.width,
                height: region.height,
            },
            bound,
        );
        let density = js::min(wanted, fill) * density_scale;
        CapturePlan {
            clip: Some(clip_for(region, density, state)),
            // Only when it leaves the viewport: the flag also hides the scrollbars for the capture.
            capture_beyond_viewport: !within(region, viewport),
            pixels_per_css_pixel: density,
            limited_by_pane: fill < wanted,
        }
    };

    match target {
        CaptureTarget::Viewport => {
            // With no clip, Chromium is asked for this many pixels under an override and for nothing
            // without one, so the capture is safe exactly when that fits.
            let natural_fits = bound.is_none_or(|bound| {
                !state.emulated
                    || (js::round(state.viewport.width * natural_density) <= bound.width
                        && js::round(state.viewport.height * natural_density) <= bound.height)
            });
            if natural_fits && density_scale >= 1.0 {
                return unclipped(false);
            }
            let fill = density_to_fill(state.viewport, bound);
            // Never above the page's own density. A viewport shot is the page as it renders.
            let density = js::min(natural_density, fill) * density_scale;
            CapturePlan {
                clip: Some(clip_for(viewport, density, state)),
                capture_beyond_viewport: false,
                pixels_per_css_pixel: density,
                limited_by_pane: fill < natural_density,
            }
        }
        CaptureTarget::FullPage => {
            if bound.is_none() && density_scale >= 1.0 {
                return unclipped(true);
            }
            clipped(CssRect {
                x: 0.0,
                y: 0.0,
                width: state.content.width,
                height: state.content.height,
            })
        }
        // The box counts from the viewport, and the clip from the document.
        CaptureTarget::Element { bounds } => clipped(CssRect {
            x: bounds.x + state.scroll.x,
            y: bounds.y + state.scroll.y,
            width: bounds.width,
            height: bounds.height,
        }),
    }
}
