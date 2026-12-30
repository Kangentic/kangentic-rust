//! Holding the back button to talk, and clicking or drawing with the left one meanwhile. The hold has to end exactly once, whichever of
//! them comes up first.
//!
//! These press as a real mouse does, because the browser has rules of its own: a button that changes while another one is down comes as
//! a `pointermove`, and a canceled `pointerdown` keeps all mouse events away until the last one is up.
use serde_json::{Value, json};

use super::dictation_note_input::talk::{
    BACK, BY_BACK, BY_KEY, FINAL, LEFT, MIDDLE, NOTHING, Talk, asked, ends, expect_status, hear,
    known, lifted, mouse, moved, pressed, status, steer,
};
use crate::app::{create_project, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;
use crate::values::assert_matches;

pub const FILE: File = File::free(&[
    (
        "a push-to-talk hold with the left button in play > Back lifted before Left ends the hold once, and the click still lands",
        back_lifted_first,
    ),
    (
        "a push-to-talk hold with the left button in play > Left lifted before Back keeps the hold, and the click lands",
        left_lifted_first,
    ),
    (
        "a push-to-talk hold with the left button in play > Back pressed with Left already down starts a hold",
        left_is_down_already,
    ),
    (
        "a push-to-talk hold with the left button in play > the next pointer event ends a hold whose release was never seen",
        missed_release,
    ),
    (
        "a push-to-talk hold with the left button in play > a press during finalize is refused, and the refined text still replaces the preview",
        press_while_it_writes,
    ),
    (
        "a push-to-talk hold with the left button in play > main reporting an OS blur ends the hold, and a DOM blur does not",
        window_loses_focus,
    ),
    (
        "a push-to-talk hold with the left button in play > a Back press is left uncanceled, Back keeps its own mouse events off the page, and only its lift is kept from the page",
        what_the_page_sees,
    ),
    (
        "a push-to-talk hold with the left button in play > a second Back press with no release between ends the hold once, and starts nothing",
        second_press,
    ),
    (
        "a push-to-talk hold with the left button in play > a lift of Left with Back's release never seen is kept for the page",
        lift_of_left_is_the_users,
    ),
    (
        "a push-to-talk hold with the left button in play > a one-shot mouse binding does not fire on a chorded press, and a chorded Back press is left uncanceled",
        other_binding,
    ),
    (
        "a push-to-talk hold with the left button in play > a keyboard-bound hold has its keydown canceled",
        by_key,
    ),
]);

/// The middle of the button that the test lays over the board. All of the mouse happens there.
const PLACE: (f64, f64) = (700.0, 450.0);

/// The board with the cursor in its search, and a plain button over it that notes what reaches it.
struct App {
    page: Page,
}

impl App {
    #[track_caller]
    fn open() -> Self {
        Self::open_with(BY_BACK, &[])
    }

    #[track_caller]
    fn open_with(talk: Talk, other_keys: &[(&str, &str)]) -> Self {
        set_timeout(45_000);
        let page = talk.open_with((1280, 800), other_keys, &[]);
        create_project(&page, "dictation-mouse-hold");
        page.evaluate(
            "() => {
              const seen = { clicks: [], lifts: [], inputs: [] };
              window.__seen = seen;
              // It hears of them after the app, so it also sees what the app did to them.
              for (const type of ['pointerdown', 'pointermove', 'keydown']) {
                addEventListener(type, (event) => {
                  seen.inputs.push({ type, button: event.button ?? -1, isCanceled: event.defaultPrevented });
                }, true);
              }
              document.addEventListener('pointerup', (event) => { seen.lifts.push(event.button); });
              const button = document.createElement('button');
              button.style.cssText = 'position:fixed;left:600px;top:400px;width:200px;height:100px;z-index:2147483647';
              for (const type of ['mousedown', 'mouseup', 'click']) {
                button.addEventListener(type, (event) => { seen.clicks.push(type + ':' + event.button); });
              }
              document.body.appendChild(button);
            }",
        );
        let app = Self { page };
        app.search().click();
        app.glide(0);
        app
    }

    fn search(&self) -> Locator {
        self.page.get_by_test_id("board-search")
    }

    /// Presses a button. `held` is all that is down after it.
    #[track_caller]
    fn press(&self, button: &str, held: u32) {
        mouse(&self.page, pressed(PLACE, button, held));
    }

    #[track_caller]
    fn lift(&self, button: &str, held: u32) {
        mouse(&self.page, lifted(PLACE, button, held));
    }

    /// The mouse says what is down, without a press or a lift.
    #[track_caller]
    fn glide(&self, held: u32) {
        mouse(&self.page, moved(PLACE, held));
    }

    /// Holds the back button until the app takes it for a hold. In the first 200 ms it could still be a short press, which goes a page
    /// back, and the chip is not shown yet.
    #[track_caller]
    fn hold_back(&self, held: u32) {
        self.press("back", held);
        expect_status(&self.page, "recording");
        poll(|| known(&self.page, "concealed"))
            .timeout(10_000)
            .to_be(false);
    }

    #[track_caller]
    fn status(&self) -> Value {
        status(&self.page)
    }

    #[track_caller]
    fn comes_to(&self, wanted: &str) {
        poll(|| self.status()).to_be(wanted);
    }

    #[track_caller]
    fn ends(&self) -> Vec<Value> {
        ends(&self.page)
    }

    #[track_caller]
    fn starts(&self) -> usize {
        asked(&self.page, "__startCalls").len()
    }

    #[track_caller]
    fn stops(&self) -> usize {
        asked(&self.page, "__stopCalls").len()
    }

    /// The phases of all holds, such as `press` and `end`.
    #[track_caller]
    fn phases(&self) -> Vec<Value> {
        let traces = asked(&self.page, "__holdTraces").into_iter();
        traces.map(|trace| trace["phase"].clone()).collect()
    }

    /// What reached the page: `clicks` on the button, `lifts` of any button, or all `inputs`.
    #[track_caller]
    fn seen(&self, what: &str) -> Vec<Value> {
        self.page.read("(what) => window.__seen[what]", what)
    }

    /// The click into the search has left its own.
    #[track_caller]
    fn forget_lifts(&self) {
        self.page
            .evaluate("() => { window.__seen.lifts.length = 0; }");
    }
}

/// The events of this kind that say that the back button changed.
fn of_back(inputs: &[Value], kind: &str) -> Vec<Value> {
    let is_wanted = |input: &&Value| input["type"] == kind && input["button"] == 3;
    inputs.iter().filter(is_wanted).cloned().collect()
}

/// The lift of the back button is a `pointermove` here, and the `pointerup` after it is that of the left one.
fn back_lifted_first() {
    let app = App::open();
    app.hold_back(BACK);
    app.press("left", BACK | LEFT);
    assert_eq!(app.status(), "recording");

    app.lift("back", LEFT);
    app.comes_to("idle");
    app.lift("left", 0);
    assert_eq!(app.ends(), ["lifted-with-other-button"]);
    assert_eq!(app.stops(), 1);
    assert_eq!(app.seen("clicks"), ["mousedown:0", "mouseup:0"]);
}

fn left_lifted_first() {
    let app = App::open();
    app.hold_back(BACK);
    app.press("left", BACK | LEFT);
    app.lift("left", BACK);
    assert_eq!(app.status(), "recording");

    app.lift("back", 0);
    app.comes_to("idle");
    assert_eq!(app.ends(), ["released"]);
    assert_eq!(app.stops(), 1);
    assert_eq!(app.seen("clicks"), ["mousedown:0", "mouseup:0", "click:0"]);
}

fn left_is_down_already() {
    let app = App::open();
    app.press("left", LEFT);
    app.hold_back(BACK | LEFT);
    app.lift("left", BACK);
    assert_eq!(app.status(), "recording");

    app.lift("back", 0);
    app.comes_to("idle");
    assert_eq!(app.starts(), 1);
    assert_eq!(app.ends(), ["released"]);
    assert_eq!(app.seen("clicks"), ["mousedown:0", "mouseup:0", "click:0"]);
}

/// The button came up where no event tells of it, such as over another window.
fn missed_release() {
    let app = App::open();
    app.hold_back(BACK);
    app.glide(0);
    app.comes_to("idle");
    assert_eq!(app.ends(), ["missed-release"]);
}

fn press_while_it_writes() {
    let app = App::open();
    steer(&app.page, "__blockStop", &json!([]));
    app.hold_back(BACK);
    hear(&app.page, "live words");
    expect(&app.search()).to_have_value("live words");
    app.lift("back", 0);
    app.comes_to("finalizing");

    app.press("back", BACK);
    app.lift("back", 0);
    assert_eq!(app.starts(), 1);
    assert_eq!(app.phases(), ["press", "end", "refused"]);
    let traces = asked(&app.page, "__holdTraces");
    let press = json!({ "reason": null, "buttons": BACK, "targetKind": null });
    assert_matches(&traces[0], &press);
    // Only the end knows where the words went.
    assert_matches(
        &traces[1],
        &json!({ "reason": "released", "targetKind": "input" }),
    );
    assert_matches(&traces[2], &press);

    steer(&app.page, "__releaseStop", &json!([]));
    app.comes_to("idle");
    // If the second press had begun anything, the field would have been forgotten, with the live words still in it.
    expect(&app.search()).to_have_value(FINAL);
}

/// A click into the page of a Browser pane takes the focus from the document, and the user is still in the window.
fn window_loses_focus() {
    let app = App::open();
    app.hold_back(BACK);
    app.page
        .evaluate("() => { window.dispatchEvent(new Event('blur')); }");
    assert_eq!(app.status(), "recording");

    app.page
        .evaluate("() => { window.__emitDictationWindowBlur(); }");
    app.comes_to("idle");
    assert_eq!(app.ends(), ["window-blur"]);
}

fn what_the_page_sees() {
    let app = App::open();
    app.forget_lifts();
    app.hold_back(BACK);
    // The press is not canceled, because that would take the events of the left button away too.
    assert_eq!(
        of_back(&app.seen("inputs"), "pointerdown"),
        [json!({ "type": "pointerdown", "button": 3, "isCanceled": false })]
    );

    app.lift("back", 0);
    app.comes_to("idle");
    assert_eq!(app.seen("clicks"), NOTHING);
    expect(&app.search()).to_be_focused();
    assert_eq!(app.ends(), ["released"]);
    assert_eq!(app.seen("lifts"), NOTHING);
}

fn second_press() {
    let app = App::open();
    app.hold_back(BACK);
    app.press("back", BACK);
    app.comes_to("idle");
    assert_eq!(app.starts(), 1);
    assert_eq!(app.stops(), 1);
    assert_eq!(app.ends(), ["second-press"]);
    assert_eq!(app.phases(), ["press", "end"]);
}

/// This lift ends the hold too, but it is the end of a click of the user, so the page gets it.
fn lift_of_left_is_the_users() {
    let app = App::open();
    app.forget_lifts();
    app.hold_back(BACK);
    app.press("left", BACK | LEFT);
    app.lift("left", 0);
    app.comes_to("idle");
    assert_eq!(app.ends(), ["missed-release"]);
    assert_eq!(app.seen("lifts"), [json!(0)]);
}

/// The panel of the projects stands for anything that a press of a mouse button does at once. In the middle of a line that somebody draws
/// it must not happen.
fn other_binding() {
    let app = App::open_with(BY_BACK, &[("view.toggleSidebar", "Mouse:Middle")]);
    let sidebar = app.page.get_by_test_id("sidebar-area");
    expect(&sidebar).to_have_attribute("data-open", "true");

    // A move with the back button down is no press of it.
    app.glide(BACK);
    settle_frames(&app.page, 1);
    assert_eq!(app.starts(), 0);
    app.glide(0);

    app.press("left", LEFT);
    app.press("middle", LEFT | MIDDLE);
    settle_frames(&app.page, 1);
    expect(&sidebar).to_have_attribute("data-open", "true");
    app.lift("middle", LEFT);

    // The back button does begin a hold while the left one is down, and the page gets that move as it is, because the line needs it.
    let before = app.seen("inputs").len();
    app.press("back", LEFT | BACK);
    expect_status(&app.page, "recording");
    assert_eq!(
        of_back(&app.seen("inputs")[before..], "pointermove"),
        [json!({ "type": "pointermove", "button": 3, "isCanceled": false })]
    );
    app.lift("back", LEFT);
    app.lift("left", 0);
    app.comes_to("idle");

    // Alone the middle button does what it is bound to.
    app.press("middle", MIDDLE);
    app.lift("middle", 0);
    expect(&sidebar).to_have_attribute("data-open", "false");
}

/// A key is canceled, or it would write its letter.
fn by_key() {
    let app = App::open_with(BY_KEY, &[]);
    for key in ["Alt", "Shift", "Q"] {
        app.page.key_down(key);
    }
    expect_status(&app.page, "recording");
    let mut inputs = app.seen("inputs");
    inputs.retain(|input| input["type"] == "keydown");
    let last = inputs.pop().unwrap_or_default();
    assert_matches(&last, &json!({ "type": "keydown", "isCanceled": true }));
    for key in ["Q", "Shift", "Alt"] {
        app.page.key_up(key);
    }
    app.comes_to("idle");
}
