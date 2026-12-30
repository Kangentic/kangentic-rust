//! Holding a key or a mouse button and talking, as a person does it. The browser plays a microphone, so the app really records. What it
//! would have heard comes from the test, because the stand-in for the core hears nobody.
use serde_json::{Value, json};

use crate::app::{fill, open_app_after};
use crate::dictation::with_microphone;
use crate::expect::poll;
use crate::locator::{Find, Locator};
use crate::page::Page;

/// The words of a person who still talks, as the engine sends them, and as the app types them.
pub const HEARD: &str = "FIX THE SPACING";
pub const SHOWN: &str = "Fix the spacing";
/// What the stand-in makes of all that was said.
pub const FINAL: &str = "This is a test of dictation.";
pub const NOTHING: [&str; 0] = [];

pub const CODE_REVIEW: &str = r#"[data-swimlane-name="Code Review"]"#;

/// What a mouse says is down.
pub const LEFT: u32 = 1;
pub const MIDDLE: u32 = 4;
pub const BACK: u32 = 8;
pub const FORWARD: u32 = 16;

/// An event of a mouse button on the page: its kind, the number of the button, and what is down after it.
pub type Pointer = (&'static str, u32, u32);
pub const BACK_DOWN: Pointer = ("pointerdown", 3, BACK);
pub const BACK_UP: Pointer = ("pointerup", 3, 0);
pub const FORWARD_DOWN: Pointer = ("pointerdown", 4, FORWARD);

/// How the user has set dictation up.
#[derive(Clone, Copy)]
pub struct Talk {
    /// The key or the mouse button to hold.
    pub key: &'static str,
    /// To let go also sends what was said.
    pub sends: bool,
    pub mode: Option<&'static str>,
    pub is_off: bool,
    /// The task is part of a workflow that runs.
    pub in_workflow: bool,
}

/// Keys that nothing else in the app has.
pub const BY_KEY: Talk = Talk {
    key: "Alt+Shift+Q",
    sends: false,
    mode: None,
    is_off: false,
    in_workflow: false,
};
pub const BY_BACK: Talk = Talk {
    key: "Mouse:Back",
    ..BY_KEY
};

impl Talk {
    fn settings(&self, other_keys: &[(&str, &str)]) -> String {
        // The app records a moment longer than the key is held. Nobody talks here, so that would only take time.
        let mut dictation =
            json!({ "enabled": !self.is_off, "autoSubmit": self.sends, "releaseBufferMs": 0 });
        if let Some(mode) = self.mode {
            dictation["mode"] = json!(mode);
        }
        let mut keys = json!({ "dictation.pushToTalk": self.key });
        for (action, key) in other_keys {
            keys[*action] = json!(key);
        }
        let settings = json!({ "dictation": dictation, "hotkeyOverrides": keys });
        format!("window.__mockConfigOverrides = {settings};")
    }

    /// Opens the app with a microphone that it may use.
    #[track_caller]
    pub fn open_with(&self, size: (u32, u32), other_keys: &[(&str, &str)], seeds: &[&str]) -> Page {
        let how = with_microphone(size);
        let page = open_app_after(&how, &[&self.settings(other_keys)], seeds);
        page.wait_for_selector("text=Kangentic", 15_000);
        page
    }

    /// Opens a board with one task in Code Review whose agent runs.
    #[track_caller]
    pub fn open(&self) -> Page {
        let seed = fill(
            include_str!("../seeds/dictation_note_input.js"),
            &[("IN_WORKFLOW", &self.in_workflow.to_string())],
        );
        let page = self.open_with((1600, 1000), &[], &[&seed]);
        page.locator(CODE_REVIEW).wait_visible(10_000);
        page
    }
}

/// The small mark on the screen that says that the app listens.
pub fn chip(page: &Page) -> Locator {
    page.get_by_test_id("dictation-live-chip")
}

pub fn board_search(page: &Page) -> Locator {
    page.locator(r#"input[placeholder="Search board..."]"#)
}

/// One field of what the app knows about the dictation, such as `targetKind`.
#[track_caller]
pub fn known(page: &Page, field: &str) -> Value {
    page.evaluate_with(
        "(field) => window.__zustandStores.dictation.getState()[field] ?? null",
        field,
    )
}

#[track_caller]
pub fn status(page: &Page) -> Value {
    known(page, "status")
}

#[track_caller]
pub fn expect_status(page: &Page, wanted: &str) {
    poll(|| status(page)).timeout(10_000).to_be(wanted);
}

/// All that the app has asked the core for, by the list of the stand-in, such as `__startCalls`.
#[track_caller]
pub fn asked(page: &Page, list: &str) -> Vec<Value> {
    page.read("(list) => window.electronAPI.dictation[list]", list)
}

/// Why each hold ended, in their order.
#[track_caller]
pub fn ends(page: &Page) -> Vec<Value> {
    let traces = asked(page, "__holdTraces").into_iter();
    traces
        .filter(|trace| trace["phase"] == "end")
        .map(|trace| trace["reason"].clone())
        .collect()
}

/// Has the stand-in do something, such as `__holdStarts`.
#[track_caller]
pub fn steer(page: &Page, what: &str, values: &Value) {
    page.evaluate_with(
        "([what, values]) => { window.electronAPI.dictation[what](...values); }",
        json!([what, values]),
    );
}

/// The engine understood this much so far.
#[track_caller]
pub fn hear(page: &Page, words: &str) {
    page.evaluate_with(
        "(words) => { window.__emitDictationPartial('mock-dictation-1', words); }",
        words,
    );
}

/// Presses and lifts mouse buttons on the page, all in one turn of it.
#[track_caller]
pub fn point(page: &Page, events: &[Pointer]) {
    page.evaluate_with(
        "(events) => {
          for (const [kind, button, buttons] of events) {
            document.body.dispatchEvent(new PointerEvent(kind, {
              button, buttons, pointerType: 'mouse', bubbles: true, cancelable: true,
            }));
          }
        }",
        events,
    );
}

/// Says what the core does when a mouse button moves in the page of a Browser pane, all in one turn: the button, `down` or `up`, and when.
/// Such a page keeps the mouse to itself, so the window hears of the button in no other way.
#[track_caller]
pub fn point_in_guest(page: &Page, guest: u32, events: &[(&str, &str, i64)]) {
    page.evaluate_with(
        "([guest, events]) => {
          for (const [button, phase, at] of events) {
            window.__mockBrowser.emitGuestMouseButton(guest, button, phase, at);
          }
        }",
        json!([guest, events]),
    );
}

/// A real event of the mouse, for `mouse`. `held` is all that is down after it.
fn mouse_event(kind: &str, (x, y): (f64, f64), button: &str, held: u32) -> Value {
    let clicks = u32::from(kind != "mouseMoved");
    json!({ "type": kind, "button": button, "buttons": held, "x": x, "y": y, "clickCount": clicks })
}

pub fn pressed(at: (f64, f64), button: &str, held: u32) -> Value {
    mouse_event("mousePressed", at, button, held)
}

pub fn lifted(at: (f64, f64), button: &str, held: u32) -> Value {
    mouse_event("mouseReleased", at, button, held)
}

pub fn moved(at: (f64, f64), held: u32) -> Value {
    mouse_event("mouseMoved", at, "none", held)
}

/// Does this with the mouse. It goes the way of a real one, so the browser decides which events the page gets: a second button that
/// changes while one is down comes as a move, and only the last one that lifts is a `pointerup`.
#[track_caller]
pub fn mouse(page: &Page, event: Value) {
    page.send("Input.dispatchMouseEvent", event);
}

/// Opens the workflow of the task from the menu of its card, so that the board is where the user came from.
#[track_caller]
pub fn open_workflow_from_card(page: &Page) {
    page.locator(r#"[data-board-lanes] [data-task-id="task-one"]"#)
        .right_click();
    page.get_by_test_id("context-open-workflow").click();
    page.get_by_test_id("workflows-view").wait_visible(15_000);
}

#[track_caller]
pub fn is_workflow_open(page: &Page) -> Value {
    page.evaluate("() => window.__zustandStores.workflowsPage.getState().pageOpen === true")
}

/// Remembers from now on whether the chip was ever there.
#[track_caller]
pub fn watch_for_chip(page: &Page) {
    page.evaluate(
        r#"() => {
          window.__chipSeen = false;
          new MutationObserver(() => {
            if (document.querySelector('[data-testid="dictation-live-chip"]')) window.__chipSeen = true;
          }).observe(document.body, { childList: true, subtree: true });
        }"#,
    );
}

#[track_caller]
pub fn was_chip_seen(page: &Page) -> Value {
    page.evaluate("() => window.__chipSeen")
}
