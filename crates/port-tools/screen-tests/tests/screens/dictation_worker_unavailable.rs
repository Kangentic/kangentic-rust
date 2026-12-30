//! The Dictation tab when the engine for speech has crashed so often that the app gave up on it, which no other place says. The list of
//! models goes away then, because nothing would come of a download. And a download that failed with a long error.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::dictation::{emit_model_progress, wait_for_progress_listener};
use crate::expect::{expect, poll};
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "DictationTab: worker-unavailable banner > shows the crash message with the worker error in parentheses",
        with_the_error,
    ),
    (
        "DictationTab: worker-unavailable banner > shows the crash message with no parentheses when there is no worker error",
        without_an_error,
    ),
    (
        "DictationTab: model list > is shown when the worker is available and a model is picked",
        list_while_it_works,
    ),
    (
        "DictationTab: model list > is absent when the worker is unavailable, even with a model picked",
        no_list_after_the_crashes,
    ),
    (
        "DictationTab: a long download error stays behind its line's info tip > names the failure on its line, keeps the whole error on the info tip, and overflows neither the tile nor the scroller",
        long_error,
    ),
]);

const MODEL: &str = "streaming-zipformer-en";

/// The Dictation tab with dictation on, and this in what the core says of it. The part about the models is hidden while it is off.
#[track_caller]
fn open_tab(info: &Value) -> Page {
    let page = launch_page();
    let name = format!("Dictation Worker Unavailable Test {}", run_id());
    create_project(&page, &name);
    page.evaluate_with(
        "(info) => { window.__mockDictationInfoOverrides = info; }",
        info,
    );
    open_settings(&page);
    page.get_by_role(&Role::exactly("button", "Dictation"))
        .click();
    let switch = page.get_by_role(&Role::named("switch", "Voice dictation"));
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "true");
    page
}

/// What the core says when a model is chosen for the live text.
fn with_a_model() -> Value {
    json!({
        "selectedLiveModelId": MODEL,
        "liveModels": [{
            "id": MODEL,
            "displayName": "Streaming Zipformer",
            "sizeMb": 70,
            "engineKind": "online-transducer",
            "languages": ["en"],
            "accuracyRank": 1,
            "accuracyLabel": "Basic accuracy",
            "license": "Apache-2.0",
        }],
    })
}

#[track_caller]
fn expect_banner(page: &Page, words: &str) {
    let banner = page.get_by_test_id("dictation-worker-unavailable");
    expect(&banner).to_be_visible();
    expect(&banner).to_have_text(words);
}

fn with_the_error() {
    let page = open_tab(&json!({
        "workerUnavailable": true,
        "workerError": "exit code 3 (SIGSEGV)",
    }));
    expect_banner(
        &page,
        "Dictation stopped after repeated crashes (exit code 3 (SIGSEGV)). Restart Kangentic to try again.",
    );
}

fn without_an_error() {
    let page = open_tab(&json!({ "workerUnavailable": true }));
    expect_banner(
        &page,
        "Dictation stopped after repeated crashes. Restart Kangentic to try again.",
    );
}

// The next two differ only in whether the engine works, so nothing else can be why the list is there or not.

fn list_while_it_works() {
    let mut info = with_a_model();
    info["workerUnavailable"] = json!(false);
    let page = open_tab(&info);
    expect(&page.get_by_test_id("dictation-language-select")).to_be_visible();
    expect(&page.get_by_test_id("dictation-model-lines")).to_be_visible();
    expect(&page.get_by_test_id("dictation-worker-unavailable")).to_have_count(0);
}

fn no_list_after_the_crashes() {
    let mut info = with_a_model();
    info["workerUnavailable"] = json!(true);
    let page = open_tab(&info);
    // The message and the list come from the same answer. So once the message is there, the list would be too.
    expect(&page.get_by_test_id("dictation-worker-unavailable")).to_be_visible();
    expect(&page.get_by_test_id("dictation-language-select")).to_be_visible();
    expect(&page.get_by_test_id("dictation-model-lines")).to_have_count(0);
}

fn long_error() {
    let page = open_tab(&with_a_model());
    expect(&page.get_by_test_id("dictation-model-lines")).to_be_visible();
    let error = format!(
        "Download failed (404) for https://models.example.test/releases/download/asr-models/{}{MODEL}.tar.bz2",
        "segment-".repeat(40)
    );
    wait_for_progress_listener(&page);
    emit_model_progress(
        &page,
        json!({
            "modelId": MODEL,
            "status": "error",
            "downloadedBytes": 0,
            "totalBytes": 0,
            "error": error,
        }),
    );

    // The line says it in short, and its tip has the whole error.
    let line = page.get_by_test_id("dictation-live-model-line");
    expect(&page.get_by_test_id("dictation-live-model-line-value"))
        .to_have_text("Download failed, Streaming Zipformer");
    expect(&line.get_by_role(&Role::exactly("button", "About Live model")))
        .to_have_accessible_description(error);

    // How far the value sticks out of the list, and how far the settings can be scrolled sideways. The panel still slides in.
    let too_wide = || -> (f64, f64) {
        page.read(
            r#"() => {
              const byTestId = (id) => document.querySelector(`[data-testid="${id}"]`);
              const right = (id) => byTestId(id).getBoundingClientRect().right;
              const scroller = byTestId('settings-content');
              return [
                right('dictation-live-model-line-value') - right('dictation-model-lines'),
                scroller.scrollWidth - scroller.clientWidth,
              ];
            }"#,
            (),
        )
    };
    poll(too_wide).until(|(value, settings)| *value <= 2.0 && *settings <= 2.0);
}
