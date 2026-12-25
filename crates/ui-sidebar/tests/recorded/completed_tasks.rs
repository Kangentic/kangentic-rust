//! `StaleTaskWarning.tsx` and `tooltip.ts` of the list of completed tasks.

use dioxus::prelude::*;
use kangentic_shared_types::SessionSummary;
use kangentic_ui_sidebar::completed_tasks::stale_task_warning::StaleTaskWarning;
use kangentic_ui_sidebar::completed_tasks::tooltip::build_tools_tooltip;

use crate::drawn::drawn;
use crate::load;

/// When the recording was made: 2026-11-02T09:10:00Z.
const RECORDED_AT: f64 = 1_793_610_600_000.0;

#[test]
fn the_tools_a_task_used_most_come_first() {
    for case in load("tools-tooltip") {
        case.assert_returns(&build_tools_tooltip(&case.argument::<SessionSummary>(0)));
    }
}

#[test]
fn a_dot_says_that_a_conversation_may_be_gone() {
    for case in load("stale-task-warning") {
        let archived_at: String = case.argument(0);
        let html = dioxus_ssr::render_element(rsx! {
            StaleTaskWarning { archived_at, now: RECORDED_AT }
        });
        case.assert_returns(&drawn(&html));
    }
}
