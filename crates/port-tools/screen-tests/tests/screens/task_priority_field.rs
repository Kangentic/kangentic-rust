//! The Priority field of a new task and of a task that is edited. Without this a level can look chosen and be saved as None.
use serde_json::Value;

use crate::app::{create_project, launch_page, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "New Task and Edit Task draw each level with its meter and save the chosen level",
    draws_and_saves,
)]);

const TITLE: &str = "Priority Field Task";

/// The priority that the mock has for the task.
#[track_caller]
fn stored_priority(page: &Page) -> Value {
    page.evaluate_with(
        "async (title) => (await window.electronAPI.tasks.list()).find((task) => task.title === title)?.priority",
        TITLE,
    )
}

/// Opens the list, which has one meter for each level, and takes a level.
#[track_caller]
fn choose(field: &Locator, level: &str, name: &str) {
    field.click();
    // The list lies outside of the dialog.
    let options = field.page().get_by_test_id("task-priority-option");
    expect(&options.get_by_test_id("priority-meter")).to_have_count(5);
    field
        .page()
        .locator(&format!(
            r#"[data-testid="task-priority-option"][data-value="{level}"]"#
        ))
        .click();
    expect(field).to_have_attribute("data-value", level);
    expect(field).to_contain_text(name);
}

fn draws_and_saves() {
    let page = launch_page();
    create_project(&page, &format!("Priority Field {}", run_id()));
    let to_do = page.locator(r#"[data-swimlane-name="To Do"]"#);

    to_do.locator("text=Add task").click();
    let dialog = page.get_by_test_id("new-task-dialog");
    expect(&dialog).to_be_visible();
    dialog
        .locator(r#"input[placeholder="Task title"]"#)
        .fill(TITLE);
    let field = dialog.get_by_test_id("task-priority");
    expect(&field).to_have_attribute("data-value", "0");
    choose(&field, "2", "Medium");
    dialog
        .locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    expect(&dialog).timeout(8_000).to_be_hidden();
    poll(|| stored_priority(&page)).to_be(2);

    // The form of the task shows what was saved, and saves another level.
    to_do.locator(&format!("text={TITLE}")).first().click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(5_000);
    let field = window.get_by_test_id("task-priority");
    expect(&field).to_have_attribute("data-value", "2");
    expect(&field).to_contain_text("Medium");
    choose(&field, "4", "Urgent");
    page.press("Control+S");
    expect(&window).timeout(8_000).to_be_hidden();
    poll(|| stored_priority(&page)).to_be(4);
}
