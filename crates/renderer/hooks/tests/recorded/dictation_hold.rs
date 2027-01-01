//! What a press of the shortcut for dictation does, and how a hold ends.

use kangentic_port_fixtures::{Case, load};
use kangentic_ui_hooks::dictation::dictation_hold::{
    PressState, decide_press, hold_end_from_pointer,
};
use kangentic_ui_utils_board::input::keybindings::PointerInput;
use serde_json::{Value, json};

use crate::check;

fn pointer(case: &Case) -> PointerInput {
    let event: Value = case.argument(0);
    PointerInput {
        kind: serde_json::from_value(event["type"].clone()).unwrap(),
        button: serde_json::from_value(event["button"].clone()).unwrap(),
        buttons: serde_json::from_value(event["buttons"].clone()).unwrap(),
        is_mouse: event["pointerType"] == "mouse",
    }
}

#[test]
fn presses_and_the_end_of_a_hold() {
    // The rest of each answer belongs to `ui-utils-board`, which tests it.
    for case in load(env!("CARGO_MANIFEST_DIR"), "pointer-combos") {
        let (event, combo): (_, String) = (pointer(&case), case.argument(1));
        let mut answer = case.returned().unwrap();
        answer["holdEnd"] = json!(hold_end_from_pointer(&event, &combo));
        case.assert_returns(&answer);
    }
    check("decide-press", |case| {
        decide_press(case.argument::<PressState>(0))
    });
}
