//! Drawing on the page and talking at the same time. While Mark is on, the note keeps the keyboard, so that the words go with the
//! drawing. A press on the frame of a window gives the keyboard to its terminal, and the drawing must not count as such a press. Then
//! the words would go to the agent alone. Only real presses show that.
use serde_json::Value;

use super::App;
use super::guest_fields::{in_a_field, password_field};
use super::talk::{
    BACK, BACK_DOWN, BY_BACK, BY_KEY, FINAL, HEARD, LEFT, NOTHING, SHOWN, lifted, mouse, moved,
    point, pressed,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};

type Place = (f64, f64);

/// Further to the right and down.
fn from((x, y): Place, distance: f64) -> Place {
    (x + distance, y + distance)
}

impl App {
    /// The field that lies over the page to draw on.
    fn canvas(&self) -> Locator {
        self.page.get_by_test_id("browser-overlay")
    }

    /// The note of the first drawing. It takes the place of the one note there was before.
    fn first_note(&self) -> Locator {
        self.page.get_by_test_id("annotation-note-1")
    }

    #[track_caller]
    fn draw_a_line(&self) {
        let start = self.canvas().bounding_box().middle();
        let end = from(start, 40.0);
        self.page.mouse_move(start.0, start.1);
        self.page.mouse_down();
        self.page.mouse_move(end.0, end.1);
        self.page.mouse_up();
    }

    #[track_caller]
    fn mouse(&self, event: Value) {
        mouse(&self.page, event);
    }
}

pub fn stroke_during_a_hold() {
    let app = App::with_pane(BY_BACK);
    app.turn_mark_on();
    let canvas = app.canvas();
    let start = canvas.bounding_box().middle();
    let ink = || {
        canvas.evaluate(
            "(canvas) => {
              const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height);
              let inked = 0;
              for (let index = 3; index < data.length; index += 4) if (data[index] > 0) inked += 1;
              return inked;
            }",
        )
    };

    app.mouse(moved(start, 0));
    app.mouse(pressed(start, "back", BACK));
    app.expect_status("recording");
    assert_eq!(ink(), 0);

    app.mouse(pressed(start, "left", BACK | LEFT));
    app.mouse(moved(from(start, 40.0), BACK | LEFT));
    app.mouse(moved(from(start, 80.0), BACK | LEFT));
    app.mouse(lifted(from(start, 80.0), "left", BACK));
    // From here on the page draws the line, and the field lets go of it.
    let lines = app.page.get_by_test_id("annotation-items-1");
    expect(&lines).to_have_text("1");
    poll(ink).to_be(0);

    // The line has ended, although the back button is still down.
    app.mouse(moved(from(start, 20.0), BACK));
    assert_eq!(app.status(), "recording");
    assert_eq!(ink(), 0);
    expect(&app.page.get_by_test_id("annotation-row-2")).to_have_count(0);
    expect(&lines).to_have_text("1");

    app.mouse(lifted(from(start, 20.0), "back", 0));
    app.expect_status("idle");
}

pub fn stroke_focuses_the_note() {
    let app = App::with_pane(BY_BACK);
    app.turn_mark_on();
    expect(&app.note()).to_be_focused();

    app.focus_terminal();
    app.draw_a_line();
    expect(&app.first_note()).to_be_focused();

    point(&app.page, &[BACK_DOWN]);
    app.expect_status("recording");
    assert_eq!(app.target(), "input");
    app.hears(HEARD);
    expect(&app.first_note()).to_have_value(SHOWN);
    assert_eq!(app.typed_in_terminals(), NOTHING);
}

pub fn undo_keeps_focus() {
    let app = App::with_pane(BY_BACK);
    app.turn_mark_on();
    app.draw_a_line();
    expect(&app.first_note()).to_be_focused();

    app.page.get_by_test_id("annotation-undo").click();
    expect(&app.page.get_by_test_id("annotation-row-1")).to_have_count(0);
    // The one note is back, and Mark is still on.
    expect(&app.note()).to_be_focused();
}

/// Whoever goes to the terminal has said where the words belong.
pub fn terminal_wins() {
    let app = App::with_pane(BY_BACK);
    app.turn_mark_on();
    app.focus_terminal();
    point(&app.page, &[BACK_DOWN]);
    app.expect_status("recording");
    assert_eq!(app.target(), "terminal");
}

/// First the user talks, then turns Mark on and draws, all with the back button down. The words leave the terminal and go with the
/// drawing.
pub fn hold_moves_with_mark() {
    let app = App::with_pane(BY_BACK);
    let canvas = app.canvas().bounding_box().middle();
    let toggle = app.page.get_by_test_id("browser-inspect-toggle");
    let toggle = toggle.bounding_box().middle();
    app.mouse(moved(toggle, 0));
    app.focus_terminal();

    app.mouse(pressed(toggle, "back", BACK));
    app.expect_status("recording");
    assert_eq!(app.target(), "terminal");
    app.hears(HEARD);
    poll(|| app.typed_in_terminals()).until(|typed| typed.iter().any(|text| text == SHOWN));

    app.mouse(pressed(toggle, "left", BACK | LEFT));
    app.mouse(lifted(toggle, "left", BACK));
    expect(&app.note()).to_be_focused();
    assert_eq!(app.status(), "recording");
    assert_eq!(app.target(), "input");
    expect(&app.note()).to_have_value(SHOWN);
    // The terminal gets one Backspace for each letter it had.
    let typed = app.typed_in_terminals();
    let erased = "\x7f".repeat(SHOWN.len());
    assert_eq!(typed.last(), Some(&Value::from(erased)));

    let end = from(canvas, 40.0);
    app.mouse(moved(canvas, BACK));
    app.mouse(pressed(canvas, "left", BACK | LEFT));
    app.mouse(moved(end, BACK | LEFT));
    app.mouse(lifted(end, "left", BACK));
    // The words follow the note into that of the first drawing, and are there once.
    expect(&app.first_note()).to_be_focused();
    assert_eq!(app.target(), "input");
    expect(&app.first_note()).to_have_value(SHOWN);

    app.mouse(lifted(end, "back", 0));
    app.expect_status("idle");
    expect(&app.first_note()).to_have_value(FINAL);
}

pub fn hold_moves_with_a_stroke() {
    let app = App::with_pane(BY_BACK);
    app.turn_mark_on();
    app.focus_terminal();
    let start = app.canvas().bounding_box().middle();
    let end = from(start, 40.0);
    app.mouse(moved(start, 0));
    app.mouse(pressed(start, "back", BACK));
    app.expect_status("recording");
    assert_eq!(app.target(), "terminal");

    app.mouse(pressed(start, "left", BACK | LEFT));
    app.mouse(moved(end, BACK | LEFT));
    app.mouse(lifted(end, "left", BACK));
    assert_eq!(app.target(), "input");
    app.hears(HEARD);
    expect(&app.first_note()).to_have_value(SHOWN);

    app.mouse(lifted(end, "back", 0));
    app.expect_status("idle");
}

pub fn shortcut_turns_mark_off() {
    let app = App::with_pane(BY_BACK);
    app.turn_mark_on();
    expect(&app.note()).to_be_focused();
    app.page.press("Control+Shift+C");
    expect(&app.canvas()).to_have_css("pointer-events", "none");
}

/// A hold that began in the field for a password writes nowhere, and Mark, which would move any other hold to the note, does not
/// change that.
pub fn refused_hold_stays() {
    let app = in_a_field(BY_KEY, &password_field());
    app.hold();
    let refusal = "Dictation is off in password fields";
    expect(&app.chip().get_by_text_exactly(refusal)).to_be_visible();

    app.turn_mark_on();
    expect(&app.note()).to_be_focused();
    app.draw_a_line();
    expect(&app.first_note()).to_be_visible();

    app.hears(HEARD);
    assert_ne!(app.target(), "input");
    // Whatever the hold would write is written once it is over.
    app.let_go();
    app.expect_status("idle");
    expect(&app.first_note()).to_have_value("");
    assert_eq!(app.typed_in_terminals(), NOTHING);
}

/// The note takes the keyboard back at each press, which must not cost the press its place in the text.
pub fn click_places_the_caret() {
    let app = App::with_pane(BY_KEY);
    let note = app.note();
    note.fill("abcdefghij");
    app.turn_mark_on();
    expect(&note).to_be_focused();

    // Left of the first letter.
    let area = note.bounding_box();
    app.page.mouse_click(area.x + 4.0, area.middle().1);
    app.page.type_text("X");
    expect(&note).to_have_value("Xabcdefghij");
}
