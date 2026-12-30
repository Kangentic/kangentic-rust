//! The chip that says what dictation does right now: that it listens, where the words will go, and how far a model is. And when the
//! app has the core load the models for speech, or let them go.
//!
//! A real press gives the words back at once, so nobody would see the chip send them. These tests put the state into the store.
use serde_json::{Value, json};

use crate::app::open_app_after;
use crate::dictation::{emit_model_progress, wait_for_progress_listener};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "LiveDictationChip: autoSubmit-driven copy > recording with a focused target: \"Listening\" + \"Release to send\" hint (autoSubmit on, the default)",
        listens_and_will_send,
    ),
    (
        "LiveDictationChip: autoSubmit-driven copy > recording with a focused target: \"Release to insert\" hint when autoSubmit is off",
        listens_and_will_insert,
    ),
    (
        "LiveDictationChip: autoSubmit-driven copy > finalizing with a focused target: \"Sending...\" label when autoSubmit is on",
        sends,
    ),
    (
        "LiveDictationChip: autoSubmit-driven copy > finalizing with a focused target: \"Inserting...\" label when autoSubmit is off",
        inserts,
    ),
    (
        "LiveDictationChip: no focused target > recording with no target: \"No terminal or input focused\" label, attention-toned dot, no hint",
        without_a_target,
    ),
    (
        "useDictation: a fresh mount > sends no prewarm(null) before config lands, then warms the saved config",
        warms_after_the_settings,
    ),
    (
        "useDictation: releasing the warm engine > a launch whose saved config has dictation off releases once config lands and never warms",
        releases_while_off,
    ),
    (
        "useDictation: releasing the warm engine > turning dictation off after it warmed releases the warm engine",
        releases_when_turned_off,
    ),
    (
        "LiveDictationChip: model progress at idle > a download in progress raises the chip, and a failed download takes it down",
        download_while_idle,
    ),
]);

/// The app without a project, which the chip does not need. While dictation is off the app sets its state back by itself, so a test
/// that writes the state has it on.
#[track_caller]
fn launch(is_enabled: bool, auto_submit: bool) -> Page {
    let config = json!({ "dictation": { "enabled": is_enabled, "autoSubmit": auto_submit } });
    let how = Open {
        size: Some((1280, 800)),
        ..Open::default()
    };
    let before = format!("window.__mockConfigOverrides = {config};");
    let page = open_app_after(&how, &[&before], &[]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

/// The app while it records for this target. The chip has to look at the kind, because a field of the app has no session.
#[track_caller]
fn recording(auto_submit: bool, target: &Value) -> (Page, Locator) {
    let page = launch(true, auto_submit);
    page.evaluate_with(
        "(target) => { window.__zustandStores.dictation.getState().beginRecording('dict-session-1', target); }",
        target,
    );
    let chip = page.get_by_test_id("dictation-live-chip");
    (page, chip)
}

/// The same with a terminal. `will_submit` is what a release will do. It can differ from the setting, because a form with several
/// fields never sends itself.
#[track_caller]
fn recording_for_a_terminal(will_submit: bool) -> (Page, Locator) {
    recording(
        will_submit,
        &json!({ "sessionId": "sess-target-1", "kind": "terminal", "willSubmit": will_submit }),
    )
}

/// The key is up, and the last words are on their way.
#[track_caller]
fn finalize(page: &Page) {
    page.evaluate("() => { window.__zustandStores.dictation.getState().setFinalizing(); }");
}

#[track_caller]
fn expect_says(chip: &Locator, words: &str) {
    expect(&chip.get_by_text_exactly(words)).to_be_visible();
}

#[track_caller]
fn expect_does_not_say(chip: &Locator, words: &str) {
    expect(&chip.get_by_text_exactly(words)).to_have_count(0);
}

/// The dot of the chip has this tone and not the other one.
#[track_caller]
fn expect_dot(chip: &Locator, tone: &str, other: &str) {
    let dot = chip.get_by_test_id("dictation-recording-dot");
    expect(&dot).to_have_attribute("data-tone", tone);
    expect(&dot).to_have_class(pattern(&format!("bg-{tone}"), ""));
    expect(&dot)
        .not()
        .to_have_class(pattern(&format!("bg-{other}"), ""));
}

fn listens_and_will_send() {
    let (_page, chip) = recording_for_a_terminal(true);
    expect(&chip).to_be_visible();
    expect_says(&chip, "Listening");
    expect_says(&chip, "Release to send");
    expect_dot(&chip, "active", "attention");
}

fn listens_and_will_insert() {
    let (_page, chip) = recording_for_a_terminal(false);
    expect_says(&chip, "Release to insert");
    expect_does_not_say(&chip, "Release to send");
}

fn sends() {
    let (page, chip) = recording_for_a_terminal(true);
    finalize(&page);
    expect_says(&chip, "Sending...");
    expect_does_not_say(&chip, "Inserting...");
}

fn inserts() {
    let (page, chip) = recording_for_a_terminal(false);
    finalize(&page);
    expect_says(&chip, "Inserting...");
    expect_does_not_say(&chip, "Sending...");
}

fn without_a_target() {
    let nothing = json!({ "sessionId": null, "kind": null, "willSubmit": false });
    let (_page, chip) = recording(true, &nothing);
    // It names inputs too, because a click into one helps as much as a click into a terminal.
    expect_says(&chip, "No terminal or input focused");
    expect_does_not_say(&chip, "Listening");
    expect_dot(&chip, "attention", "active");
    // There is nothing to release into.
    expect_does_not_say(&chip, "Release to send");
    expect_does_not_say(&chip, "Release to insert");
}

/// What the app asked of the core's models so far. `null` lets them go, and anything else has them loaded.
#[track_caller]
fn prewarm_calls(page: &Page) -> Vec<Value> {
    page.read(
        "() => window.electronAPI.dictation.__prewarmCalls.slice()",
        (),
    )
}

fn has_warmed(calls: &[Value]) -> bool {
    calls.iter().any(|call| !call.is_null())
}

/// The app waits a moment before it asks, so this comes a little after the settings.
#[track_caller]
fn expect_warmed(page: &Page) {
    poll(|| has_warmed(&prewarm_calls(page))).to_be(true);
}

fn warms_after_the_settings() {
    let page = launch(true, true);
    expect_warmed(&page);
    // Until the saved settings are there the app has the default ones, where dictation is off. To let the models go then would end
    // the ones that a page before a reload had loaded.
    let calls = prewarm_calls(&page);
    assert!(!calls.contains(&Value::Null), "{calls:?}");
}

fn releases_while_off() {
    let page = launch(false, true);
    poll(|| prewarm_calls(&page)).until(|calls| calls.contains(&Value::Null));
    // While dictation is off nothing waits to ask later, so this can look at once. A second release would be fine.
    let calls = prewarm_calls(&page);
    assert!(!has_warmed(&calls), "{calls:?}");
}

fn releases_when_turned_off() {
    let page = launch(true, true);
    expect_warmed(&page);
    let before = prewarm_calls(&page).len();
    // This is what the switch in the settings does.
    page.evaluate(
        "async () => {
          await window.__zustandStores.config.getState().updateConfig({ dictation: { enabled: false } });
        }",
    );
    poll(|| prewarm_calls(&page).split_off(before)).until(|calls| calls.contains(&Value::Null));
}

fn download_while_idle() {
    let page = launch(true, true);
    wait_for_progress_listener(&page);
    let chip = page.get_by_test_id("dictation-live-chip");
    expect(&chip).to_have_count(0);

    // This shows that the news gets to the chip. Without it the chip could be missing below because nothing arrived.
    emit_model_progress(
        &page,
        json!({
            "modelId": "streaming-zipformer-en",
            "status": "downloading",
            "downloadedBytes": 35,
            "totalBytes": 70,
        }),
    );
    expect_says(&chip, "Preparing model... 50%");

    // Nobody dictates, so the chip has nothing to say about the failure.
    emit_model_progress(
        &page,
        json!({
            "modelId": "streaming-zipformer-en",
            "status": "error",
            "downloadedBytes": 0,
            "totalBytes": 0,
            "error": "Download failed (404)",
        }),
    );
    expect(&chip).to_have_count(0);
    // The store keeps it for the settings, which show it beside the model.
    let stored = page.evaluate(
        "() => window.__zustandStores.dictation.getState().modelProgress?.status ?? null",
    );
    assert_eq!(stored, "error");
}
