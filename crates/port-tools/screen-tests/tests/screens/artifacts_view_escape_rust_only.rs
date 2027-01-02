//! Escape in the Artifacts view takes back one thing a press: an open menu or card, then a note typed at a waiting mark,
//! then the lit tool, then the live board. It never closes the view, and it closes a window only when the window is the
//! task's own and nothing is left to take back. A board's own Fit is part of the kept place of a canvas. 0.74.0 has
//! neither. Without these, Escape closes a task somebody still works in, a live board ends with the tool, a made-up press
//! of a board closes the window, or a canvas comes back somewhere else.
//!
//! An event of type `escape` is a press on the canvas, whose page is another one than the app's.
use serde_json::{Value, json};

use super::artifacts_view::{
    CARD, CHIP, DRAW, FIELD, SELECT, SHOW_TIMELINE, TIMELINE, TOGGLE, VERSION, VIEW, VIEWER,
    WINDOW, click, expect_gone, expect_pressed, expect_shown, park_and_show_again, window_closes,
};
use super::popout_window_frame_escape::{open_statistics_window, window_calls};
use crate::app::settle_frames;
use crate::artifacts::{
    kept_place, let_go_of_keyboard, of_task, one, open_task, open_todo_from_elsewhere, open_window,
    pricing, push, stub_viewer, viewer, window_params,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Escape turns the lit tool off as its hotkey does, one thing a press, and keeps the task window",
        one_thing_a_press,
    ),
    (
        "the intro card over a lit tool takes the first Escape alone",
        intro_card_first,
    ),
    (
        "in a window of its own Escape takes the tool and the live board before the window, and a board's own press never closes it",
        window_of_its_own,
    ),
    (
        "Escape on a canvas whose window has no keys turns its tool off, and one pressed in the app is the other window's",
        window_without_keys,
    ),
    (
        "Escape on a PDF, where no tool shows, leaves the lit tool as it is",
        pdf_keeps_the_tool,
    ),
    (
        "a window kept out of sight and shown again opens its canvas with the Fit of the board, and on the board fitted last",
        board_fit_is_kept,
    ),
    (
        "a held Escape closes no window of its own past its first press",
        held_escape_in_a_window,
    ),
]);

const MARK_FIELD: &str = "artifact-mark-note-input";
const INTRO: &str = "artifacts-intro";
const UNSAVED: &str = "task-detail-unsaved-confirm";

#[derive(Clone, Copy, Debug)]
enum From {
    Canvas,
    App,
}

#[track_caller]
fn press(page: &Page, from: From) {
    match from {
        From::Canvas => press_on_canvas(page),
        From::App => page.press("Escape"),
    }
}

#[track_caller]
fn press_on_canvas(page: &Page) {
    push(page, &json!({ "type": "escape" }));
}

/// Sends these events so that the view gets all but the first in one batch. The first one wakes it.
#[track_caller]
fn push_together(page: &Page, events: &[Value]) {
    let mut all = vec![json!({ "type": "moving" })];
    all.extend_from_slice(events);
    page.evaluate_with(
        "(events) => { for (const event of events) window.__pushViewerEvent(event); }",
        all,
    );
}

#[track_caller]
fn live(page: &Page, board: Option<u32>) {
    push(page, &json!({ "type": "live", "board": board }));
}

/// A line drawn on the canvas, which leaves a mark waiting for its note.
#[track_caller]
fn stroke(page: &Page) {
    push(
        page,
        &json!({
            "type": "stroke", "board": 0, "boardTitle": "Pricing",
            "points": [{ "x": 10, "y": 300 }, { "x": 110, "y": 340 }], "boardWidth": 1280, "boardHeight": 800,
        }),
    );
}

/// How often the view ended a live board.
#[track_caller]
fn ended_live(page: &Page) -> u64 {
    viewer(page, "setLiveCalls").as_u64().unwrap_or_default()
}

#[track_caller]
fn expect_ended_live(page: &Page, count: u64) {
    poll(|| ended_live(page)).to_be(count);
}

/// How many marks on the canvas wait for a note.
#[track_caller]
fn expect_waiting_marks(page: &Page, count: usize) {
    poll(|| {
        let marks = viewer(page, "marks");
        let marks = marks.as_array().cloned().unwrap_or_default();
        marks.iter().filter(|mark| mark["pending"] == true).count()
    })
    .to_be(count);
}

#[track_caller]
fn expect_tool_told(page: &Page, tool: &str) {
    poll(|| {
        viewer(page, "tools")
            .as_array()
            .and_then(|tools| tools.last().cloned())
    })
    .to_be(Some(json!(tool)));
}

/// Takes the pointer off the button just clicked, whose tip would take the next Escape.
#[track_caller]
fn pointer_away(page: &Page) {
    page.mouse_move(5.0, 5.0);
    expect(&page.get_by_role(&Role::of("tooltip"))).to_have_count(0);
}

#[track_caller]
fn light(page: &Page, tool: &str) {
    let button = page.get_by_test_id(tool);
    if button.get_attribute("aria-pressed").as_deref() != Some("true") {
        button.click();
    }
    expect_pressed(page, tool, true);
    pointer_away(page);
}

/// Holds Escape down for three key events, and looks that the last two say that they are repeats. `first` looks at what
/// the first one did, while the key is still down.
#[track_caller]
fn hold_escape(page: &Page, first: impl FnOnce()) {
    page.evaluate(
        "() => {
          const held = [];
          window.__heldEscapes = held;
          const note = (event) => { if (event.key === 'Escape') held.push(event.repeat); };
          window.addEventListener('keydown', note, { capture: true });
          window.addEventListener('keyup', () => window.removeEventListener('keydown', note, { capture: true }), { once: true });
        }",
    );
    page.key_down("Escape");
    first();
    page.key_down("Escape");
    page.key_down("Escape");
    page.key_up("Escape");
    assert_eq!(
        page.evaluate("() => window.__heldEscapes"),
        json!([false, true, true])
    );
}

#[track_caller]
fn open_canvas(page: &Page) {
    click(page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    stub_viewer(page);
}

fn one_thing_a_press() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    open_canvas(&page);

    for from in [From::Canvas, From::App] {
        tool_goes_off(&page, from);
        mark_goes_with_the_tool(&page, from);
        board_outlives_the_tool(&page, from);
    }
    held_leaves_the_board(&page);
    batches_take_one_step_each(&page);
    board_press_leaves_a_typed_note(&page);
    others_keep_their_escape(&page);
}

/// Draw and Select each turn off, and the choice is remembered.
fn tool_goes_off(page: &Page, from: From) {
    for tool in [DRAW, SELECT] {
        light(page, tool);
        press(page, from);
        expect_pressed(page, tool, false);
        expect_tool_told(page, "none");
    }
    let stored = page.evaluate("() => Object.values(localStorage)");
    assert!(
        stored
            .as_array()
            .is_some_and(|all| all.contains(&json!("none"))),
        "{from:?}: {stored}"
    );
}

/// A waiting mark with nothing typed goes with the tool, and a typed note goes first.
fn mark_goes_with_the_tool(page: &Page, from: From) {
    let note = page.get_by_test_id(MARK_FIELD);
    // Blanks are no note.
    for typed in ["", "   "] {
        light(page, DRAW);
        stroke(page);
        expect(&note).to_be_focused();
        note.fill(typed);
        note.blur();
        press(page, from);
        expect_pressed(page, DRAW, false);
        expect_gone(page, MARK_FIELD);
        expect_waiting_marks(page, 0);
    }

    light(page, DRAW);
    stroke(page);
    note.fill("Make this bigger");
    note.blur();
    press(page, from);
    expect(&note).to_have_value("");
    expect_pressed(page, DRAW, true);
    expect_waiting_marks(page, 1);
    press(page, from);
    expect_gone(page, MARK_FIELD);
    expect_pressed(page, DRAW, false);
    expect_waiting_marks(page, 0);
}

/// A live board keeps playing on the press that turns the tool off. The next press ends it, and one more does nothing.
fn board_outlives_the_tool(page: &Page, from: From) {
    live(page, Some(0));
    light(page, DRAW);
    let before = ended_live(page);
    press(page, from);
    expect_pressed(page, DRAW, false);
    assert_eq!(ended_live(page), before, "{from:?}");
    press(page, from);
    expect_ended_live(page, before + 1);
    press(page, from);
    settle_frames(page, 2);
    expect_shown(page, WINDOW);
    expect_shown(page, VIEW);
    assert_eq!(ended_live(page), before + 1, "{from:?}");
}

fn held_leaves_the_board(page: &Page) {
    live(page, Some(0));
    light(page, DRAW);
    let before = ended_live(page);
    hold_escape(page, || expect_pressed(page, DRAW, false));
    settle_frames(page, 2);
    assert_eq!(ended_live(page), before);
    live(page, None);
}

/// The page of the canvas can pass on several events before the view is drawn again.
fn batches_take_one_step_each(page: &Page) {
    let escape = json!({ "type": "escape" });
    let note = page.get_by_test_id(MARK_FIELD);
    light(page, DRAW);
    stroke(page);
    note.fill("Make this bigger");
    push_together(page, &[escape.clone(), escape.clone()]);
    expect_pressed(page, DRAW, false);
    expect_gone(page, MARK_FIELD);
    expect_waiting_marks(page, 0);

    // Escape and then the tool's own key: off, and on again.
    light(page, DRAW);
    push_together(
        page,
        &[
            escape.clone(),
            json!({ "type": "tool", "tool": "draw" }),
            json!({ "type": "send" }),
        ],
    );
    expect_tool_told(page, "draw");
    expect_pressed(page, DRAW, true);

    // A board made live by the same batch is ended by the press after it.
    click(page, DRAW);
    expect_pressed(page, DRAW, false);
    let before = ended_live(page);
    push_together(page, &[json!({ "type": "live", "board": 0 }), escape]);
    expect_ended_live(page, before + 1);
}

fn board_press_leaves_a_typed_note(page: &Page) {
    let note = page.get_by_test_id(MARK_FIELD);
    light(page, DRAW);
    stroke(page);
    note.fill("Make this bigger");
    expect(&note).to_be_focused();
    // The view event is read after the press, so its zoom in the store says that the press was read.
    push(page, &json!({ "type": "escape", "fromBoard": true }));
    push(
        page,
        &json!({ "type": "view", "x": 0, "y": 0, "zoom": 0.42 }),
    );
    poll(|| kept_place(page)["zoom"].clone()).to_be(json!(0.42));
    expect(&note).to_have_value("Make this bigger");
    expect_pressed(page, DRAW, true);
    expect_waiting_marks(page, 1);
    note.press("Escape");
    expect_gone(page, MARK_FIELD);
}

/// The message box, a mark's field, an open menu and the Timeline keep their Escape, and the tool stays lit.
fn others_keep_their_escape(page: &Page) {
    light(page, DRAW);
    let field = page.get_by_test_id(FIELD);
    field.fill("Hello");
    field.press("Escape");
    expect(&field).to_have_value("");
    field.press("Escape");
    expect_pressed(page, DRAW, true);
    field.blur();

    stroke(page);
    expect(&page.get_by_test_id(MARK_FIELD)).to_be_focused();
    page.press("Escape");
    expect_gone(page, MARK_FIELD);
    expect_pressed(page, DRAW, true);

    // A press on the canvas leaves the menu up, so the canvas's own Escape closes that first too.
    for from in [From::App, From::Canvas] {
        click(page, CHIP);
        expect(&page.get_by_test_id(VERSION).first()).to_be_visible();
        press(page, from);
        expect_gone(page, VERSION);
        expect_pressed(page, DRAW, true);
    }
    // So does one from the page of a live board.
    click(page, CHIP);
    expect(&page.get_by_test_id(VERSION).first()).to_be_visible();
    push(page, &json!({ "type": "escape", "fromBoard": true }));
    expect_gone(page, VERSION);
    expect_pressed(page, DRAW, true);

    click(page, SHOW_TIMELINE);
    expect_shown(page, TIMELINE);
    page.press("Escape");
    expect_gone(page, TIMELINE);
    expect_pressed(page, DRAW, true);

    // No tool is at hand while the Timeline shows, so the canvas's own Escape ends the live board.
    live(page, Some(0));
    light(page, DRAW);
    click(page, SHOW_TIMELINE);
    expect_shown(page, TIMELINE);
    pointer_away(page);
    let before = ended_live(page);
    press_on_canvas(page);
    expect_ended_live(page, before + 1);
    page.press("Escape");
    expect_gone(page, TIMELINE);
    expect_pressed(page, DRAW, true);
}

fn intro_card_first() {
    let page = open_task(&one(), &[]);
    open_canvas(&page);
    expect_pressed(&page, DRAW, true);
    // The card over an open canvas, as it is when the first save of an agent opens the view.
    page.evaluate(
        "() => {
          window.__zustandStores.config.setState(({ config }) => ({ config: { ...config, artifactsIntroSeen: false } }));
        }",
    );
    expect_shown(&page, "artifacts-intro-card");
    page.press("Escape");
    expect_gone(&page, INTRO);
    expect_pressed(&page, DRAW, true);
    page.press("Escape");
    expect_pressed(&page, DRAW, false);
}

fn window_of_its_own() {
    set_timeout(45_000);
    let params = window_params(&[("artifactsView", json!(true))]);
    let page = open_window(&one(), &params, &[], &[]);
    page.get_by_test_id(CARD).first().click();
    stub_viewer(&page);
    tool_and_board_before_the_window(&page);
    board_presses_never_close(&page);
}

fn tool_and_board_before_the_window(page: &Page) {
    let closes = || window_closes(page);
    // From the app, held down: one press.
    let_go_of_keyboard(page);
    expect_pressed(page, DRAW, true);
    hold_escape(page, || expect_pressed(page, DRAW, false));
    settle_frames(page, 2);
    assert_eq!(closes(), 0);
    page.press("Escape");
    poll(closes).to_be(json!(1));

    // From the canvas. The live board takes a press of its own.
    live(page, Some(0));
    light(page, DRAW);
    press_on_canvas(page);
    expect_pressed(page, DRAW, false);
    let before = ended_live(page);
    press_on_canvas(page);
    expect_ended_live(page, before + 1);
    settle_frames(page, 2);
    assert_eq!(closes(), 1);
    press_on_canvas(page);
    poll(closes).to_be(json!(2));
}

/// The page of a live board can make its presses up. The canvas's own one asks about unsaved edits.
fn board_presses_never_close(page: &Page) {
    let window = page.get_by_test_id(WINDOW);
    window
        .get_by_role(&Role::exactly("button", "Actions"))
        .click();
    page.get_by_role(&Role::of("menu"))
        .get_by_role(&Role::named("button", "Edit"))
        .click();
    expect_shown(page, "task-detail-edit-scroll");
    window
        .get_by_role(&Role::of("textbox"))
        .first()
        .fill("Renamed task");
    click(page, TOGGLE);
    expect_shown(page, CHIP);
    stub_viewer(page);

    // Live first, since a board that is made live turns the tool off.
    live(page, Some(0));
    light(page, DRAW);
    let_go_of_keyboard(page);
    let before = ended_live(page);
    let closed = window_closes(page);
    // One press for the tool, one for the board, and two with nothing left to take back.
    let forged = json!({ "type": "escape", "fromBoard": true });
    push_together(page, &vec![forged; 4]);
    expect_pressed(page, DRAW, false);
    expect_ended_live(page, before + 1);
    settle_frames(page, 2);
    // A close that got through would ask about the edits.
    expect_gone(page, UNSAVED);

    press_on_canvas(page);
    expect_shown(page, UNSAVED);
    assert_eq!(window_closes(page), closed);
}

fn window_without_keys() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    // Somewhere in the window that is no control, so that it has the keys.
    page.get_by_test_id(WINDOW)
        .click_with(crate::locator::Click {
            position: Some((20.0, 10.0)),
            ..crate::locator::Click::default()
        });
    open_canvas(&page);
    live(&page, Some(0));
    light(&page, DRAW);

    // Another window comes to the front, and the keys are for that one.
    open_todo_from_elsewhere(&page);
    expect(&page.get_by_test_id(WINDOW)).to_have_count(2);
    poll(|| {
        page.evaluate(
            "() => {
              const sent = window.__viewerStub.toolKeys.at(-1);
              return sent === undefined ? 'none sent' : JSON.parse(sent).toggleView ?? null;
            }",
        )
    })
    .to_be(Value::Null);

    let before = ended_live(&page);
    press_on_canvas(&page);
    expect_pressed(&page, DRAW, false);
    assert_eq!(ended_live(&page), before);

    // The canvas's own key for the tool lights it again without taking the keys back.
    push(&page, &json!({ "type": "tool", "tool": "draw" }));
    expect_pressed(&page, DRAW, true);
    // A field with the keyboard or an open tip would take the key before either window.
    pointer_away(&page);
    let_go_of_keyboard(&page);
    page.press("Escape");
    expect(&page.get_by_test_id(WINDOW)).to_have_count(1);
    expect_pressed(&page, DRAW, true);
}

fn pdf_keeps_the_tool() {
    let mut brief = pricing();
    brief["versions"][2]["pdf"] = json!("Project brief.pdf");
    let page = open_task(&of_task(&[brief]), &[]);
    open_canvas(&page);
    push(&page, &json!({ "type": "ready" }));
    poll(|| viewer(&page, "shown")).until(|shown| holds(shown, r#""pdf":"Project brief.pdf""#));
    expect_shown(&page, FIELD);
    expect_gone(&page, DRAW);
    page.get_by_test_id(VIEW).press("Escape");

    click(&page, CHIP);
    page.get_by_test_id(VERSION).having_text("v2").click();
    expect_gone(&page, VERSION);
    expect_shown(&page, VIEWER);
    expect_pressed(&page, DRAW, true);
}

/// Whether a text of the page has these words.
fn holds(text: &Value, words: &str) -> bool {
    text.as_str().is_some_and(|text| text.contains(words))
}

fn board_fit_is_kept() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    open_canvas(&page);
    // Fitted to one board it comes back fitted to that board. Once that Fit is off it still names the board, or a place
    // past the edge of the canvas would be pulled back.
    for (x, field) in [(5, "fitBoard"), (6, "restBoard")] {
        let mut view = json!({ "type": "view", "x": x, "y": -90, "zoom": 1.5 });
        view[field] = json!("boards/cart.html");
        push(&page, &view);
        poll(|| kept_place(&page)[field].clone()).to_be(json!("boards/cart.html"));
        park_and_show_again(&page);
        stub_viewer(&page);
        let wanted = format!(r#""{field}":"boards/cart.html""#);
        poll(|| viewer(&page, "shown")).until(|shown| holds(shown, &wanted));
    }
}

/// The first press is something else's, as when it turns the tool of the canvas off.
fn held_escape_in_a_window() {
    let page = open_statistics_window();
    page.evaluate(
        "() => {
          window.addEventListener('keydown', (event) => event.preventDefault(), { capture: true, once: true });
        }",
    );
    hold_escape(&page, || {});
    // The close is at once, so one that the held key let through would be a second entry.
    page.press("Escape");
    poll(|| window_calls(&page)).to_be(["close"]);
    settle_frames(&page, 2);
    assert_eq!(window_calls(&page), ["close"]);
}
