//! The scripts that the Browser pane runs in the page it shows, as files of the app. They are filled here as the app does it, so that this
//! program is built without the screens. A test of the pane holds how the app fills them.
use serde_json::Value;

macro_rules! script {
    ($name:literal) => {
        include_str!(concat!(
            "../../../renderer/components/browser/src/scripts/",
            $name,
            ".js"
        ))
    };
}

/// Holds the outline of Mark mode off while a picture is taken.
pub const HOLD_OUTLINE: &str = script!("mark-capture-hold");
pub const RELEASE_OUTLINE: &str = script!("mark-capture-release");
pub const CLEAR_OUTLINE: &str = script!("mark-hover-clear");

fn call_layer(call: &str) -> String {
    let layer = script!("annotation-layer");
    format!("{layer}\nwindow.__kangenticAnnotations.{call};")
}

/// Draws the annotations of this state into the page.
pub fn draw_annotations(state: &Value) -> String {
    call_layer(&format!("render({state})"))
}

/// Answers when a badge is clicked.
pub fn next_badge_click() -> String {
    call_layer("nextBadgeClick()")
}

/// What stands at this point, as an agent would look for it.
pub fn pick_at_point(x: f64, y: f64) -> String {
    let (find, describe) = (script!("element-at-point"), script!("fingerprint"));
    format!(
        "(function () {{\n{find}\n{describe}\n  var el = elementAtPoint({x}, {y});\n  return el ? captureFingerprint(el) : null;\n}})();"
    )
}

/// Outlines what a click there would pick.
pub fn hover_at_point(x: f64, y: f64) -> String {
    let outline = script!("hover-at-point").replace("POINT", &format!("{x}, {y}"));
    format!(
        "(function () {{\n{}\n{outline}",
        script!("element-at-point")
    )
}
