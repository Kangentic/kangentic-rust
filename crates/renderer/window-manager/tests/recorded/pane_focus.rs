//! The mark on a part of a window that a press gives no keyboard to the terminal from.

use kangentic_ui_window_manager::components::pane_focus::KEEPS_PANE_FOCUS_ATTRIBUTE;

use super::cases;

#[test]
fn marks_a_part_as_the_original_does() {
    for case in cases("pane-focus") {
        case.assert_returns(&KEEPS_PANE_FOCUS_ATTRIBUTE);
    }
}
