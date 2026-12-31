//! What the tests do with a project, its columns and its tasks.
use std::time::Duration;

use serde_json::{Value, json};

use crate::expect::poll;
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

/// Opens a project by its folder and shows its board, whether the program knows it or not.
#[track_caller]
pub fn create_project(app: &App, project: &Project) {
    let page = app.page();
    app.open_by_path(project.path());
    page.reload();
    dismiss_onboarding(&page);
    wait_for_board(&page);
}

/// Opens another project by its row in the sidebar.
#[track_caller]
pub fn switch_project(page: &Page, project: &str) {
    page.get_by_test_id(&format!("project-row-{project}"))
        .click();
    poll(|| project_id(page)).timeout(15_000).to_be(project);
    wait_for_board(page);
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

/// The id of the column where tasks end, whatever it is called.
#[track_caller]
pub fn done_column(page: &Page) -> String {
    let id: Option<String> = page.read(
        "async () => (await window.electronAPI.swimlanes.list()).find((lane) => lane.role === 'done')?.id ?? null",
        Value::Null,
    );
    id.expect("a column where tasks end")
}

/// The column a task is in.
#[track_caller]
pub fn column_of(page: &Page, task: &str) -> Option<String> {
    page.read(
        "async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.swimlane_id ?? null",
        task,
    )
}

/// The session that a task's card belongs to.
#[track_caller]
pub fn session_on_card(page: &Page, task: &str) -> Option<String> {
    page.read(
        "async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.session_id ?? null",
        task,
    )
}

/// Whether Done has put a task away.
#[track_caller]
pub fn is_archived(page: &Page, task: &str) -> bool {
    page.read(
        "async (id) => (await window.electronAPI.tasks.listArchived()).some((task) => task.id === id)",
        task,
    )
}

/// Brings a task back from Done to this column.
#[track_caller]
pub fn unarchive(page: &Page, task: &str, column: &str) {
    page.evaluate_with(
        "(move) => window.electronAPI.tasks.unarchive(move)",
        json!({ "id": task, "targetSwimlaneId": column }),
    );
}

/// Gives the tasks of the open project to this agent, and shows its board again.
#[track_caller]
pub fn set_default_agent(page: &Page, agent: &str) {
    page.evaluate_with(
        "async (agent) => {
          const project = await window.electronAPI.projects.getCurrent();
          if (project?.id) await window.electronAPI.projects.setDefaultAgent(project.id, agent);
        }",
        agent,
    );
    page.reload();
    wait_for_board(page);
}

/// Moves a task to the top of a column, without the mouse.
#[track_caller]
pub fn move_task(page: &Page, task: &str, column: &str) {
    page.evaluate_with(
        "(move) => window.electronAPI.tasks.move(move)",
        json!({ "taskId": task, "targetSwimlaneId": column, "targetPosition": 0 }),
    );
}

/// Moves a task to another column with the mouse.
#[track_caller]
pub fn drag_task(page: &Page, title: &str, column: &str) {
    let card = page
        .locator("[data-testid=\"swimlane\"]")
        .locator(&format!("text={title}"))
        .first();
    card.wait_visible(5_000);
    let target = page.locator(&format!("[data-swimlane-name=\"{column}\"]"));
    target.wait_visible(5_000);
    target
        .evaluate("(column) => column.scrollIntoView({ inline: 'nearest', behavior: 'instant' })");
    // The board may still roll, and a card starts to move only when the mouse has gone a little way.
    let pause = |milliseconds| std::thread::sleep(Duration::from_millis(milliseconds));
    pause(100);
    let (from, to) = (card.bounding_box(), target.bounding_box());
    let (x, y) = (from.x + from.width / 2.0, from.y + from.height / 2.0);
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 10.0, y, 3);
    pause(100);
    page.mouse_move_in(to.x + to.width / 2.0, to.y + 80.0, 15);
    pause(200);
    page.mouse_up();
    pause(500);
}

/// Runs a saved prompt, as a user picks it in the menu of the board.
#[track_caller]
pub fn pick_prompt(page: &Page, prompt: &str) {
    page.get_by_test_id("board-prompts-picker").click();
    page.get_by_test_id(&format!("board-prompt-option-{prompt}"))
        .click();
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
