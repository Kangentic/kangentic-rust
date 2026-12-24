//! The mouse and the keyboard of the main window, and waiting for what they do.

use std::path::PathBuf;
use std::time::Duration;

use kangentic_browser_driver::capture_bounds::Point;
use kangentic_browser_driver::selector::SelectorMatch;
use kangentic_browser_driver::{ClickButton, KeyPress, PageDriver};
use kangentic_shared_types::Number;
use serde_json::{Map, Value, json};
use tokio::time::sleep;

use super::ask::{Answer, clamp_number, in_words, string, text};
use super::inspector::Inspector;
use crate::blocking;
use crate::reply::Reply;

/// How long a native menu may take to open after the press.
const NATIVE_MENU_SETTLE_MS: i64 = 250;
const NATIVE_MENU_POLL: Duration = Duration::from_millis(10);

const HIDDEN_PAGE_NOTE: &str = "Sent. The preview window is hidden (minimized, or fully covered by another window), so the page is not painting: animations, requestAnimationFrame, ResizeObserver and screenshots wait until it is shown, and each drag step takes about 100 ms. Check the result with a DOM or store query, not a screenshot.";

/// `hiddenPageNote(window)`: said beside every input a hidden page got.
pub(super) async fn hidden_page_note(page: &PageDriver) -> Option<&'static str> {
    let visibility = page.evaluate("document.visibilityState", Default::default());
    let is_hidden = visibility.await.is_ok_and(|state| state == "hidden");
    is_hidden.then_some(HIDDEN_PAGE_NOTE)
}

/// `parseClickButton(value)`: the left one when nothing is said.
pub(super) fn click_button(value: Option<&Value>) -> Option<ClickButton> {
    let Some(value) = value else {
        return Some(ClickButton::Left);
    };
    match value.as_str()? {
        "left" => Some(ClickButton::Left),
        "right" => Some(ClickButton::Right),
        "middle" => Some(ClickButton::Middle),
        _ => None,
    }
}

/// `setTimeout`, which waits for at least a millisecond.
pub(super) async fn wait_ms(milliseconds: f64) {
    sleep(Duration::from_secs_f64(milliseconds.trunc().max(1.0) / 1000.0)).await;
}

/// `{ ok: true, note? }`
async fn sent(page: &PageDriver, mut answer: Map<String, Value>) -> Answer {
    if let Some(note) = hidden_page_note(page).await {
        answer.insert("note".to_owned(), json!(note));
    }
    Ok(Reply::ok(&answer))
}

fn done() -> Map<String, Value> {
    Map::from_iter([("ok".to_owned(), Value::Bool(true))])
}

fn no_element(detail: &str) -> Reply {
    Reply::error(404, "selector-not-found", detail)
}

/// `POST /type` with `{ text, selector, clearFirst }`
pub(super) async fn type_text(page: &PageDriver, body: &Value) -> Answer {
    let Some(typed) = string(body, "text") else {
        return Err(Reply::error(400, "missing-text", "`text` is required."));
    };
    if let Some(selector) = string(body, "selector") {
        let click = page.click(selector, SelectorMatch::First, ClickButton::Left);
        if !click.await? {
            return Err(no_element(&format!("No element matched {selector}.")));
        }
        if is_truthy(body.get("clearFirst")) {
            page.press_chord("Ctrl+a").await?;
            page.press_key(KeyPress {
                key: "Backspace".into(),
                code: Some("Backspace".into()),
                windows_virtual_key_code: Some(8),
                modifiers: None,
                text: None,
            })
            .await?;
        }
    }
    page.type_text(typed).await?;
    sent(page, done()).await
}

/// What `if (value)` asks.
fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// `POST /keypress` with `{ keys }`
pub(super) async fn press_keys(page: &PageDriver, body: &Value) -> Answer {
    let Some(keys) = string(body, "keys") else {
        return Err(Reply::error(400, "missing-keys", "`keys` is required."));
    };
    if !page.press_chord(keys).await? {
        let detail = format!("Could not parse key combo: {keys}.");
        return Err(Reply::error(400, "unknown-key", &detail));
    }
    sent(page, done()).await
}

/// `POST /drag` with `{ fromSelector, toSelector, steps }`. A part of a step does not count here.
pub(super) async fn drag(page: &PageDriver, body: &Value) -> Answer {
    let (Some(from), Some(to)) = (string(body, "fromSelector"), string(body, "toSelector")) else {
        let detail = "`fromSelector` and `toSelector` are required.";
        return Err(Reply::error(400, "missing-selectors", detail));
    };
    let steps = body.get("steps").and_then(Value::as_f64);
    let steps = steps.map(|steps| steps as u32);
    if !page.drag(from, to, steps, SelectorMatch::First).await? {
        return Err(no_element("Drag source or target selector did not match."));
    }
    sent(page, done()).await
}

impl Inspector {
    /// `POST /click` with `{ selector }` or `{ x, y, coordSpace }`, and `{ button }`
    pub(super) async fn click(&self, page: &PageDriver, body: &Value) -> Answer {
        let Some(button) = click_button(body.get("button")) else {
            let detail = "`button` must be left, right or middle.";
            return Err(Reply::error(400, "invalid-button", detail));
        };
        let mut answer = done();
        let pressed_at;
        if let Some(selector) = string(body, "selector") {
            pressed_at = self.parts.clock.now_ms();
            if !page.click(selector, SelectorMatch::First, button).await? {
                return Err(no_element(&format!("No element matched {selector}.")));
            }
        } else {
            let side = |name: &str| body.get(name).and_then(Value::as_f64);
            let (Some(x), Some(y)) = (side("x"), side("y")) else {
                let detail = "Provide either `selector` or both `x` and `y`.";
                return Err(Reply::error(400, "missing-target", detail));
            };
            let space = body.get("coordSpace").filter(|space| !space.is_null());
            let space = space.cloned().unwrap_or_else(|| json!("viewport"));
            let mut point = Point { x, y };
            // Anything else than `viewport` counts as a place in a screenshot.
            if space != "viewport" {
                let Some(layout) = page.layout_metrics().await else {
                    let detail = "Could not read deviceScaleFactor for image-space coordinate mapping.";
                    return Err(Reply::error(500, "coord-mapping-failed", detail));
                };
                point.x /= layout.device_scale_factor;
                point.y /= layout.device_scale_factor;
            }
            pressed_at = self.parts.clock.now_ms();
            page.press_and_release(point, button).await?;
            answer.insert("coordSpace".to_owned(), space);
            let dispatched = json!({ "x": Number::new(point.x), "y": Number::new(point.y) });
            answer.insert("dispatched".to_owned(), dispatched);
        }
        if button != ClickButton::Left {
            answer.insert("button".to_owned(), json!(button));
        }
        if button == ClickButton::Right {
            let menu = self.native_menu_after(pressed_at).await;
            answer.insert("nativeMenu".to_owned(), menu);
        }
        sent(page, answer).await
    }

    /// `nativeMenuAfterRightPress(pressedAt)`: which native menu the press opened. It is closed, so that it
    /// does not stay on the screen.
    pub(super) async fn native_menu_after(&self, pressed_at: i64) -> Value {
        let now = || self.parts.clock.now_ms();
        let deadline = now() + NATIVE_MENU_SETTLE_MS;
        loop {
            let menu = self.app.native_menu();
            if let Some(menu) = menu.filter(|menu| menu.opened_at >= pressed_at) {
                return json!({
                    "opened": true,
                    "kind": menu.kind,
                    "items": menu.labels,
                    "closed": self.app.close_native_menu(),
                    "afterMs": menu.opened_at - pressed_at,
                });
            }
            if now() >= deadline {
                return json!({ "opened": false });
            }
            sleep(NATIVE_MENU_POLL).await;
        }
    }

    /// `POST /drop-files` with `{ selector, paths }`
    pub(super) async fn drop_files(&self, page: &PageDriver, body: &Value) -> Answer {
        let Some(selector) = string(body, "selector") else {
            return Err(Reply::error(400, "missing-selector", "`selector` is required."));
        };
        let named = |path: &Value| {
            let path = path.as_str().filter(|path| !path.is_empty());
            path.map(str::to_owned)
        };
        let paths = body.get("paths").and_then(Value::as_array);
        let paths: Option<Vec<String>> = paths.and_then(|paths| paths.iter().map(named).collect());
        let Some(paths) = paths.filter(|paths| !paths.is_empty()) else {
            let detail = "`paths` must be a non-empty list of file paths.";
            return Err(Reply::error(400, "missing-paths", detail));
        };
        let (files, platform) = (self.parts.files.clone(), self.parts.platform);
        let asked = paths.clone();
        let missing = blocking(move || {
            let is_missing = |path: &String| !platform.is_absolute(path) || !files.exists(path);
            asked.into_iter().filter(is_missing).collect::<Vec<_>>()
        });
        let missing = missing.await;
        if !missing.is_empty() {
            let missing = missing.join(", ");
            let detail = format!("Every path must be absolute and exist on disk. Not found: {missing}");
            return Err(Reply::error(400, "path-not-found", &detail));
        }
        let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let dropped = page.drop_files(selector, &files, SelectorMatch::First);
        if !dropped.await? {
            return Err(no_element("Drop target selector did not match."));
        }
        Ok(Reply::ok(&json!({ "ok": true, "dropped": files.len() })))
    }

    /// `POST /wait` with `{ selector, domText, timeoutMs, intervalMs }`
    pub(super) async fn wait(&self, page: &PageDriver, body: &Value) -> Answer {
        let timeout_ms = clamp_number(body.get("timeoutMs"), 30_000.0, 60_000.0);
        let interval_ms = clamp_number(body.get("intervalMs"), 100.0, 1_000.0);
        let now = || Number::from(self.parts.clock.now_ms()).get();
        let deadline = now() + timeout_ms;
        let (selector, wanted) = (text(body, "selector"), text(body, "domText"));
        while now() < deadline {
            if selector.is_none() && wanted.is_none() {
                let detail = "Provide either `selector` or `domText`.";
                return Err(Reply::error(400, "missing-condition", detail));
            }
            let html = page.outer_html(selector.unwrap_or("body")).await?;
            if html.is_some_and(|html| wanted.is_none_or(|wanted| html.contains(wanted))) {
                return Ok(Reply::ok(&json!({ "ok": true, "matchedAt": self.now() })));
            }
            wait_ms(interval_ms).await;
        }
        let detail = format!(
            "Condition not met within {}ms.",
            in_words(Some(&json!(Number::new(timeout_ms))))
        );
        Err(Reply::error(408, "timeout", &detail))
    }
}
