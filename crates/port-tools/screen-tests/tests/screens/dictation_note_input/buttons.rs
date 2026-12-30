//! The back and forward buttons of a mouse over the Browser pane. They go through its pages, and one of them can also be the button to
//! hold and talk. Then a short press goes a page back, and a long one is for talking.
//!
//! The page in the pane keeps the mouse to itself, so the core tells the window of its buttons, with the time of each. A test says that
//! time, and need not wait for a long press.
use serde_json::{Value, json};

use super::talk::{
    BACK, BACK_DOWN, BACK_UP, BY_BACK, BY_KEY, FINAL, FORWARD_DOWN, LEFT, NOTHING, Talk, ends,
    lifted, mouse, moved, point, point_in_guest, pressed,
};
use super::{App, WAIT};
use crate::app::{page_now, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Role};

/// A page that no pane has told the core of.
const UNKNOWN_GUEST: u32 = 4242;
/// From press to lift: a short press, and one that is surely long.
const SHORT: i64 = 40;
const LONG: i64 = 1_500;

impl App {
    /// The pane that a button would move, with pages in both directions. So a press that is wrongly taken for a step has somewhere to go.
    #[track_caller]
    fn with_history(talk: Talk) -> Self {
        let app = Self::with_pane(talk);
        app.set_history(true);
        app.note().click();
        app
    }

    #[track_caller]
    fn set_history(&self, has_pages: bool) {
        self.set_guest(&json!({ "canGoBack": has_pages, "canGoForward": has_pages }));
    }

    /// The back button in the page of the pane, `down` or `up`.
    #[track_caller]
    fn back_in_guest(&self, phase: &str, at: i64) {
        point_in_guest(&self.page, UNKNOWN_GUEST, &[("back", phase, at)]);
    }

    /// Presses it there until the app records. Gives the time of the press.
    #[track_caller]
    fn hold_back_in_guest(&self) -> i64 {
        let at = page_now();
        self.back_in_guest("down", at);
        self.expect_status("recording");
        at
    }

    /// Gives the pane's page an id and has it say that it is loaded, and waits until the core knows it.
    #[track_caller]
    fn attach_guest(&self, guest: u32) {
        self.guest().evaluate_with(
            "(webview, guest) => {
              webview.getWebContentsId = () => guest;
              webview.dispatchEvent(new Event('dom-ready'));
            }",
            guest,
        );
        let is_known = || {
            self.page.evaluate_with(
                "(guest) => window.__mockBrowser.getPaneCalls()
                  .some((call) => call.type === 'register' && call.input.webContentsId === guest)",
                guest,
            )
        };
        poll(is_known).to_be(true);
    }

    /// Neither the mouse nor the keyboard is in the pane. Then only the id of its page can tell which pane is meant.
    #[track_caller]
    fn leave_the_pane(&self) {
        self.page.mouse_move(1.0, 1.0);
        self.page
            .evaluate("() => { document.activeElement?.blur(); }");
    }

    /// Lays the mouse over the pane, and gives the place.
    #[track_caller]
    fn hover_pane(&self) -> (f64, f64) {
        let (x, y) = self.pane().bounding_box().middle();
        self.page.mouse_move(x, y);
        (x, y)
    }
}

pub fn guest_hold() {
    let app = App::with_history(BY_BACK);
    let at = app.hold_back_in_guest();
    app.back_in_guest("up", at + LONG);
    app.expect_status("idle");
    // A short press ends there too, so this is the difference.
    assert_eq!(app.steps(), json!([]));
    assert_eq!(ends(&app.page), ["guest-up"]);
}

/// The press already began to record, and the lift has to end that as well.
pub fn guest_tap() {
    let app = App::with_history(BY_BACK);
    let at = app.hold_back_in_guest();
    app.back_in_guest("up", at + SHORT);
    app.expect_status("idle");
    assert_eq!(app.steps(), json!(["goBack"]));
}

/// When the mouse leaves the pane with a button down, the page never says that it came up. The core then says so by itself, and
/// sometimes there was no press at all.
pub fn release_without_press() {
    let app = App::with_pane(BY_BACK);
    app.back_in_guest("up", page_now());
    settle_frames(&app.page, 2);
    assert_eq!(app.status(), "idle");

    // The next press is taken as ever.
    let at = app.hold_back_in_guest();
    app.back_in_guest("up", at + LONG);
    app.expect_status("idle");
}

/// The lift of the first press never came. The second one ends the hold, and its own quick lift is no step back.
pub fn second_press_in_guest() {
    let app = App::with_history(BY_BACK);
    let later = app.hold_back_in_guest() + 5_000;
    let press = [("back", "down", later), ("back", "up", later + SHORT)];
    point_in_guest(&app.page, UNKNOWN_GUEST, &press);
    app.expect_status("idle");
    assert_eq!(app.steps(), json!([]));
    assert_eq!(app.asked("__startCalls").len(), 1);
    let traces = app.page.evaluate(
        "() => window.electronAPI.dictation.__holdTraces.map((trace) => [trace.phase, trace.reason])",
    );
    assert_eq!(
        traces,
        json!([["press", null], ["end", "guest-second-press"]])
    );
    expect(&app.note()).to_have_value(FINAL);
}

pub fn second_press_in_window() {
    let app = App::with_history(BY_BACK);
    point(&app.page, &[BACK_DOWN]);
    app.expect_status("recording");
    point(&app.page, &[BACK_DOWN]);
    point(&app.page, &[BACK_UP]);
    app.expect_status("idle");
    assert_eq!(app.steps(), json!([]));
    expect(&app.note()).to_have_value(FINAL);
}

/// The app first asks the page what has the focus. When the button is up before the answer, nothing else would end the recording.
pub fn release_during_probe() {
    let app = App::with_pane(BY_BACK);
    app.focus_guest();
    app.guest().evaluate(
        "(webview) => {
          const answer = webview.executeJavaScript;
          webview.executeJavaScript = async (script) => {
            await new Promise((resolve) => { webview.__answer = resolve; });
            return answer(script);
          };
        }",
    );
    let at = page_now();
    app.back_in_guest("down", at);
    poll(|| app.guest().evaluate("(webview) => typeof webview.__answer"))
        .timeout(WAIT)
        .to_be("function");

    // The lift and the answer come in one turn.
    app.guest().evaluate_with(
        "(webview, [guest, at]) => {
          window.__mockBrowser.emitGuestMouseButton(guest, 'back', 'up', at);
          webview.__answer();
        }",
        json!([UNKNOWN_GUEST, at + LONG]),
    );
    poll(|| app.asked("__cancelCalls"))
        .timeout(WAIT)
        .to_be(["mock-dictation-1"]);
    assert_eq!(app.status(), "idle");
}

/// A move with nothing down tells that the lift was missed. It is no short press, however soon it comes. These come right after each
/// other, because only then could it be taken for one.
pub fn missed_release() {
    let app = App::with_history(BY_BACK);
    let at = app.hover_pane();
    mouse(&app.page, pressed(at, "back", BACK));
    mouse(&app.page, moved(at, 0));
    poll(|| ends(&app.page))
        .timeout(WAIT)
        .to_be(["missed-release"]);
    app.expect_status("idle");
    assert_eq!(app.steps(), json!([]));
}

/// With another button down the lift comes as a move, and it still is the lift.
pub fn tap_with_left_held() {
    let app = App::with_history(BY_BACK);
    let at = app.hover_pane();
    // Sent without waiting for an answer in between. On a busy computer that alone makes a short press a long one.
    app.page.send_together(
        "Input.dispatchMouseEvent",
        vec![
            pressed(at, "back", BACK),
            pressed(at, "left", BACK | LEFT),
            lifted(at, "back", LEFT),
        ],
    );
    app.expect_steps(&["goBack"]);
    assert_eq!(ends(&app.page), ["navigation-tap"]);
    app.expect_status("idle");
    mouse(&app.page, lifted(at, "left", 0));
}

/// Who talks by a key never wants the back button to record.
pub fn ignored_when_bound_to_a_key() {
    let app = App::with_pane(BY_KEY);
    app.back_in_guest("down", page_now());
    assert_eq!(app.asked("__holdTraces"), NOTHING);

    // The key comes surely later. One press in all means that the button gave none.
    app.hold();
    app.let_go();
    app.expect_status("idle");
    let traces = app.asked("__holdTraces").into_iter();
    assert_eq!(traces.filter(|trace| trace["phase"] != "end").count(), 1);
    assert_eq!(app.asked("__startCalls").len(), 1);
}

/// Two parts of the app listen for this button, and one press must not be for both. It is never lifted, because a short press may well
/// go forward.
pub fn bound_to_forward() {
    let app = App::with_pane(Talk {
        key: "Mouse:Forward",
        ..BY_KEY
    });
    app.set_guest(&json!({ "canGoForward": true }));
    app.note().click();
    point(&app.page, &[FORWARD_DOWN]);
    app.expect_status("recording");
    assert_eq!(app.steps(), json!([]));
}

/// Short presses of these buttons in the page of the pane, one after the other in one turn.
#[track_caller]
fn tap_in_guest(app: &App, guest: u32, buttons: &[&str]) {
    let mut at = page_now();
    let mut events = Vec::new();
    for button in buttons {
        events.push((*button, "down", at));
        events.push((*button, "up", at + SHORT));
        at += 100;
    }
    point_in_guest(&app.page, guest, &events);
}

pub fn navigates_without_dictation() {
    let guest = 4343;
    let app = App::with_pane(Talk {
        is_off: true,
        ..BY_BACK
    });
    app.set_history(true);
    app.attach_guest(guest);

    app.leave_the_pane();
    tap_in_guest(&app, guest, &["back", "forward"]);
    app.expect_steps(&["goBack", "goForward"]);

    app.hover_pane();
    point(&app.page, &[BACK_DOWN, FORWARD_DOWN]);
    let all = ["goBack", "goForward", "goBack", "goForward"];
    app.expect_steps(&all);

    // Without a page to go to, neither way does anything. Both end in the turn they begin.
    app.set_history(false);
    tap_in_guest(&app, guest, &["back"]);
    point(&app.page, &[BACK_DOWN]);
    assert_eq!(app.steps(), json!(all));
    assert_eq!(app.status(), "idle");
}

/// The usual setup. Forward only goes forward. Back begins to record, and a short press ends that and goes back.
pub fn navigates_with_dictation() {
    let guest = 4545;
    let app = App::with_pane(BY_BACK);
    app.set_history(true);
    app.attach_guest(guest);

    app.leave_the_pane();
    tap_in_guest(&app, guest, &["forward"]);
    app.expect_steps(&["goForward"]);
    assert_eq!(app.status(), "idle");

    app.hover_pane();
    point(&app.page, &[FORWARD_DOWN]);
    app.expect_steps(&["goForward", "goForward"]);

    app.leave_the_pane();
    let at = page_now();
    point_in_guest(&app.page, guest, &[("back", "down", at)]);
    app.expect_status("recording");
    point_in_guest(&app.page, guest, &[("back", "up", at + SHORT)]);
    app.expect_status("idle");
    assert_eq!(app.steps(), json!(["goForward", "goForward", "goBack"]));
}

/// A press that moves the pane is taken away from all others. The field that waits for a new key would never see it, and nobody could
/// choose these buttons.
pub fn nothing_while_a_key_is_chosen() {
    let app = App::with_pane(Talk {
        is_off: true,
        ..BY_KEY
    });
    app.set_history(true);
    // The settings will lie over the pane, so the real mouse could not stay on it.
    let enter = || -> Value {
        app.pane().evaluate(
            "(pane) => { pane.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: null })); }",
        )
    };
    let both = ["goBack", "goForward"];
    enter();
    // Now they do move the pane.
    point(&app.page, &[BACK_DOWN, FORWARD_DOWN]);
    assert_eq!(app.steps(), json!(both));

    app.page.get_by_test_id("settings-button").click();
    app.page
        .get_by_role(&Role::exactly("button", "Hotkeys"))
        .click();
    app.page
        .get_by_test_id("hotkey-row-view.toggleSidebar")
        .get_by_test_id("key-capture-input")
        .click();
    app.page
        .get_by_test_id("key-capture-box")
        .wait_visible(5_000);
    enter();
    point(&app.page, &[BACK_DOWN, FORWARD_DOWN]);
    assert_eq!(app.steps(), json!(both));
}
