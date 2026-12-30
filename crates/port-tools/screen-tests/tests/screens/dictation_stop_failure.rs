//! The engine for speech runs in a program of its own, which can crash while somebody speaks. The words are lost then, and the app has
//! to say so. It leaves what it had typed so far as it is.
//!
//! The browser has a made up microphone, and the test holds the real key. A state put into the store would pass by the release, which is
//! what can go wrong here.
use serde::Deserialize;
use serde_json::json;

use crate::app::{create_project, open_app_after, run_id};
use crate::dictation::with_microphone;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "useDictation: a rejected dictation.stop() surfaces an error and commits nothing > shows the failure in the live chip and leaves the pre-release preview untouched",
    shows_the_failure,
)]);

/// The words as the model for live text writes them, and as the app shows them.
const SPOKEN: &str = "FIX THE SPACING";
const SHOWN: &str = "Fix the spacing";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    status: String,
    final_text: String,
}

/// A project, dictation on Alt+Shift+Q, and an engine that fails as soon as it should give the words.
#[track_caller]
fn launch() -> Page {
    let how = with_microphone((1280, 800));
    let config = json!({
        "dictation": { "enabled": true, "autoSubmit": false, "releaseBufferMs": 0 },
        "hotkeyOverrides": { "dictation.pushToTalk": "Alt+Shift+Q" },
    });
    let before = format!(
        "window.__mockConfigOverrides = {config}; window.__mockDictationStopError = 'engine crashed';"
    );
    let page = open_app_after(&how, &[&before], &[]);
    page.wait_for_selector("text=Kangentic", 15_000);
    create_project(&page, &format!("Dictation Stop Failure Test {}", run_id()));
    page
}

#[track_caller]
fn state(page: &Page) -> State {
    page.read(
        "() => {
          const { status, finalText } = window.__zustandStores.dictation.getState();
          return { status, finalText };
        }",
        (),
    )
}

fn shows_the_failure() {
    // The start of the microphone and a new project are a lot for one case.
    set_timeout(45_000);
    let page = launch();
    let search = page.get_by_test_id("board-search");
    search.click();

    for key in ["Alt", "Shift", "Q"] {
        page.key_down(key);
    }
    poll(|| state(&page).status)
        .timeout(10_000)
        .to_be("recording");
    page.evaluate_with(
        "(words) => { window.__emitDictationPartial('mock-dictation-1', words); }",
        SPOKEN,
    );
    expect(&search).to_have_value(SHOWN);
    for key in ["Q", "Shift", "Alt"] {
        page.key_up(key);
    }

    let chip = page.get_by_test_id("dictation-live-chip");
    expect(&chip).to_be_visible();
    expect(&chip.get_by_text_exactly("Dictation failed: engine crashed")).to_be_visible();
    let State { status, final_text } = state(&page);
    assert_eq!(status, "error");
    assert_eq!(final_text, "");
    // To finish as usual, with no words, would put the field back to what it was before the press.
    expect(&search).to_have_value(SHOWN);
}
