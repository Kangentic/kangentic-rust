//! Several steps in one request.

use kangentic_browser_cdp::selector::SelectorMatch;
use kangentic_browser_cdp::{ClickButton, ImageFormat, ScreenshotImage, ScreenshotOptions};
use kangentic_shared_types::Number;
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use super::app::MainWindow;
use super::ask::{Answer, clamp_number, given_selector, member, string};
use super::input::{click_button, hidden_page_note, wait_ms};
use super::inspector::Inspector;
use super::page::capture_own_window;
use crate::loose::{in_words, is_truthy};
use crate::reply::{Reply, Unexpected};

/// The steps a hidden page is noted on.
const INPUT_STEPS: [&str; 4] = ["click", "type", "keypress", "drag"];

/// What a step adds to its line of the answer.
type StepOutput = Map<String, Value>;

fn failed<T>(error: impl Into<String>) -> Result<T, Unexpected> {
    Err(Unexpected(error.into()))
}

impl Inspector {
    /// `POST /script` with `{ steps, abortOnError }`. It answers with a line for each step it ran, and stops
    /// at the first that fails unless told not to.
    pub(super) async fn script(&self, window: &MainWindow, body: &Value) -> Answer {
        let Some(steps) = body.get("steps").and_then(Value::as_array) else {
            return Err(Reply::error(
                400,
                "missing-steps",
                "`steps` array is required.",
            ));
        };
        let mut trace = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            // A step of `null` fails the whole script here, as in the original.
            let kind = member(step, "type")?;
            let started_at = Instant::now();
            let mut outcome = self.run_step(window, step, kind).await;
            if let Ok(output) = &mut outcome
                && kind
                    .and_then(Value::as_str)
                    .is_some_and(|kind| INPUT_STEPS.contains(&kind))
                && let Some(note) = hidden_page_note(&window.page).await
            {
                output.insert("note".to_owned(), json!(note));
            }
            let is_ok = outcome.is_ok();
            let mut line = StepOutput::new();
            line.insert("index".to_owned(), json!(index));
            if let Some(kind) = kind {
                line.insert("type".to_owned(), kind.clone());
            }
            line.insert("ok".to_owned(), json!(is_ok));
            let duration_ms = Number::new(started_at.elapsed().as_secs_f64() * 1000.0);
            line.insert("durationMs".to_owned(), json!(duration_ms));
            match outcome {
                Ok(output) => line.extend(output),
                Err(error) => {
                    line.insert("error".to_owned(), json!(error.0));
                }
            }
            trace.push(line);
            if !is_ok && body.get("abortOnError") != Some(&Value::Bool(false)) {
                break;
            }
        }
        Ok(Reply::ok(&json!({ "trace": trace })))
    }

    /// `runScriptStep(options, window, step)`
    async fn run_step(
        &self,
        window: &MainWindow,
        step: &Value,
        kind: Option<&Value>,
    ) -> Result<StepOutput, Unexpected> {
        let page = &window.page;
        let nothing = Ok(StepOutput::new());
        let only = |name: &str, value: Value| Ok(StepOutput::from_iter([(name.to_owned(), value)]));
        match kind.and_then(Value::as_str).unwrap_or_default() {
            "click" => {
                if !is_truthy(step.get("selector")) {
                    return failed("click step requires `selector`.");
                }
                let Some(button) = click_button(step.get("button")) else {
                    return failed("click step `button` must be left, right or middle.");
                };
                let selector = given_selector(step, "selector")?.unwrap_or_default();
                let pressed_at = self.parts.clock.now_ms();
                let click = page.click(selector, SelectorMatch::First, button);
                if !click.await.map_err(Unexpected::from)? {
                    return failed(format!("No element matched {selector}."));
                }
                if button != ClickButton::Right {
                    return nothing;
                }
                let menu = self.native_menu_after(pressed_at).await;
                only("value", json!({ "nativeMenu": menu }))
            }
            "type" => {
                let Some(typed) = string(step, "text") else {
                    return failed("type step requires `text`.");
                };
                if let Some(selector) = given_selector(step, "selector")? {
                    let click = page.click(selector, SelectorMatch::First, ClickButton::Left);
                    if !click.await.map_err(Unexpected::from)? {
                        return failed(format!("No element matched {selector}."));
                    }
                }
                page.type_text(typed).await.map_err(Unexpected::from)?;
                nothing
            }
            "keypress" => {
                let keys = match step.get("keys") {
                    Some(Value::String(keys)) if !keys.is_empty() => keys,
                    keys if is_truthy(keys) => return failed("combo.split is not a function"),
                    _ => return failed("keypress step requires `keys`."),
                };
                if !page.press_chord(keys).await.map_err(Unexpected::from)? {
                    return failed(format!("Unknown key combo: {keys}."));
                }
                nothing
            }
            "drag" => {
                if !is_truthy(step.get("fromSelector")) || !is_truthy(step.get("toSelector")) {
                    return failed("drag step requires `fromSelector` + `toSelector`.");
                }
                let side = |name| given_selector(step, name).map(Option::unwrap_or_default);
                let (from, to) = (side("fromSelector")?, side("toSelector")?);
                let drag = page.drag(from, to, None, SelectorMatch::First);
                if !drag.await.map_err(Unexpected::from)? {
                    return failed("drag selectors did not match.");
                }
                nothing
            }
            "wait" => {
                wait_ms(clamp_number(step.get("ms"), 250.0, 30_000.0)).await;
                nothing
            }
            "screenshot" => {
                let options = ScreenshotOptions {
                    format: ImageFormat::Jpeg,
                    quality: Some(75),
                    // So it always goes to a file.
                    inline_ceiling: 1,
                    ..ScreenshotOptions::new(None)
                };
                let shot = capture_own_window(window, || page.screenshot(false, options)).await;
                let image = shot.map_err(Unexpected::from)?.map(|shot| shot.image);
                let Some(ScreenshotImage::File {
                    file_path,
                    file_uri,
                    ..
                }) = image
                else {
                    return nothing;
                };
                Ok(StepOutput::from_iter([
                    ("screenshotPath".to_owned(), json!(file_path)),
                    ("screenshotUri".to_owned(), json!(file_uri)),
                ]))
            }
            "eval" => {
                if !self.app.allows_unsafe_operations() {
                    return failed("eval step requires `previewEvalEnabled`.");
                }
                let Some(expression) = string(step, "expression") else {
                    return failed("eval step requires `expression`.");
                };
                let value = page.evaluate(expression, Default::default()).await;
                only("value", value.map_err(Unexpected::from)?)
            }
            _ => failed(format!("Unknown step type: {}.", in_words(kind))),
        }
    }
}
