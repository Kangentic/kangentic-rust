//! What the tests do with a project, its columns and its tasks.
use serde_json::{Value, json};

use crate::folders::Project;
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::program::App;

/// Waits until the columns can be seen.
#[track_caller]
pub fn wait_for_board(page: &Page) {
    page.locator("[data-swimlane-name=\"To Do\"]")
        .wait_visible(15_000);
    page.locator("[data-swimlane-name=\"Planning\"]")
        .wait_visible(5_000);
}

/// Opens a project that the program has not seen, and shows its board.
#[track_caller]
pub fn create_project(app: &App, project: &Project) {
    let page = app.page();
    app.open_by_path(project.path());
    page.reload();
    dismiss_onboarding(&page);
    wait_for_board(&page);
}

/// Closes the first steps, which open with the first project of a data folder and lie over the board. They come within a second or not at
/// all, so nobody waits longer for them.
#[track_caller]
pub fn dismiss_onboarding(page: &Page) {
    let steps = page.locator("[data-testid=\"onboarding-checklist\"]");
    if steps.comes_to_be("visible", 1_500) {
        page.locator("[data-testid=\"onboarding-skip\"]").click();
        steps.wait_hidden(5_000);
    }
}

/// Makes a task in To Do as a user does.
#[track_caller]
pub fn create_task(page: &Page, title: &str, description: &str) {
    page.locator("[data-swimlane-name=\"To Do\"]")
        .locator("text=Add task")
        .click();
    page.locator("input[placeholder=\"Task title\"]")
        .fill(title);
    if !description.is_empty() {
        page.locator("[data-testid=\"task-description\"]")
            .fill(description);
    }
    page.get_by_role(&Role::exactly("button", "Create")).click();
    // Its backdrop would take the next click.
    page.get_by_role(&Role::exactly("heading", "New Task"))
        .wait_detached(3_000);
}

/// The id of the task with this title.
#[track_caller]
pub fn task_id(page: &Page, title: &str) -> String {
    let id: Option<String> = page.read(
        "async (title) => (await window.electronAPI.tasks.list()).find((task) => task.title === title)?.id ?? null",
        title,
    );
    id.unwrap_or_else(|| panic!("no task has the title {title}"))
}

/// The id of the column with this name.
#[track_caller]
pub fn column_id(page: &Page, name: &str) -> String {
    let id: Option<String> = page.read(
        "async (name) => (await window.electronAPI.swimlanes.list()).find((lane) => lane.name === name)?.id ?? null",
        name,
    );
    id.unwrap_or_else(|| panic!("no column has the name {name}"))
}

/// Moves a task to the top of a column, without the mouse.
#[track_caller]
pub fn move_task(page: &Page, task: &str, column: &str) {
    page.evaluate_with(
        "(move) => window.electronAPI.tasks.move(move)",
        json!({ "taskId": task, "targetSwimlaneId": column, "targetPosition": 0 }),
    );
}

/// The id of the project that is open.
#[track_caller]
pub fn project_id(page: &Page) -> String {
    let id: Option<String> = page.read(
        "async () => (await window.electronAPI.projects.getCurrent())?.id ?? null",
        Value::Null,
    );
    id.expect("a project that is open")
}
