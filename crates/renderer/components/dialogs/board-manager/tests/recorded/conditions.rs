//! `ConditionList.tsx`, and `applyConditionLines` of `EditAutomationDialog.tsx`

use kangentic_shared_types::AutomationTrigger;
use kangentic_ui_board_manager::automation::automation_drafts::AutomationDraft;
use kangentic_ui_board_manager::automation::condition_list::{
    ConditionLines, addable_condition_kinds, condition_kind_unavailable,
};
use kangentic_ui_board_manager::automation::edit_automation_dialog::apply_condition_lines;

use crate::load;

#[test]
fn a_row_has_its_lines() {
    for case in load("condition-lines") {
        case.assert_returns(&ConditionLines::of_draft(
            &case.argument::<AutomationDraft>(0),
        ));
    }
}

#[test]
fn the_lines_make_a_filter() {
    for case in load("condition-filter") {
        case.assert_returns(&case.argument::<ConditionLines>(0).filter(case.argument(1)));
    }
}

#[test]
fn the_lines_make_the_row() {
    for case in load("condition-applied") {
        let (draft, lines): (AutomationDraft, ConditionLines) =
            (case.argument(0), case.argument(1));
        case.assert_returns(&apply_condition_lines(&draft, &lines, case.argument(2)));
    }
}

#[test]
fn the_menu_has_what_can_be_added() {
    for case in load("condition-addable") {
        let (lines, trigger): (ConditionLines, AutomationTrigger) =
            (case.argument(0), case.argument(1));
        let excluded: Vec<_> = case.argument(3);
        let kinds = addable_condition_kinds(&lines.entries, trigger, case.argument(2), &excluded);
        case.assert_returns(&kinds);
    }
}

#[test]
fn a_text_line_needs_a_turn_end() {
    for case in load("condition-unavailable") {
        let reason = condition_kind_unavailable(case.argument(0), case.argument(1));
        case.assert_returns(&reason.map(|reason| reason.show()));
    }
}
