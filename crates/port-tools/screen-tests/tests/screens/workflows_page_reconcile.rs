//! The Workflows page beside changes that come from elsewhere: a workflow that is deleted while it is open, one that is opened before
//! the list has it, and how long a paused one has run.
use serde_json::Value;

use crate::app::{open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Workflows page reconcile > a workflow deleted under the open view takes the page back to its list",
        deleted_while_open,
    ),
    (
        "Workflows page reconcile > a workflow opened before its row is listed stays open, and stays once the row arrives",
        opened_before_it_is_listed,
    ),
    (
        "Workflows page reconcile > a paused workflow's duration stops at its pause, not at now",
        paused_duration,
    ),
]);

const PROJECT: &str = "workflows-reconcile-proj";

#[track_caller]
fn launch() -> Page {
    let how = Open {
        size: Some((1600, 950)),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/workflows_page_reconcile.js")]);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

fn list(page: &Page) -> Locator {
    page.get_by_test_id("workflows-list")
}

fn view(page: &Page) -> Locator {
    page.get_by_test_id("workflows-view")
}

/// The row of a workflow, by its whole title.
fn row(page: &Page, title: &str) -> Locator {
    let name = page
        .get_by_test_id("workflows-row-name")
        .having_text(pattern(&format!("^{title}$"), ""));
    page.get_by_test_id("workflows-row").having(&name)
}

/// Opens the page on its list.
#[track_caller]
fn open_page(page: &Page) {
    let workflows = page.get_by_test_id("workflows-page");
    if !workflows.is_visible() {
        page.get_by_test_id("app-rail-workflows").click();
        expect(&workflows).to_be_visible();
    }
    // It opens as it was left.
    if !list(page).is_visible() {
        page.get_by_test_id("workflows-back").click();
    }
    expect(&list(page)).to_be_visible();
}

/// The message of the core that a workflow has changed.
#[track_caller]
fn say_changed(page: &Page, workflow: &str) {
    page.evaluate_with(
        "([projectId, workflowId]) => { window.__mockFireWorkflowChanged({ projectId, workflowId }); }",
        [PROJECT, workflow],
    );
}

fn deleted_while_open() {
    let page = launch();
    open_page(&page);
    // The middle of a row can be a project, which opens its board.
    row(&page, "Usage budgets")
        .get_by_test_id("workflows-row-name")
        .click();
    expect(&view(&page)).to_be_visible();
    expect(&view(&page)).to_be_visible();

    page.evaluate_with(
        "async (project) => { await window.electronAPI.workflows.delete(project, 'wf-usage'); }",
        PROJECT,
    );
    say_changed(&page, "wf-usage");

    expect(&list(&page)).to_be_visible();
    expect(&view(&page)).to_have_count(0);
    expect(&row(&page, "Usage budgets")).to_have_count(0);
    expect(&row(&page, "Paused rollout")).to_be_visible();
}

/// A list that was read just before the workflow was made does not have it. The page goes back to its list only for one that it has
/// seen there, so this one stays open.
fn opened_before_it_is_listed() {
    let page = launch();
    open_page(&page);
    let workflow = page.evaluate_with(
        "async (project) => {
          const { workflows } = window.electronAPI;
          const listAll = workflows.listAll.bind(workflows);
          window.__hiddenFromList = [];
          workflows.listAll = async () => {
            const hidden = window.__hiddenFromList;
            const listed = (await listAll()).filter((entry) => !hidden.includes(entry.summary.workflow.id));
            // Only an answer after the open counts, and it is hidden from there on.
            if (hidden.length > 0) document.body.dataset.workflowsListed = 'yes';
            return listed;
          };
          const { id } = await workflows.create(project, null);
          window.__hiddenFromList.push(id);
          window.__zustandStores.workflowsPage.getState().openWorkflow(project, id);
          return id;
        }",
        PROJECT,
    );
    expect(&view(&page)).to_be_visible();
    // A list without the row has to be read and drawn first, or this would look too early.
    say_changed(&page, "any");
    expect(&page.locator("body")).to_have_attribute("data-workflows-listed", "yes");
    settle_frames(&page, 2);
    expect(&view(&page)).to_be_visible();
    expect(&list(&page)).to_have_count(0);

    page.evaluate("() => { window.__hiddenFromList.length = 0; }");
    say_changed(&page, "any");
    let is_listed = || -> Value {
        page.evaluate_with(
            "(id) => window.__zustandStores.workflow.getState().entries
              .some((entry) => entry.summary.workflow.id === id)",
            &workflow,
        )
    };
    poll(is_listed).to_be(true);
    expect(&view(&page)).to_be_visible();
    expect(&list(&page)).to_have_count(0);
}

/// It started five hours ago and was paused two and a half hours later.
fn paused_duration() {
    let page = launch();
    open_page(&page);
    let duration = |title| row(&page, title).get_by_test_id("workflows-row-duration");
    expect(&duration("Paused rollout")).to_have_text("2h 30m");
    expect(&duration("Usage budgets")).to_have_text(pattern("^5h 0m$", ""));
}
