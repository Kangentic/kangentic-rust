//! The backlog when an agent changes it from outside. Without these an item that an agent made stays out of the open list until the
//! next start, or a change in another project shows up in this one.
use serde_json::Value;

use crate::app::{create_project, launch_page};
use crate::expect::expect;
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Backlog: MCP push event refreshes UI > firing onChangedByAgent for the active project reloads the list",
        active_project,
    ),
    (
        "Backlog: MCP push event refreshes UI > events for non-active projects are ignored",
        other_project,
    ),
]);

/// A new project with its empty backlog open.
#[track_caller]
fn open(project: &str) -> Page {
    set_timeout(30_000);
    let page = launch_page();
    create_project(&page, project);
    page.get_by_test_id("view-toggle-backlog").click();
    expect(&page.locator("text=Backlog is empty")).to_be_visible();
    page
}

/// Puts an item into the list of the core, past the page, as the tool of an agent does.
#[track_caller]
fn write_from_outside(page: &Page, title: &str) {
    page.evaluate_with(
        "(title) => {
          const now = new Date().toISOString();
          window.__mockPreConfigure((state) => {
            state.backlogTasks.push({
              id: 'backlog-pushed-0', title, description: '', priority: 0, labels: [], position: 0,
              assignee: null, due_date: null, item_type: null, external_id: null, external_source: null, external_url: null,
              sync_status: null, external_metadata: null, attachment_count: 0, created_at: now, updated_at: now,
            });
          });
        }",
        title,
    );
}

/// Tells the page that an agent changed the backlog of this project.
#[track_caller]
fn tell(page: &Page, project: &str) {
    page.evaluate_with(
        "(project) => { window.__mockFireBacklogChangedByAgent(project); }",
        project,
    );
}

fn active_project() {
    let page = open("backlog-push-active");
    let active =
        page.evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null");
    assert_ne!(active, Value::Null, "no project is open");

    write_from_outside(&page, "Pushed by MCP");
    // Nobody has told the page yet.
    let pushed = page.locator("text=Pushed by MCP");
    expect(&pushed).not().to_be_visible();

    tell(&page, active.as_str().expect("an id is a text"));
    // The page waits 250 ms for more changes before it loads the list.
    expect(&page.get_by_test_id("backlog-task-row"))
        .timeout(2_000)
        .to_have_count(1);
    expect(&pushed).to_be_visible();
    expect(&page.get_by_test_id("view-toggle-backlog")).to_contain_text("1");
}

fn other_project() {
    let page = open("backlog-push-other-project");
    write_from_outside(&page, "Pushed for other project");
    tell(&page, "00000000-0000-0000-0000-000000000000");

    // Watches the page until well past those 250 ms, and ends early on a row.
    let end: f64 = page.read("() => performance.now() + 600", ());
    page.wait_for_function(
        r#"(end) => performance.now() >= end || document.querySelector('[data-testid="backlog-task-row"]') !== null"#,
        end,
        5_000,
    );
    expect(&page.get_by_test_id("backlog-task-row")).to_have_count(0);
    expect(&page.locator("text=Backlog is empty")).to_be_visible();
}
