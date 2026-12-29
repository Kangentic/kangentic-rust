//! Between board and backlog a button of one view must not become a button of the other, because its colors would then fade from one
//! to the other.
//!
//! A button is marked before the switch. If the mark is on the button of the other view, the page has used the same element again.
//! A look at running animations would not do: one that is over looks like one that never was.
use crate::app::{create_project, launch_page, run_id};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "View toggle: no cross-fade across Board/Backlog switch > actions slot: switching Board -> Backlog mounts a fresh New Task button",
        new_task,
    ),
    (
        "View toggle: no cross-fade across Board/Backlog switch > actions slot: switching Backlog -> Board mounts a fresh Column Manager button",
        column_manager,
    ),
    (
        "View toggle: no cross-fade across Board/Backlog switch > filter slot: switching Board -> Backlog mounts a fresh Filter button",
        filter,
    ),
]);

#[track_caller]
fn project_page() -> Page {
    let page = launch_page();
    create_project(&page, &format!("view-toggle-{}", run_id()));
    page
}

/// Chooses a view, and waits for one of its buttons.
#[track_caller]
fn switch_to(page: &Page, view: &str, button: &str) {
    page.get_by_test_id(view).click();
    page.get_by_test_id(button).wait_visible(15_000);
}

#[track_caller]
fn mark(page: &Page, button: &str) {
    page.get_by_test_id(button)
        .evaluate("(element) => { element.dataset.identityProbe = '1'; }");
}

#[track_caller]
fn expect_new(page: &Page, button: &str) {
    assert_eq!(
        page.get_by_test_id(button)
            .get_attribute("data-identity-probe"),
        None
    );
}

fn new_task() {
    let page = project_page();
    mark(&page, "column-manager-button");
    switch_to(&page, "view-toggle-backlog", "new-backlog-task-btn");
    expect_new(&page, "new-backlog-task-btn");
}

fn column_manager() {
    let page = project_page();
    switch_to(&page, "view-toggle-backlog", "new-backlog-task-btn");
    mark(&page, "new-backlog-task-btn");
    switch_to(&page, "view-toggle-board", "column-manager-button");
    expect_new(&page, "column-manager-button");
}

fn filter() {
    let page = project_page();
    mark(&page, "board-filter-btn");
    switch_to(&page, "view-toggle-backlog", "backlog-filter-btn");
    expect_new(&page, "backlog-filter-btn");
}
