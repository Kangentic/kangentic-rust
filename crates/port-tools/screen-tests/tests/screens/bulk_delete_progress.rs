//! The count that the core reports while it deletes many finished tasks. Without this a long delete looks like an app that hangs.
use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Bulk delete - progress UI + partial-failure semantics > progress indicator appears during bulk delete and all tasks are removed",
    counts_and_ends,
)]);

fn counts_and_ends() {
    let page = launch_seeded(include_str!("seeds/bulk_delete_progress.js"));
    page.locator(r#"[data-swimlane-name="Done"]"#)
        .wait_visible(15_000);
    page.get_by_test_id("view-all-completed").click();
    page.get_by_test_id("completed-tasks-dialog")
        .wait_visible(5_000);
    let rows = page.get_by_test_id("completed-task-row");
    poll(|| rows.count()).to_be(10_usize);

    page.get_by_test_id("select-all-checkbox").check();
    page.get_by_test_id("bulk-delete-btn").click();

    let progress = page.get_by_test_id("bulk-delete-progress");
    expect(&progress).to_contain_text("Deleting 3 of 10");
    expect(&rows).to_have_count(0);

    page.evaluate("() => window.__finishDelete()");
    expect(&progress).to_have_count(0);
    expect(&rows).to_have_count(0);
}
