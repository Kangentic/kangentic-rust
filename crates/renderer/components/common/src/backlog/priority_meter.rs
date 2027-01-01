//! A priority as bars. The numbers are those of `priority/meter.json` in `@kangentic/branding` 2.19.0.

use dioxus::prelude::*;
use kangentic_shared_domain::js;

use crate::badges::pill::one_value;
use crate::outside::use_outside;

const BAR_WIDTH: f64 = 3.0;
const BAR_HEIGHT: f64 = 10.0;
const BAR_GAP: f64 = 2.0;
const BAR_RADIUS: f64 = 1.0;
const OPACITY_LIT: f64 = 1.0;
const OPACITY_UNLIT: f64 = 0.3;
const OPACITY_NONE: f64 = 0.45;

/// How many levels a scale can have before the app adds no more.
pub const MAX_PRIORITY_LEVELS: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct PriorityMeterBar {
    pub filled: bool,
    pub opacity: f64,
}

fn bar_count(level_count: usize) -> usize {
    level_count.saturating_sub(1).max(1)
}

/// The bars of a level, from the left.
#[must_use]
pub fn priority_meter_bars(level: i64, level_count: usize) -> Vec<PriorityMeterBar> {
    let count = bar_count(level_count);
    let lit = usize::try_from(level).unwrap_or(0).min(count);
    let unlit = if level > 0 {
        OPACITY_UNLIT
    } else {
        OPACITY_NONE
    };
    let bar = |index| PriorityMeterBar {
        filled: index < lit,
        opacity: if index < lit { OPACITY_LIT } else { unlit },
    };
    (0..count).map(bar).collect()
}

/// How wide the meter of a scale is.
#[must_use]
pub fn priority_meter_width(level_count: usize, device_pixel_ratio: f64) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a scale has a few levels")]
    let count = bar_count(level_count) as f64;
    count * snap_to_device_pixels(BAR_WIDTH, device_pixel_ratio)
        + (count - 1.0) * snap_to_device_pixels(BAR_GAP, device_pixel_ratio)
}

/// The length that is a whole number of the screen's own pixels, so every bar is as wide as the next.
#[must_use]
pub fn snap_to_device_pixels(length_px: f64, device_pixel_ratio: f64) -> f64 {
    js::round(length_px * device_pixel_ratio) / device_pixel_ratio
}

/// The bars alone. What stands around them says the priority's name.
#[component]
pub fn PriorityMeter(level: i64, level_count: usize, #[props(into)] color: String) -> Element {
    let ratio = use_outside().device_pixel_ratio();
    let width = snap_to_device_pixels(BAR_WIDTH, ratio);
    let gap = snap_to_device_pixels(BAR_GAP, ratio);
    let height = snap_to_device_pixels(BAR_HEIGHT, ratio);
    let color = one_value(&color);
    rsx! {
        span {
            class: "inline-flex shrink-0 items-center",
            style: "height:{height}px;gap:{gap}px",
            "aria-hidden": "true",
            "data-testid": "priority-meter",
            for (index, bar) in priority_meter_bars(level, level_count).into_iter().enumerate() {
                span {
                    key: "{index}",
                    class: "block",
                    "data-filled": if bar.filled { "true" },
                    style: "width:{width}px;height:{height}px;border-radius:{BAR_RADIUS}px;background-color:{color};opacity:{bar.opacity}",
                }
            }
        }
    }
}
