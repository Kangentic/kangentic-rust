//! The whole task window, used the way a person does, against what the original did.
//!
//! `fixtures/record/whole-window.tsx` says what the steps do. The page, the core and the app of a scene are those
//! `ui-task-detail` tests its parts with.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod changes;
#[path = "../../../ui-task-detail/tests/recorded/drawn.rs"]
mod drawn;
mod keyboard;
#[path = "../../../ui-task-detail/tests/recorded/play.rs"]
#[allow(dead_code, reason = "it plays hooks too")]
mod play;
#[path = "../../../ui-task-detail/tests/shared/mod.rs"]
mod shared;
#[path = "../../../ui-task-detail/tests/recorded/stage.rs"]
mod stage;
mod views;
mod window;

use play::check_drawn;
use window::WHOLE;

#[test]
fn what_each_state_shows() {
    check_drawn("window-faces", WHOLE);
}

#[test]
fn how_the_form_is_used() {
    check_drawn("window-forms", WHOLE);
}

#[test]
fn how_it_closes() {
    check_drawn("window-leaving", WHOLE);
}

#[test]
fn what_the_panels_do() {
    check_drawn("window-panels", WHOLE);
}

#[test]
fn how_the_task_and_the_window_move() {
    check_drawn("window-moves", WHOLE);
}
