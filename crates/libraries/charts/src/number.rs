//! Numbers as the chart library rounds and writes them.

use kangentic_shared_domain::js;

/// `String(value)`, for the sizes a chart has.
#[must_use]
pub fn text(value: f64) -> String {
    // Makes -0 a 0, which JavaScript writes with no sign.
    format!("{}", value + 0.0)
}

fn to_places(value: f64, factor: f64) -> f64 {
    js::round(value * factor) / factor + 0.0
}

/// The four decimal places a bar and a sector are drawn with.
#[must_use]
pub fn round4(value: f64) -> f64 {
    to_places(value, 10_000.0)
}

/// [`round4`] as text.
#[must_use]
pub fn text4(value: f64) -> String {
    text(round4(value))
}

/// The three decimal places a curve is drawn with.
#[must_use]
pub fn text3(value: f64) -> String {
    text(to_places(value, 1_000.0))
}

/// The value on the way from one to the other.
#[must_use]
pub fn between(from: f64, to: f64, progress: f64) -> f64 {
    round4(from + progress * (to - from))
}
