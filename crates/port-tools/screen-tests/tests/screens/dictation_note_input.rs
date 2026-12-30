//! What a person says lands where they would type: in the note of the Browser pane, in any other field, in a page of the pane, or in the
//! terminal. The mouse button that starts it also goes a page back, so a short press must do the one and a long press the other.
//!
//! These hold the real key or button and let the app record a played microphone. The place is chosen as the press comes, from what has
//! the keyboard, and the text goes in as typed text does. A test that writes to a store sees neither.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::expect::poll;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

mod buttons;
mod fields;
mod guest_fields;
mod marks;
pub mod talk;
mod workflow;

use talk::{BY_KEY, CODE_REVIEW, Talk, asked, expect_status, hear, known, status};

pub const FILE: File = File::free(&[
    (
        "dictation into the Browser pane note input > successive partials REPLACE rather than append, and keep surrounding text",
        fields::partials_replace,
    ),
    (
        "dictation into the Browser pane note input > release with auto-submit OFF inserts the final transcript and does not send",
        fields::inserts_and_does_not_send,
    ),
    (
        "dictation into the Browser pane note input > release with auto-submit ON sends the transcript to the agent",
        fields::sends,
    ),
    (
        "dictation into the Browser pane note input > with focus in a TERMINAL the transcript still goes to the PTY, untouched",
        fields::goes_to_the_terminal,
    ),
    (
        "dictation into the Browser pane note input > the chip sits inside the TERMINAL pane, never crossing into the Browser pane",
        fields::chip_in_the_terminal,
    ),
    (
        "dictation into the Browser pane note input > the terminal chip does NOT move when the xterm caret does",
        fields::chip_stays,
    ),
    (
        "dictation into the Browser pane note input > a terminal paste still landing does not block dictation ELSEWHERE",
        fields::paste_blocks_nothing_else,
    ),
    (
        "dictation into the Browser pane note input > a press into the SAME terminal is refused in WORDS, not silently",
        fields::refused_in_words,
    ),
    (
        "dictation into the Browser pane note input > works in an ORDINARY app field that nothing opted in - the board search box",
        fields::board_search_field,
    ),
    (
        "dictation into the Browser pane note input > a final from an all-caps live model is sentence-cased when main asks for it",
        fields::final_in_capitals,
    ),
    (
        "dictation into the Browser pane note input > a final another model cased itself is typed as written, so an acronym stays one",
        fields::final_acronym,
    ),
    (
        "dictation into the Browser pane note input > a pushed final is recased only when main asks for it",
        fields::pushed_in_capitals,
    ),
    (
        "dictation into the Browser pane note input > a pushed final another model cased itself is stored as written",
        fields::pushed_acronym,
    ),
    (
        "dictation into the Browser pane note input > the saved Mode rides dictation.start with the press",
        fields::saved_mode,
    ),
    (
        "dictation into the Browser pane note input > a MULTI-FIELD form never auto-submits, even with the setting on",
        fields::form_with_more_fields,
    ),
    (
        "dictation into the Browser pane note input > a guest HOLD on the back button starts dictation and does not navigate",
        buttons::guest_hold,
    ),
    (
        "dictation into the Browser pane note input > a guest TAP on the back button never leaves dictation recording",
        buttons::guest_tap,
    ),
    (
        "dictation into the Browser pane note input > a guest release with no matching press cannot strand the microphone",
        buttons::release_without_press,
    ),
    (
        "dictation into the Browser pane note input > a guest press while recording finishes the hold, and its tap does not navigate",
        buttons::second_press_in_guest,
    ),
    (
        "dictation into the Browser pane note input > a window press while recording finishes the hold, and its tap does not navigate",
        buttons::second_press_in_window,
    ),
    (
        "dictation into the Browser pane note input > a release during the guest probe cancels the session it started",
        buttons::release_during_probe,
    ),
    (
        "dictation into the Browser pane note input > a hold whose release was missed recovers on a move, and does not navigate",
        buttons::missed_release,
    ),
    (
        "dictation into the Browser pane note input > a quick Back tap with Left held, Back lifted first, navigates the pane",
        buttons::tap_with_left_held,
    ),
    (
        "dictation into the Browser pane note input > a stroke drawn during a Back hold becomes an annotation, and Back alone draws nothing",
        marks::stroke_during_a_hold,
    ),
    (
        "dictation into the Browser pane note input > a stroke puts focus on the note, and a hold then dictates into it",
        marks::stroke_focuses_the_note,
    ),
    (
        "dictation into the Browser pane note input > the floating bar keeps focus on the note while Mark is on, and its clicks still land",
        marks::undo_keeps_focus,
    ),
    (
        "dictation into the Browser pane note input > a click into the terminal still wins over Mark, so a hold goes there",
        marks::terminal_wins,
    ),
    (
        "dictation into the Browser pane note input > a hold that started in the terminal moves to the note when the drawing starts",
        marks::hold_moves_with_mark,
    ),
    (
        "dictation into the Browser pane note input > a stroke during a hold moves it from the terminal to the note",
        marks::hold_moves_with_a_stroke,
    ),
    (
        "dictation into the Browser pane note input > the Mark shortcut turns Mark off from the note it put focus on",
        marks::shortcut_turns_mark_off,
    ),
    (
        "dictation into the Browser pane note input > a start overtaken by a second press cancels its own engine session and starts no capture",
        fields::overtaken_start,
    ),
    (
        "dictation into the Browser pane note input > a refused hold does not move to the note when Mark starts a stroke",
        marks::refused_hold_stays,
    ),
    (
        "dictation into the Browser pane note input > clicking into the note while Mark is on still places the caret there",
        marks::click_places_the_caret,
    ),
    (
        "dictation into the Browser pane note input > a guest back press is IGNORED when push-to-talk is bound to a key",
        buttons::ignored_when_bound_to_a_key,
    ),
    (
        "dictation into the Browser pane note input > rebinding push-to-talk to Mouse:Forward starts dictation without also navigating",
        buttons::bound_to_forward,
    ),
    (
        "dictation into the Browser pane note input > with dictation off, mouse back and forward still navigate the pane",
        buttons::navigates_without_dictation,
    ),
    (
        "dictation into the Browser pane note input > with dictation on and push-to-talk on Mouse:Back, forward navigates and a back tap navigates by guest id",
        buttons::navigates_with_dictation,
    ),
    (
        "dictation into the Browser pane note input > while a hotkey rebind capture is open, a back or forward press does not navigate the active pane",
        buttons::nothing_while_a_key_is_chosen,
    ),
    (
        "dictation into the Browser pane note input > dictates into a CONTENTEDITABLE, replacing revisions in place",
        fields::rich_text,
    ),
    (
        "dictation into the Browser pane note input > a guest field WRITES the transcript via executeJavaScript, and nothing reaches a PTY",
        guest_fields::writes_the_words,
    ),
    (
        "dictation into the Browser pane note input > a guest PASSWORD field refuses in words, and nothing is written or sent to a PTY",
        guest_fields::password,
    ),
    (
        "dictation into the Browser pane note input > release with auto-submit ON only FILLS a guest field - it never submits",
        guest_fields::never_submits,
    ),
    (
        "mouse back tap on the Workflows page > a tap with no pane cancels with no chip, and goes back to the board the workflow came from",
        workflow::tap_goes_back,
    ),
    (
        "mouse back tap on the Workflows page > a tap with the Delete confirm open over the workflow cancels and leaves the page where it is",
        workflow::tap_under_a_question,
    ),
    (
        "mouse back tap on the Workflows page > a hold shows the chip, and a start that lands after the tap window shows it at once",
        workflow::hold_shows_the_chip,
    ),
    (
        "mouse back tap on the Workflows page > push-to-talk on Mouse:Middle: a short middle press cancels and leaves the workflow open",
        workflow::middle_button,
    ),
    (
        "mouse back tap on the Workflows page > with dictation off, a back press on an open workflow goes back to its board",
        workflow::without_dictation,
    ),
]);

const WAIT: u64 = 10_000;
/// For the two cases that look at everything between the press and the message to the agent, in milliseconds.
const LONG_CASE: u64 = 45_000;
/// By the keys, and to let go also sends.
const SENDING: Talk = Talk {
    sends: true,
    ..BY_KEY
};
/// One transparent pixel, because Send looks at the picture of the page.
const PICTURE: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

/// The board with one task that has an agent and a Browser pane.
struct App {
    page: Page,
}

/// Where the sides of an element are.
#[derive(Debug, Deserialize)]
struct Edges {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

impl App {
    #[track_caller]
    fn open(talk: Talk) -> Self {
        let page = talk.open();
        page.evaluate(
            "() => {
              window.__mockBrowser.reset();
              window.__mockBrowser.seedTaskUrl('task-one', 'http://localhost:5173/');
            }",
        );
        Self { page }
    }

    /// Opens the task too, with its Browser pane beside the terminal. The page in the pane is a stand-in: it can be sent to the agent, says
    /// what a test wants of its focused field, and keeps every script that ran in it.
    #[track_caller]
    fn with_pane(talk: Talk) -> Self {
        let app = Self::open(talk);
        app.page
            .locator(CODE_REVIEW)
            .locator("text=Dictation task")
            .first()
            .click();
        app.page
            .get_by_test_id("task-detail-dialog")
            .wait_visible(WAIT);
        let pane = app.pane();
        if !pane.is_visible() {
            app.page.get_by_test_id("browser-toggle").click();
        }
        pane.wait_visible(WAIT);
        let stand_in = include_str!("seeds/dictation_note_input_webview.js").trim_end();
        app.guest().evaluate_with(stand_in, PICTURE);
        app
    }

    fn pane(&self) -> Locator {
        self.page.get_by_test_id("browser-pane")
    }

    /// The element that holds the page of the pane.
    fn guest(&self) -> Locator {
        self.page.get_by_test_id("browser-webview")
    }

    fn note(&self) -> Locator {
        self.page.get_by_test_id("browser-note-input")
    }

    fn chip(&self) -> Locator {
        talk::chip(&self.page)
    }

    /// Puts the keyboard into the terminal of the task, without a click.
    #[track_caller]
    fn focus_terminal(&self) {
        let terminal = self
            .page
            .locator(r#"[data-testid="task-detail-dialog"] .xterm-helper-textarea"#)
            .first();
        terminal.wait_attached(WAIT);
        terminal.focus();
    }

    /// Presses the keys, whatever comes of it.
    #[track_caller]
    fn press_keys(&self) {
        for key in ["Alt", "Shift", "Q"] {
            self.page.key_down(key);
        }
    }

    /// Presses the keys and waits until the app records. It drops all words that come before.
    #[track_caller]
    fn hold(&self) {
        self.press_keys();
        self.expect_status("recording");
    }

    /// The letter goes first, because the end of a hold is known by all of its keys.
    #[track_caller]
    fn let_go(&self) {
        for key in ["Q", "Shift", "Alt"] {
            self.page.key_up(key);
        }
    }

    #[track_caller]
    fn hears(&self, words: &str) {
        hear(&self.page, words);
    }

    #[track_caller]
    fn status(&self) -> Value {
        status(&self.page)
    }

    #[track_caller]
    fn expect_status(&self, wanted: &str) {
        expect_status(&self.page, wanted);
    }

    /// Where the words go: `input`, `terminal` or nowhere.
    #[track_caller]
    fn target(&self) -> Value {
        known(&self.page, "targetKind")
    }

    #[track_caller]
    fn asked(&self, list: &str) -> Vec<Value> {
        asked(&self.page, list)
    }

    /// What was typed into terminals while somebody talked.
    #[track_caller]
    fn typed_in_terminals(&self) -> Vec<Value> {
        let writes = self.asked("__liveWriteCalls").into_iter();
        writes.map(|write| write["payload"].clone()).collect()
    }

    /// The notes that Send gave to the agent.
    #[track_caller]
    fn sent(&self) -> Vec<String> {
        self.page.read(
            "() => window.__mockBrowser.getCaptureCalls().map((call) => call.note)",
            (),
        )
    }

    /// Where these elements are, all in one look.
    #[track_caller]
    fn edges(&self, selectors: [&str; 3]) -> [Edges; 3] {
        self.page.read(
            "(selectors) => selectors.map((selector) => {
              const { left, right, top, bottom } = document.querySelector(selector).getBoundingClientRect();
              return { left, right, top, bottom };
            })",
            selectors,
        )
    }

    /// Changes what the page in the pane says of itself.
    #[track_caller]
    fn set_guest(&self, change: &Value) {
        self.guest().evaluate_with(
            "(webview, change) => { Object.assign(webview.__guest, change); }",
            change,
        );
    }

    /// The page in the pane has the keyboard. The window only sees the element around it.
    #[track_caller]
    fn focus_guest(&self) {
        self.guest().focus();
    }

    /// The scripts that ran in the page of the pane.
    #[track_caller]
    fn guest_scripts(&self) -> Vec<String> {
        let scripts = self
            .guest()
            .evaluate("(webview) => webview.__guest.scripts");
        serde_json::from_value(scripts).expect("a list of scripts")
    }

    /// The steps back and forward that the pane took.
    #[track_caller]
    fn steps(&self) -> Value {
        self.guest().evaluate("(webview) => webview.__guest.steps")
    }

    #[track_caller]
    fn expect_steps(&self, steps: &[&str]) {
        poll(|| self.steps()).timeout(WAIT).to_be(json!(steps));
    }

    #[track_caller]
    fn turn_mark_on(&self) {
        self.page.get_by_test_id("browser-inspect-toggle").click();
    }
}
