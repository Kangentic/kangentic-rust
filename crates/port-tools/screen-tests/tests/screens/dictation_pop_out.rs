//! Push to talk in a window of its own, such as a Browser pane or the Command Terminal that was moved out of the main window. Each
//! such window is a page of its own, so it has to hear the key, find its target and draw the chip by itself.
//!
//! The browser has a made up microphone, so a press records for real. The key is Alt+Shift+Q, because no test can press the usual one,
//! which is the Back button of the mouse. That one also goes back in a Browser pane: a short press goes back, a long one dictates.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{open_app_after, page_now, settle_frames};
use crate::dictation::with_microphone;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Dictation in a pop-out window > with push-to-talk on Mouse:Back, a guest HOLD in a popped-out pane dictates and does not navigate",
        long_press_of_back,
    ),
    (
        "Dictation in a pop-out window > with push-to-talk on Mouse:Back, a guest TAP in a popped-out pane navigates once and leaves nothing recording",
        short_press_of_back,
    ),
    (
        "Dictation in a pop-out window > a hold in a popped-out Browser pane types into its note input and shows the chip there",
        into_the_note,
    ),
    (
        "Dictation in a pop-out window > with nothing focused, a hold in a Browser pop-out types into no terminal",
        without_a_focus,
    ),
    (
        "Dictation in a pop-out window > a hold in the Command Terminal pop-out types into its focused terminal",
        into_the_command_terminal,
    ),
    (
        "Dictation in a pop-out window > a press while another window is still dictating says so and records nothing",
        while_another_window_dictates,
    ),
    (
        "Dictation in a pop-out window > with dictation off, a mouse Back release in the guest navigates the popped-out pane",
        back_while_off,
    ),
    (
        "Dictation in a pop-out window > a partial and a final for another dictation session leave the target and store untouched",
        words_of_another_dictation,
    ),
    (
        "Dictation in a pop-out window > a refused press can be followed by another press that records",
        again_after_a_refusal,
    ),
    (
        "Dictation in a pop-out window > with dictation off, a window mouse Forward press and a guest Forward release both navigate forward",
        forward_while_off,
    ),
    (
        "Dictation in a pop-out window > a mouse Back press does not navigate while a hotkey rebind capture is open",
        while_a_shortcut_is_chosen,
    ),
    (
        "Dictation in a pop-out window > only the main window prewarms the dictation engine",
        only_the_main_window_warms,
    ),
]);

const PROJECT: &str = "proj-popout-dictation";
/// The start of the microphone can take its time.
const WAIT: u64 = 10_000;
/// The dictation that the mock starts.
const DICTATION: &str = "mock-dictation-1";
/// The words as the model for live text writes them, and as the app shows them.
const SPOKEN: &str = "FIX THE SPACING";
const SHOWN: &str = "Fix the spacing";
/// The buttons of a mouse, as an event of the page counts them.
const BACK: u8 = 3;
const FORWARD: u8 = 4;

/// How a window starts.
struct Start {
    /// What the core says this window is for. `None` is the main window.
    pop_out: Option<Value>,
    is_enabled: bool,
    hotkey: &'static str,
    /// The core refuses each press, as it does while another window dictates.
    is_refused: bool,
}

impl Default for Start {
    /// The Browser pane of the task in a window of its own, with dictation on.
    fn default() -> Self {
        let params = json!({ "taskId": "task-popout-dictation", "projectId": PROJECT });
        Self {
            pop_out: Some(json!({ "kind": "browser", "params": params })),
            is_enabled: true,
            hotkey: "Alt+Shift+Q",
            is_refused: false,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    status: String,
    target_kind: Option<String>,
    busy_reason: Option<String>,
}

struct Window {
    page: Page,
}

impl Start {
    #[track_caller]
    fn open(self) -> Window {
        let how = with_microphone((1280, 800));
        let config = json!({
            "dictation": { "enabled": self.is_enabled, "autoSubmit": false, "releaseBufferMs": 0 },
            "hotkeyOverrides": { "dictation.pushToTalk": self.hotkey },
        });
        let before = format!(
            "window.__mockConfigOverrides = {config}; window.__mockDictationStartRefused = {};",
            self.is_refused
        );
        let kind = self.pop_out.map_or_else(String::new, |pop_out| {
            format!("window.electronAPI.popOut.descriptor = {pop_out};")
        });
        let seed = include_str!("seeds/dictation_pop_out.js");
        let page = open_app_after(&how, &[&before], &[seed, &kind]);
        Window { page }
    }

    /// Opens it, and waits until its Browser pane is ready.
    #[track_caller]
    fn open_pane(self) -> Window {
        let window = self.open();
        window.wait_for_pane();
        window
    }
}

impl Window {
    /// The element that shows a page is only a stand-in here. It gets what dictation and the Back button ask of the real one.
    #[track_caller]
    fn wait_for_pane(&self) {
        self.page
            .get_by_test_id("browser-pane")
            .wait_visible(15_000);
        self.webview().evaluate(
            "(webview) => {
              webview.__navigationCalls = [];
              Object.assign(webview, {
                executeJavaScript: async () => '',
                getURL: () => 'http://localhost:5173/',
                canGoBack: () => true,
                canGoForward: () => false,
                goBack: () => { webview.__navigationCalls.push('goBack'); },
                goForward: () => { webview.__navigationCalls.push('goForward'); },
              });
              webview.tabIndex = -1;
            }",
        );
    }

    fn webview(&self) -> Locator {
        self.page.get_by_test_id("browser-webview")
    }

    /// The pane with the focus is the one that goes back.
    #[track_caller]
    fn focus_webview(&self) {
        self.webview().evaluate("(webview) => { webview.focus(); }");
    }

    fn note(&self) -> Locator {
        self.page.get_by_test_id("browser-note-input")
    }

    fn chip(&self) -> Locator {
        self.page.get_by_test_id("dictation-live-chip")
    }

    #[track_caller]
    fn hold(&self) {
        for key in ["Alt", "Shift", "Q"] {
            self.page.key_down(key);
        }
    }

    #[track_caller]
    fn release(&self) {
        for key in ["Q", "Shift", "Alt"] {
            self.page.key_up(key);
        }
    }

    /// The core says that a button of the mouse went `down` or `up` over the page in the pane. How long it was down is told by the
    /// times of the two.
    #[track_caller]
    fn press_over_the_page(&self, button: &str, phase: &str, at: i64) {
        self.page.evaluate_with(
            "([button, phase, at]) => { window.__mockBrowser.emitGuestMouseButton(4242, button, phase, at); }",
            json!([button, phase, at]),
        );
    }

    /// A press of `BACK` or `FORWARD` over the app itself. It has been dealt with when this comes back.
    #[track_caller]
    fn press_over_the_app(&self, button: u8) {
        self.page.evaluate_with(
            "(button) => {
              document.body.dispatchEvent(new PointerEvent('pointerdown', {
                button, buttons: button === 3 ? 8 : 16, pointerType: 'mouse', bubbles: true, cancelable: true,
              }));
            }",
            button,
        );
    }

    #[track_caller]
    fn state(&self) -> State {
        self.page.read(
            "() => {
              const { status, targetKind, busyReason } = window.__zustandStores.dictation.getState();
              return { status, targetKind, busyReason };
            }",
            (),
        )
    }

    #[track_caller]
    fn expect_status(&self, status: &str) {
        poll(|| self.state().status).timeout(WAIT).to_be(status);
    }

    #[track_caller]
    fn expect_refused(&self) {
        poll(|| self.state().busy_reason)
            .timeout(WAIT)
            .until(|reason| reason.as_deref() == Some("other-window"));
    }

    /// The core has heard so much of this dictation, and goes on listening.
    #[track_caller]
    fn hear(&self, dictation: &str, words: &str) {
        self.page.evaluate_with(
            "([id, words]) => { window.__emitDictationPartial(id, words); }",
            [dictation, words],
        );
    }

    /// The last words of a dictation.
    #[track_caller]
    fn hear_the_end(&self, dictation: &str, words: &str) {
        self.page.evaluate_with(
            "([id, words]) => { window.__emitDictationFinal(id, words); }",
            [dictation, words],
        );
    }

    /// The words that the store has.
    #[track_caller]
    fn words(&self) -> Value {
        self.page.evaluate(
            "() => {
              const { partialText, finalText } = window.__zustandStores.dictation.getState();
              return [partialText, finalText];
            }",
        )
    }

    /// Where the pane went, such as `goBack`.
    #[track_caller]
    fn navigated(&self) -> Value {
        self.webview()
            .evaluate("(webview) => webview.__navigationCalls")
    }

    #[track_caller]
    fn expect_navigated(&self, wanted: &[&str]) {
        poll(|| self.navigated()).to_be(json!(wanted));
    }

    /// What was typed into terminals while somebody spoke.
    #[track_caller]
    fn written(&self) -> Value {
        self.page
            .evaluate("() => window.electronAPI.dictation.__liveWriteCalls")
    }

    #[track_caller]
    fn prewarm_calls(&self) -> Value {
        self.page
            .evaluate("() => window.electronAPI.dictation.__prewarmCalls")
    }
}

fn long_press_of_back() {
    let window = Start {
        hotkey: "Mouse:Back",
        ..Start::default()
    }
    .open_pane();
    window.note().click();

    let pressed = page_now();
    window.press_over_the_page("back", "down", pressed);
    window.expect_status("recording");
    window.press_over_the_page("back", "up", pressed + 1_500);
    window.expect_status("idle");
    assert_eq!(window.navigated(), json!([]));
}

fn short_press_of_back() {
    let window = Start {
        hotkey: "Mouse:Back",
        ..Start::default()
    }
    .open_pane();
    window.note().click();

    let pressed = page_now();
    window.press_over_the_page("back", "down", pressed);
    window.expect_status("recording");
    window.press_over_the_page("back", "up", pressed + 40);
    window.expect_status("idle");
    assert_eq!(window.navigated(), json!(["goBack"]));
}

fn into_the_note() {
    let window = Start::default().open_pane();
    window.note().click();

    window.hold();
    window.expect_status("recording");
    assert_eq!(window.state().target_kind.as_deref(), Some("input"));
    expect(&window.chip()).to_be_visible();

    window.hear(DICTATION, SPOKEN);
    expect(&window.note()).to_have_value(SHOWN);
    assert_eq!(window.written(), json!([]));

    window.release();
    window.expect_status("idle");
}

fn without_a_focus() {
    let window = Start::default().open_pane();
    // The main window would take the terminal of its panel. This window knows the project and its agent as well, and has no panel, so
    // the words would go into a terminal that nobody sees here.
    poll(|| {
        window
            .page
            .evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null")
    })
    .timeout(WAIT)
    .to_be(PROJECT);
    window
        .page
        .evaluate("() => { document.activeElement?.blur(); }");

    window.hold();
    window.expect_status("recording");
    assert_eq!(window.state().target_kind, None);
    expect(&window.chip().get_by_text("No terminal or input focused")).to_be_visible();

    window.hear(DICTATION, SPOKEN);
    window.release();
    window.expect_status("idle");
    assert_eq!(window.written(), json!([]));
}

fn into_the_command_terminal() {
    // It waits for a terminal before the press.
    set_timeout(45_000);
    let params = json!({ "projectId": PROJECT, "projectName": "Pop-out Dictation Test" });
    let window = Start {
        pop_out: Some(json!({ "kind": "command-terminal", "params": params })),
        ..Start::default()
    }
    .open();
    let terminal = window.page.get_by_test_id("command-terminal-window");
    expect(&terminal).timeout(15_000).to_have_count(1);
    let input = terminal.locator(".xterm-helper-textarea").first();
    input.wait_attached(15_000);
    input.focus();

    window.hold();
    window.expect_status("recording");
    assert_eq!(window.state().target_kind.as_deref(), Some("terminal"));

    window.hear(DICTATION, SPOKEN);
    poll(|| window.written()).to_be(json!([
        { "sessionId": "sess-popout-dictation-terminal", "payload": SHOWN },
    ]));

    window.release();
    window.expect_status("idle");
}

fn while_another_window_dictates() {
    let window = Start {
        is_refused: true,
        ..Start::default()
    }
    .open_pane();
    window.note().click();

    window.hold();
    window.expect_refused();
    expect(&window.chip().get_by_text("Finishing in another window")).to_be_visible();
    window.release();
    // It goes away by itself.
    window.expect_status("idle");
    expect(&window.note()).to_have_value("");
}

fn back_while_off() {
    let window = Start {
        is_enabled: false,
        ..Start::default()
    }
    .open_pane();
    window.focus_webview();

    let pressed = page_now();
    window.press_over_the_page("back", "down", pressed);
    window.press_over_the_page("back", "up", pressed + 40);
    window.expect_navigated(&["goBack"]);
    assert_eq!(window.state().status, "idle");
}

fn words_of_another_dictation() {
    let window = Start::default().open_pane();
    window.note().click();
    window.hold();
    window.expect_status("recording");

    // The core sends words only to the window they belong to. The window looks at whose they are all the same.
    window.hear("mock-dictation-other", "SOMEONE ELSES WORDS");
    window.hear_the_end("mock-dictation-other", "Someone else final");
    expect(&window.note()).to_have_value("");
    assert_eq!(window.words(), json!(["", ""]));

    window.hear(DICTATION, SPOKEN);
    window.hear_the_end(DICTATION, "Fix the spacing now");
    expect(&window.note()).to_have_value(SHOWN);
    assert_eq!(window.words(), json!([SHOWN, "Fix the spacing now"]));

    window.release();
    window.expect_status("idle");
}

fn again_after_a_refusal() {
    // The notice of the first press stays for more than a second.
    set_timeout(45_000);
    let window = Start {
        is_refused: true,
        ..Start::default()
    }
    .open_pane();
    window.note().click();

    window.hold();
    window.expect_refused();
    window.release();
    // The press ended with the refusal, so there is nothing to finish now. That would take away the notice, which is still being read.
    let reason = window.state().busy_reason;
    assert_eq!(reason.as_deref(), Some("other-window"));
    window.expect_status("idle");

    // The other window is done. If the first press still counted as held, this one would be its second and do nothing.
    window
        .page
        .evaluate("() => { window.__mockDictationStartRefused = false; }");
    window.note().click();
    window.hold();
    poll(|| window.state().status)
        .timeout(6_000)
        .to_be("recording");
    assert_eq!(window.state().busy_reason, None);

    window.release();
    window.expect_status("idle");
}

fn forward_while_off() {
    let window = Start {
        is_enabled: false,
        ..Start::default()
    }
    .open_pane();
    window
        .webview()
        .evaluate("(webview) => { webview.canGoForward = () => true; }");
    window.focus_webview();

    window.press_over_the_app(FORWARD);
    window.expect_navigated(&["goForward"]);

    let pressed = page_now();
    window.press_over_the_page("forward", "down", pressed);
    window.press_over_the_page("forward", "up", pressed + 40);
    window.expect_navigated(&["goForward", "goForward"]);
    assert_eq!(window.state().status, "idle");
}

fn while_a_shortcut_is_chosen() {
    // Shortcuts are chosen in the settings, which only the main window has. They lie over the pane, and the pane stays.
    let window = Start {
        pop_out: None,
        is_enabled: false,
        ..Start::default()
    }
    .open();
    let page = &window.page;
    page.get_by_text("Pop-out Dictation Task").first().click();
    page.get_by_test_id("task-detail-dialog").wait_visible(WAIT);
    let pane = page.get_by_test_id("browser-pane");
    if !pane.is_visible() {
        // The button for it can be in a menu, so this takes the shortcut. The mock says that the computer has Windows.
        page.press("Control+Shift+B");
    }
    window.wait_for_pane();

    page.get_by_test_id("settings-button").click();
    page.get_by_role(&Role::exactly("button", "Hotkeys"))
        .click();
    page.get_by_test_id("hotkey-row-view.toggleSidebar")
        .get_by_test_id("key-capture-input")
        .click();
    let capture = page.get_by_test_id("key-capture-box");
    capture.wait_visible(5_000);
    expect(&pane).to_have_count(1);

    // The press could be the new shortcut, so the pane does not get it.
    window.focus_webview();
    window.press_over_the_app(BACK);
    assert_eq!(window.navigated(), json!([]));
    expect(&capture).to_be_visible();

    // After that the same press goes back. So the pane could do it, and stayed only because of the shortcut.
    capture.focus();
    page.press("Escape");
    expect(&capture).to_have_count(0);
    window.focus_webview();
    window.press_over_the_app(BACK);
    window.expect_navigated(&["goBack"]);
}

fn only_the_main_window_warms() {
    // While dictation is off, the main window has the core let the models go as soon as the settings are there. So it shows at once
    // whether a window asks.
    let main = Start {
        pop_out: None,
        is_enabled: false,
        ..Start::default()
    }
    .open();
    poll(|| main.prewarm_calls())
        .timeout(WAIT)
        .to_be(json!([null]));
    drop(main);

    let pop_out = Start {
        is_enabled: false,
        ..Start::default()
    }
    .open_pane();
    poll(|| {
        pop_out
            .page
            .evaluate("() => window.__zustandStores.config.getState().configLoaded")
    })
    .timeout(WAIT)
    .to_be(true);
    // By then it has done all that follows from the settings.
    settle_frames(&pop_out.page, 1);
    assert_eq!(pop_out.prewarm_calls(), json!([]));
}
