//! Where a menu opens that has to stay in the window.

use kangentic_ui_common::overlays::context_menu_placement::place_context_menu;

use crate::cases;

#[test]
fn a_menu_stays_in_the_window() {
    for case in cases("context-menu-placement") {
        let placement = place_context_menu(case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&placement);
    }
}
