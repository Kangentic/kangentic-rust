//! To list the agents, the core looks for each of them on the computer. Without these the Column Manager does that slow search every
//! time it opens, or never, and then has no agents to choose from.
use crate::app::{create_project, launch_page};
use crate::expect::poll;
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "BoardManagerDialog - agents.list() load gate > does not re-call agents.list() when store already holds agentList",
        full_store,
    ),
    (
        "BoardManagerDialog - agents.list() load gate > calls agents.list() when store is empty on BoardManagerDialog open",
        empty_store,
    ),
]);

/// A board whose start has loaded the agents.
#[track_caller]
fn open_with_agents(project: &str) -> Page {
    let page = launch_page();
    create_project(&page, project);
    poll(|| {
        page.read::<usize>(
            "() => window.__zustandStores?.config?.getState().agentList.length ?? 0",
            (),
        )
    })
    .timeout(10_000)
    .pauses(&[200, 200, 200, 500])
    .until(|count| *count > 0);
    page
}

/// Counts from now on how often the page asks for the agents.
#[track_caller]
fn count_calls(page: &Page) {
    page.evaluate(
        "() => {
          window.__agentListCallCount = 0;
          const { agents } = window.electronAPI;
          const original = agents.list.bind(agents);
          agents.list = async (forceRefresh) => {
            window.__agentListCallCount += 1;
            return original(forceRefresh);
          };
        }",
    );
}

#[track_caller]
fn calls(page: &Page) -> usize {
    page.read("() => window.__agentListCallCount", ())
}

#[track_caller]
fn open_manager(page: &Page) {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Code Review")
        .click();
    page.get_by_test_id("board-manager-dialog")
        .wait_visible(3_000);
}

#[track_caller]
fn close_manager(page: &Page) {
    let dialog = page.get_by_test_id("board-manager-dialog");
    dialog.get_by_role(&Role::named("button", "Cancel")).click();
    // It asks first if it takes something for a change.
    let discard = page.locator("button").having_text("Discard");
    if discard.is_visible() {
        discard.click();
    }
    dialog.wait_detached(2_000);
}

fn full_store() {
    let page = open_with_agents("board-manager-gate-populated");
    count_calls(&page);
    open_manager(&page);
    // The tabs are there once the window has decided whether to ask.
    page.get_by_test_id("board-manager-tab")
        .first()
        .wait_visible(3_000);
    poll(|| calls(&page))
        .timeout(1_000)
        .pauses(&[200])
        .to_be(0_usize);
    close_manager(&page);
}

fn empty_store() {
    let page = open_with_agents("board-manager-gate-empty");
    page.evaluate("() => { window.__zustandStores?.config?.setState({ agentList: [] }); }");
    count_calls(&page);
    open_manager(&page);
    poll(|| calls(&page))
        .pauses(&[200, 200, 500])
        .until(|count| *count >= 1);
    close_manager(&page);
}
