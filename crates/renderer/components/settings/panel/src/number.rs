//! A number as text.

/// `String(value)`, for the sizes the screens have.
#[must_use]
pub fn text(value: f64) -> String {
    // Makes -0 a 0, which JavaScript writes with no sign.
    format!("{}", value + 0.0)
}
