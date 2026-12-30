//! The files of a task in its detail. They are chips, and only the form for editing can take one away.
use serde_json::json;

use crate::app::{create_project, launch_page, run_id};
use crate::board::create_task;
use crate::expect::expect;
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Task detail attachment chips > entering edit mode surfaces a remove control, and clicking it removes the chip",
    chip,
)]);

/// Saves a file for the task with this title and opens the task to be read. A click on its card would open the form, and in To Do every
/// way does, so it first moves to Planning. This move goes to the mock directly, so that nothing waits for an agent.
#[track_caller]
fn open_with_file(page: &Page, title: &str, file: &str) {
    page.evaluate_with(
        "async ({ title, file }) => {
          const { attachments, swimlanes, tasks } = window.electronAPI;
          const task = (await tasks.list()).find((one) => one.title === title);
          await attachments.add({ task_id: task.id, filename: file, data: 'aGVsbG8=', media_type: 'text/plain' });
          const planning = (await swimlanes.list()).find((lane) => lane.name === 'Planning');
          await tasks.move({ taskId: task.id, targetSwimlaneId: planning.id, targetPosition: 0 });
          await window.__zustandStores.board.getState().loadBoard();
          window.__zustandStores.session.getState().setDetailTaskId(task.id);
        }",
        json!({ "title": title, "file": file }),
    );
}

fn chip() {
    let page = launch_page();
    create_project(&page, &format!("Task Detail Attachments Test {}", run_id()));
    create_task(&page, "Edit Attachment Task", "");
    open_with_file(&page, "Edit Attachment Task", "plan.txt");
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    let chip = dialog.get_by_test_id("attachment-chip");
    let remove = chip.get_by_test_id("attachment-remove");
    expect(&chip).to_be_visible();
    expect(&chip).to_contain_text("plan.txt");
    expect(&remove).to_have_count(0);

    dialog.locator(r#"[aria-label="Actions"]"#).click();
    page.get_by_role(&Role::exactly("button", "Edit")).click();
    expect(&chip).to_be_visible();
    expect(&remove).to_be_visible();
    remove.click();
    expect(&chip).to_have_count(0);

    // The file is gone at once and not with the form. Cancel goes back to reading, and does not close the window.
    page.locator(r#"button:has-text("Cancel")"#).click();
    dialog.get_by_test_id("task-detail-close").click();
    expect(&dialog).not().to_be_visible();
}
