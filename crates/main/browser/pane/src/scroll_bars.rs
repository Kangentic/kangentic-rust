//! Chromium takes the scroll bars away for a picture past the viewport, and forgets to lay the page out again.

use serde_json::{Value, json};

/// No command brings them back, and a style that comes and goes does. The page's own scripts do not hear of a style sheet
/// that stands in no element.
const SCROLL_BARS_BACK: &str = "(() => {
  const before = [...document.adoptedStyleSheets];
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('html { overflow: hidden !important }');
  document.adoptedStyleSheets = [...before, sheet];
  void document.documentElement.clientWidth;
  document.adoptedStyleSheets = before;
})()";

/// What to give `Runtime.evaluate` once this command is answered, when it takes the scroll bars away. Nobody waits for that
/// answer. A page that does not give one keeps the bars it has.
#[must_use]
pub fn scroll_bars_back(method: &str, params: &Value) -> Option<Value> {
    let hides =
        method == "Page.captureScreenshot" && params["captureBeyondViewport"] == Value::Bool(true);
    hides.then(|| json!({ "expression": SCROLL_BARS_BACK, "silent": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_picture_past_the_viewport_takes_the_scroll_bars() {
        let picture = "Page.captureScreenshot";
        let past = json!({ "captureBeyondViewport": true });
        let back = scroll_bars_back(picture, &past).unwrap();
        assert_eq!(back["expression"], SCROLL_BARS_BACK);
        assert_eq!(scroll_bars_back("Page.reload", &past), None);
        for params in [json!({ "captureBeyondViewport": false }), Value::Null] {
            assert_eq!(scroll_bars_back(picture, &params), None);
        }
    }
}
