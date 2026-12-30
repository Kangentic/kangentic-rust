//! The window of a task closes as soon as its task is in Done. Without this it would stay over the board and say that the task is no
//! longer there.
use serde_json::json;

use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, PROJECT, TASK};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "useWindowAutoCloseOnDone bridge > window closes immediately when its task moves to Done - no placeholder shown",
    closes_with_its_task,
)]);

fn closes_with_its_task() {
    // With an agent that runs, the window opens on its terminal. One that is opened from the list of completed tasks stays open.
    let page = OneAgent {
        lane: Some("Executing"),
        task: json!({ "title": "Auto-Close Window Task" }),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .locator("text=Auto-Close Window Task")
        .first()
        .click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(5_000);
    expect(&window).to_be_visible();
    expect(&page.get_by_test_id("window-overlay")).to_be_visible();

    page.evaluate_with(
        "async ({ project, task }) => {
          const lanes = await window.electronAPI.swimlanes.list();
          const done = lanes.find((lane) => lane.role === 'done');
          await window.electronAPI.tasks.move({ taskId: task, targetSwimlaneId: done.id, targetPosition: 0 }, project);
          await window.__zustandStores.board.getState().loadBoard();
        }",
        json!({ "project": PROJECT, "task": TASK }),
    );
    poll(|| window.is_visible())
        .timeout(3_000)
        .pauses(&[100, 200, 300])
        .to_be(false);
    expect(&page.locator("text=This task is no longer available.")).to_have_count(0);
}
