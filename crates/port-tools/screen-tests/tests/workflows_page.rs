//! The way to the Workflows page. It opens on its list, and a row opens one workflow. The rail brings back the view that was left, and a
//! press on it while the page is there shows the list.
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;

/// Opens the page and waits for its list.
#[track_caller]
pub fn open_workflows_page(page: &Page) {
    let workflows = page.get_by_test_id("workflows-page");
    if !workflows.is_visible() {
        page.get_by_test_id("app-rail-workflows").click();
        expect(&workflows).to_be_visible();
    }
    let list = page.get_by_test_id("workflows-list");
    if !list.is_visible() {
        page.get_by_test_id("workflows-back").click();
    }
    expect(&list).to_be_visible();
}

/// The row of a workflow in the list, by its whole title.
pub fn workflow_row(page: &Page, title: &str) -> Locator {
    let escaped: String = title
        .chars()
        .flat_map(|letter| {
            let is_special = ".*+?^${}()|[]\\".contains(letter);
            is_special.then_some('\\').into_iter().chain([letter])
        })
        .collect();
    let name = page
        .get_by_test_id("workflows-row-name")
        .having_text(pattern(&format!("^{escaped}$"), ""));
    page.get_by_test_id("workflows-row").having(&name)
}

/// Opens the workflow with this title, or the first one of the list. In a wide window the middle of a row has chips that open a board, so
/// it is the name that is clicked.
#[track_caller]
pub fn open_workflow_on_page(page: &Page, title: Option<&str>) {
    open_workflows_page(page);
    let row = match title {
        Some(title) => workflow_row(page, title),
        None => page.get_by_test_id("workflows-row").first(),
    };
    row.get_by_test_id("workflows-row-name").click();
    expect(&page.get_by_test_id("workflows-view")).to_be_visible();
}

/// Shows the page again from the board, with the view it was left on.
#[track_caller]
pub fn restore_workflows_page(page: &Page) {
    page.get_by_test_id("app-rail-workflows").click();
    expect(&page.get_by_test_id("workflows-page")).to_be_visible();
}

/// Goes from the open workflow to another one, through the list.
#[track_caller]
pub fn switch_workflow_on_page(page: &Page, title: &str) {
    page.get_by_test_id("workflows-back").click();
    let row = workflow_row(page, title);
    row.get_by_test_id("workflows-row-name").click();
    expect(&page.get_by_test_id("workflow-name")).to_contain_text(title);
}

/// Goes back to the board.
#[track_caller]
pub fn close_workflows_page(page: &Page) {
    page.get_by_test_id("app-rail-projects").click();
    expect(&page.get_by_test_id("workflows-page")).to_have_count(0);
}
