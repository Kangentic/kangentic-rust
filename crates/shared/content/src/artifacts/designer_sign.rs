//! The timing of the sign that the Designer works: an edge around the canvas, and its dots in the accent. Two pages
//! draw it, the app's and the one of an open canvas, so both take it from here.
//!
//! The original is `src/shared/artifacts/designer-sign.ts`, which came after 0.74.0.

/// One breath. `app.css` and the `viewer.css` of the canvas hold the same number.
pub const DESIGNER_BREATH_MS: f64 = 5000.0;

/// How long the sign takes to go once the turn ends. The breath runs on under it, or the fade would jump.
pub const DESIGNER_FADE_OUT_MS: i32 = 500;

/// The start of every breath on a page whose clock began at `time_origin`, which is `performance.timeOrigin`.
///
/// Each page has a timeline of its own, which begins when it loads. A breath that started at its zero would leave the
/// edge and the dots apart, and a page that is drawn again would begin anew.
#[must_use]
pub fn designer_breath_start(time_origin: f64) -> f64 {
    -(time_origin % DESIGNER_BREATH_MS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn takes_as_long() {
        for case in load(CRATE, "newer/designer-sign-times") {
            case.assert_returns(&(DESIGNER_BREATH_MS, DESIGNER_FADE_OUT_MS));
        }
    }

    #[test]
    fn starts_a_breath_at_the_same_time_on_every_page() {
        for case in load(CRATE, "newer/designer-breath-start") {
            case.assert_returns(&designer_breath_start(case.argument(0)));
        }
    }
}
