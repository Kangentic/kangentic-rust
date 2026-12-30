//! Talking to the app, with the stand-in for the core that hears nobody.
use serde::Serialize;
use serde_json::Value;

use crate::page::{Open, Page};

/// A window of this size, in a browser that plays a microphone which the app may use.
pub fn with_microphone(size: (u32, u32)) -> Open {
    Open {
        size: Some(size),
        switches: &[
            "--use-fake-device-for-media-stream",
            "--use-fake-ui-for-media-stream",
            "--autoplay-policy=no-user-gesture-required",
        ],
        permissions: &["microphone"],
        ..Open::default()
    }
}

/// Waits until the app listens to how the download of a model goes, which it does as soon as dictation is on. The stand-in drops what it
/// says before that.
#[track_caller]
pub fn wait_for_progress_listener(page: &Page) {
    page.wait_for_function(
        "() => (window.__mockDictationModelProgressListeners?.length ?? 0) > 0",
        Value::Null,
        5_000,
    );
}

/// Tells the app how the download goes, as the core does. Before it comes `wait_for_progress_listener`.
#[track_caller]
pub fn emit_model_progress(page: &Page, progress: impl Serialize) {
    page.evaluate_with(
        "(progress) => { window.__emitDictationModelProgress(progress); }",
        progress,
    );
}
