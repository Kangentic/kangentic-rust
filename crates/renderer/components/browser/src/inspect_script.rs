//! The scripts of Mark mode. They stay JavaScript, because the page runs them, and are the original's letter for
//! letter.
//!
//! Mark mode is a canvas over the page. A drag draws, and a press that hardly moves picks the element under it.
//! The canvas takes every press, so the page never sees one, and the pane asks the page only what stands at a
//! point.
//!
//! The scripts name an element the way an agent looks for it in the code: a selector, its role and name, its test
//! id and classes, what holds it, a few styles and the start of its HTML.

use kangentic_shared_types::Number;

/// `elementAtPoint`, which looks past the layer of the annotations and the outline.
const ELEMENT_AT_POINT: &str = concat!("\n", include_str!("scripts/element-at-point.js"));
/// `captureFingerprint`
const FINGERPRINT: &str = concat!("\n", include_str!("scripts/fingerprint.js"));
/// Draws the outline of the element at `POINT`.
const HOVER: &str = include_str!("scripts/hover-at-point.js");

/// Takes the outline away.
pub const MARK_HOVER_CLEAR_SCRIPT: &str =
    concat!("\n", include_str!("scripts/mark-hover-clear.js"));

/// Holds the outline off for a capture. It answers once a frame without it is on the screen, and at once when
/// there was none.
pub const MARK_CAPTURE_HOLD_SCRIPT: &str =
    concat!("\n", include_str!("scripts/mark-capture-hold.js"));

/// Ends the hold of one capture.
pub const MARK_CAPTURE_RELEASE_SCRIPT: &str =
    concat!("\n", include_str!("scripts/mark-capture-release.js"));

/// Both numbers of a point, with 0 for one that is no number.
fn point(x: f64, y: f64) -> String {
    let finite = |value: f64| Number::new(if value.is_finite() { value } else { 0.0 });
    format!("{}, {}", finite(x), finite(y))
}

/// Gives the page's element at a point in the page's own pixels, or `null`.
#[must_use]
pub fn pick_at_point_script(x: f64, y: f64) -> String {
    let point = point(x, y);
    format!(
        "\n(function () {{\n{ELEMENT_AT_POINT}\n{FINGERPRINT}\n  var el = elementAtPoint({point});\n  \
         return el ? captureFingerprint(el) : null;\n}})();\n"
    )
}

/// Outlines the element that a click there would pick. It answers nothing.
#[must_use]
pub fn hover_at_point_script(x: f64, y: f64) -> String {
    let outline = HOVER.replace("POINT", &point(x, y));
    format!("\n(function () {{\n{ELEMENT_AT_POINT}\n{outline}")
}
