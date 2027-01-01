//! The color of a bar that fills up.

/// Green, then amber from 70 percent and red from 90.
#[must_use]
pub fn progress_color(percentage: f64) -> &'static str {
    if percentage >= 90.0 {
        "var(--kng-danger)"
    } else if percentage >= 70.0 {
        "var(--kng-warning)"
    } else {
        "var(--kng-active)"
    }
}
