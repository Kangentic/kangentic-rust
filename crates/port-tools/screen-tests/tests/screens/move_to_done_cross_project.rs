//! A move to Done that fails says so, and never says that the task is done.
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, PROJECT, TASK};
use crate::runner::File;

use super::move_to_done_confirm::dragging::{board_says, lane, one_card, start_completion};

pub const FILE: File = File::free(&[(
    "cross-project Done-drop race > a failed move fires no false \"Task completed\" success",
    failed_move,
)]);

fn failed_move() {
    let page = OneAgent {
        after: "window.__mockPreConfigure((state) => {
          state.projects.push({ ...state.projects[0], id: 'project-two', name: 'Other app', path: '/mock/other-app' });
        });"
        .to_owned(),
        ..one_card(serde_json::Value::Null)
    }
    .launch();
    lane(&page, "Done").wait_visible(15_000);
    page.evaluate("() => { window.__mockTaskMoveThrow = 'simulated move failure'; }");
    start_completion(&page, TASK, Some(PROJECT));
    page.evaluate("() => { void window.__zustandStores.board.getState().finalizeCompletion(); }");
    poll(|| board_says(&page, "state.completingTaskIds.size === 0"))
        .timeout(8_000)
        .to_be(true);

    assert_eq!(board_says(&page, "state.recentlyArchivedId === null"), true);
    let failure = page
        .get_by_test_id("toast")
        .having_text("Couldn't move task");
    expect(&failure).timeout(5_000).to_be_visible();
    expect(&failure.get_by_test_id("toast-body")).to_have_text("Simulated move failure.");
    // The board decides on both toasts in one go, so the other one would be there by now.
    assert_eq!(toast_count_right_now(&page, "Task completed"), 0);
}
