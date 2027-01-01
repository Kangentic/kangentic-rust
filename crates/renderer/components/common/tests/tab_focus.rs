//! Whether the focus came from Tab, which is when a tip opens for it.

use std::rc::Rc;

use kangentic_ui_common::tab_focus::focus_origin::TabFocus;
use kangentic_ui_utils_text::page::Timers;
use serde_json::Value;

use crate::cases;
use crate::page::{FakeTimers, number, step_name, text};

#[test]
fn knows_that_tab_moved_the_focus() {
    for case in cases("tab-focus") {
        let timers = FakeTimers::new();
        let focus = TabFocus::new(Rc::clone(&timers) as Rc<dyn Timers>);
        let steps: Vec<Value> = case.argument(0);
        let run = |step: &Value| {
            match step_name(step) {
                "key" => focus.key_down(text(&step[1])),
                "pointer" => focus.pointer_down(),
                _ => timers.advance(number(&step[1])),
            }
            focus.focus_came_from_tab()
        };
        case.assert_returns(&steps.iter().map(run).collect::<Vec<_>>());
    }
}
