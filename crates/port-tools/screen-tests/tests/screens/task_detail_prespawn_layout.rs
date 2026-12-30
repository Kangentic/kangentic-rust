//! While an agent is on its way, the window of its task has only the bar that says so. Without this the bar jumps to the top of an empty
//! window.
use crate::app::{launch_seeded, wait_for_sessions};
use crate::expect::expect;
use crate::locator::Find;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "TaskDetailBody: PreSpawnContextBar pinned to bottom during pre-spawn window > flex-1 spacer precedes prespawn-context-bar when spawnProgress is set but no session exists",
    bar_at_the_bottom,
)]);

const TASK: &str = "task-prespawn-layout";

fn bar_at_the_bottom() {
    let page = launch_seeded(include_str!("seeds/task_detail_prespawn_layout.js"));
    wait_for_sessions(&page);
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .wait_visible(10_000);
    // The moment between the move of a task and the start of its terminal.
    page.evaluate_with(
        "(task) => { window.__zustandStores.session.setState({ spawnProgress: { [task]: 'Initializing...' } }); }",
        TASK,
    );
    let card = page.locator(&format!("[data-task-id=\"{TASK}\"]"));
    card.wait_visible(5_000);
    card.click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(5_000);

    expect(&window.get_by_test_id("prespawn-context-bar")).to_be_visible();
    // The empty space right before the bar is what holds it down.
    expect(&window.locator(r#"div.flex-1 + [data-testid="prespawn-context-bar"]"#)).to_be_visible();

    page.press("Escape");
    window.wait_hidden(3_000);
}
