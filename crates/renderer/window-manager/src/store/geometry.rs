//! Places in pixels and in fractions of the overlay.

use serde::{Deserialize, Serialize};

use super::types::FractionalRect;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PixelRect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ContainerSize {
    pub width: f64,
    pub height: f64,
}

/// `Math.min`, which gives `NaN` when either is.
#[must_use]
pub(crate) fn min(first: f64, second: f64) -> f64 {
    if first.is_nan() || second.is_nan() {
        f64::NAN
    } else {
        first.min(second)
    }
}

/// `Math.max`, which gives `NaN` when either is.
#[must_use]
pub(crate) fn max(first: f64, second: f64) -> f64 {
    if first.is_nan() || second.is_nan() {
        f64::NAN
    } else {
        first.max(second)
    }
}

/// `value || 1`
#[must_use]
pub(crate) fn or_one(value: f64) -> f64 {
    if value == 0.0 || value.is_nan() {
        1.0
    } else {
        value
    }
}

/// `value` within the two bounds. The upper one is applied last, so it wins where they cross.
#[must_use]
pub fn clamp(value: f64, least: f64, most: f64) -> f64 {
    min(max(value, least), most)
}

#[must_use]
pub fn fractional_to_pixels(geometry: FractionalRect, container: ContainerSize) -> PixelRect {
    PixelRect {
        left: geometry.x * container.width,
        top: geometry.y * container.height,
        width: geometry.w * container.width,
        height: geometry.h * container.height,
    }
}

#[must_use]
pub fn pixels_to_fractional(rect: PixelRect, container: ContainerSize) -> FractionalRect {
    let width = or_one(container.width);
    let height = or_one(container.height);
    FractionalRect::new(
        rect.left / width,
        rect.top / height,
        rect.width / width,
        rect.height / height,
    )
}

const MIN_FRACTION: f64 = 0.12;

/// Keeps a window inside the overlay and no smaller than an eighth of it.
#[must_use]
pub fn clamp_geometry(geometry: FractionalRect) -> FractionalRect {
    clamp_to_overlay(geometry, MIN_FRACTION)
}

pub(crate) fn clamp_to_overlay(geometry: FractionalRect, least: f64) -> FractionalRect {
    let width = min(1.0, max(least, geometry.w));
    let height = min(1.0, max(least, geometry.h));
    FractionalRect::new(
        min(1.0 - width, max(0.0, geometry.x)),
        min(1.0 - height, max(0.0, geometry.y)),
        width,
        height,
    )
}

const CASCADE_STEP: f64 = 0.03;
const CASCADE_CYCLE: usize = 5;
const DEFAULT_WIDTH: f64 = 0.58;
const DEFAULT_HEIGHT: f64 = 0.7;

/// Where the next window opens: in the middle, a step further for each one that is open.
#[must_use]
pub fn default_window_geometry(open_index: usize) -> FractionalRect {
    #[expect(clippy::cast_precision_loss, reason = "it is below five")]
    let shift = (open_index % CASCADE_CYCLE) as f64 * CASCADE_STEP;
    clamp_geometry(FractionalRect::new(
        (1.0 - DEFAULT_WIDTH) / 2.0 + shift,
        (1.0 - DEFAULT_HEIGHT) / 2.0 + shift,
        DEFAULT_WIDTH,
        DEFAULT_HEIGHT,
    ))
}
