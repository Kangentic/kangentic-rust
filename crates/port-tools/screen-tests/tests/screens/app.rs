//! The first steps in the app. Without these a user cannot open a project, make, change, move or delete a task, add a column, or
//! delete and sort projects, and the buttons of the window do nothing.
use serde_json::{Value, json};

use crate::app::{
    create_project, dismiss_onboarding_checklist, launch_page, settle_frames, wait_for_board,
};
use crate::board::create_task;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    ("App Launch > window opens with correct title", window_title),
    (
        "App Launch > shows welcome screen on start (no projects)",
        welcome_screen,
    ),
    (
        "App Launch > title bar displays Kangentic branding",
        branding,
    ),
    ("App Launch > status bar exists", status_bar),
    ("App Launch > minimize button calls electronAPI", minimize),
    ("App Launch > maximize button calls electronAPI", maximize),
    ("App Launch > close button calls electronAPI", close),
    ("Project Management > can create a new project", new_project),
    (
        "Project Management > default swimlanes are created",
        default_columns,
    ),
    (
        "Project Management > project appears in sidebar",
        project_in_sidebar,
    ),
    (
        "Project Management > status bar shows session and task counts after project open",
        counts_in_status_bar,
    ),
    ("Task CRUD > can create a task in To Do", first_task),
    ("Task CRUD > can open task detail dialog", open_task),
    ("Task CRUD > can edit task title and description", edit_task),
    ("Task CRUD > can move a task to another column", move_task),
    ("Task CRUD > can delete a task", delete_task),
    (
        "Task CRUD > edit mode footer shows Delete for backlog task",
        footer_buttons,
    ),
    (
        "Column Management > clicking column header opens board manager dialog with that tab active",
        column_header,
    ),
    (
        "Column Management > can add a new custom column",
        add_column,
    ),
    (
        "Session & Column Details > task detail dialog shows no session state",
        no_session_state,
    ),
    (
        "Session & Column Details > session count starts at 0",
        no_agents,
    ),
    (
        "Session & Column Details > system columns cannot be deleted via UI",
        system_column,
    ),
    (
        "Session & Column Details > tasks in To Do have no branch info",
        no_branch,
    ),
    (
        "Worktree Title Bar > no worktree badge for normal project path",
        no_worktree_badge,
    ),
    (
        "Worktree Title Bar > worktree badge appears for worktree project path",
        worktree_badge,
    ),
    (
        "Project Deletion > deleting active project clears board and removes from sidebar",
        delete_project,
    ),
    (
        "Project Deletion > new project after deletion loads clean state (no cross-project bleed)",
        project_after_deletion,
    ),
    (
        "Project Deletion > cancel delete preserves project and board",
        cancel_delete,
    ),
    (
        "Project Reorder > new project appears at top of sidebar (position 0)",
        newest_on_top,
    ),
    (
        "Project Reorder > order persists after re-fetch via loadProjects",
        order_after_reload,
    ),
    (
        "Project Reorder > drag project down reorders sidebar",
        drag_project,
    ),
    (
        "Project Reorder > drag reorder persists to backend",
        drag_is_stored,
    ),
]);

const PROJECT: &str = "UI Test";
const TASK: &str = "Test Task Alpha";
/// Tasks of a project that gets deleted.
const LEFTOVERS: [&str; 2] = ["Leftover One", "Leftover Two"];

/// Makes a project and waits until it is the open one. The board of the project before it looks the same, so the board alone does
/// not tell.
#[track_caller]
fn add_project(page: &Page, name: &str) {
    create_project(page, name);
    page.locator(&format!(
        "[role=\"button\"][data-active=\"true\"]:has-text(\"{name}\")"
    ))
    .wait_visible(5_000);
}

/// A page of its own with an empty board.
#[track_caller]
fn open_board() -> Page {
    let page = launch_page();
    add_project(&page, PROJECT);
    page
}

/// The same with one task in To Do.
#[track_caller]
fn open_board_with(task: &str) -> Page {
    let page = open_board();
    create_task(&page, task, "");
    page
}

fn column(page: &Page, name: &str) -> Locator {
    page.locator(&format!("[data-swimlane-name=\"{name}\"]"))
}

/// The card on the board, and nothing with that text in a dialog.
fn card(page: &Page, title: &str) -> Locator {
    page.locator(r#"[data-testid="swimlane"]"#)
        .locator(&format!("text={title}"))
        .first()
}

fn project(page: &Page, name: &str) -> Locator {
    page.locator(&format!("[role=\"button\"]:has-text(\"{name}\")"))
}

fn board_manager(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-dialog")
}

/// Opens the window of a task. One in To Do opens ready to edit.
#[track_caller]
fn open_card(page: &Page, title: &str) -> Locator {
    card(page, title).click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(5_000);
    window
}

#[track_caller]
fn close_by_escape(page: &Page, window: &Locator) {
    page.press("Escape");
    window.wait_hidden(3_000);
}

/// Deletes a task from its window, and answers the question that comes over the whole page.
#[track_caller]
fn delete_in_window(page: &Page, title: &str) {
    let window = open_card(page, title);
    window.locator(r#"button:has-text("Delete")"#).click();
    let question = page.locator(".fixed.inset-0");
    question
        .locator("text=This action cannot be undone.")
        .wait_visible(3_000);
    question.locator(r#"button:has-text("Delete")"#).click();
}

/// Presses a button of the window, and sees that the page asked the program for it.
#[track_caller]
fn expect_window_call(button: &str, method: &str) {
    let page = shared(launch_page);
    page.evaluate_with(
        "(method) => {
          window.__windowCalled = false;
          window.electronAPI.window[method] = () => { window.__windowCalled = true; };
        }",
        method,
    );
    page.locator(&format!("button[aria-label=\"{button}\"]"))
        .click();
    let called = page.evaluate("() => window.__windowCalled");
    assert_eq!(called, true, "{button} did not ask for {method}");
}

fn window_title() {
    let page = shared(launch_page);
    assert_eq!(page.evaluate("() => document.title"), "Kangentic");
}

fn welcome_screen() {
    let page = shared(launch_page);
    expect(&page.get_by_test_id("welcome-open-project")).to_be_visible();
}

fn branding() {
    let page = shared(launch_page);
    expect(&page.locator(r#".font-semibold:has-text("Kangentic")"#)).to_be_visible();
    // The page of these tests is one for developers. An installed app has no such badge.
    expect(&page.get_by_test_id("titlebar-dev-badge")).to_have_text("(dev)");
}

fn status_bar() {
    let page = shared(launch_page);
    expect(&page.locator(".h-9.bg-surface.border-t")).to_be_visible();
}

fn minimize() {
    expect_window_call("Minimize", "minimize");
}

fn maximize() {
    expect_window_call("Maximize", "maximize");
}

fn close() {
    expect_window_call("Close", "close");
}

fn new_project() {
    let page = launch_page();
    create_project(&page, PROJECT);
    expect(&column(&page, "To Do")).to_be_visible();
}

fn default_columns() {
    let page = open_board();
    expect(&column(&page, "To Do")).to_be_visible();
    expect(&column(&page, "Planning")).to_be_visible();
    expect(&column(&page, "Executing")).to_be_visible();
    expect(&column(&page, "Code Review")).to_be_visible();
    expect(&column(&page, "Testing")).to_be_visible();
    expect(&column(&page, "Merge")).to_be_visible();
    expect(&column(&page, "Done")).to_be_visible();
}

fn project_in_sidebar() {
    let page = launch_page();
    create_project(&page, PROJECT);
    expect(&project(&page, PROJECT).first()).to_be_visible();
}

fn counts_in_status_bar() {
    let page = open_board();
    expect(&page.get_by_test_id("session-count")).to_be_visible();
    expect(&page.get_by_test_id("task-count")).to_be_visible();
}

fn first_task() {
    let page = open_board();
    create_task(&page, TASK, "Description for alpha task");
    expect(&card(&page, TASK)).timeout(3_000).to_be_visible();
}

fn open_task() {
    let page = open_board_with(TASK);
    let window = open_card(&page, TASK);
    let title = window.locator(r#"input[placeholder="Task title"]"#);
    expect(&title).to_be_visible();
    expect(&title).to_have_value(TASK);
    close_by_escape(&page, &window);
}

fn edit_task() {
    let page = open_board_with(TASK);
    let window = open_card(&page, TASK);
    window
        .locator(r#"input[placeholder="Task title"]"#)
        .fill("Updated Task Alpha");
    page.locator(r#"button:has-text("Save")"#).click();
    // Without an agent, saving closes the window.
    window.wait_hidden(5_000);
    expect(&card(&page, "Updated Task Alpha"))
        .timeout(3_000)
        .to_be_visible();
}

fn move_task() {
    let page = open_board_with(TASK);
    create_task(&page, "Test Task Beta", "");
    let planning = column(&page, "Planning");
    planning.wait_visible(5_000);
    planning.evaluate(
        "(element) => element.scrollIntoView({ inline: 'nearest', behavior: 'instant' })",
    );
    let (x, y) = card(&page, "Test Task Beta").bounding_box().middle();
    let target = planning.bounding_box();

    page.mouse_move(x, y);
    page.mouse_down();
    // A drag begins after 5 pixels.
    page.mouse_move_in(x + 10.0, y, 3);
    let dragged = page.locator(".drag-overlay").having_text("Test Task Beta");
    expect(&dragged).timeout(2_000).to_be_visible();
    page.mouse_move_in(target.middle().0, target.y + 80.0, 30);
    // The column opens a gap once it knows that the card is over it.
    planning
        .locator("[data-drop-slot][data-visible]")
        .wait_attached(2_000);
    page.mouse_up();
    // The card has to land. How long its picture takes to go is no matter here.
    let _ = dragged.comes_to_be("detached", 2_000);

    expect(&planning.locator("text=Test Task Beta").first()).to_be_visible();
    expect(&column(&page, "To Do").locator("text=Test Task Beta"))
        .not()
        .timeout(3_000)
        .to_be_visible();
}

fn delete_task() {
    let page = open_board();
    create_task(&page, "Task To Delete", "");
    expect(&card(&page, "Task To Delete"))
        .timeout(3_000)
        .to_be_visible();
    delete_in_window(&page, "Task To Delete");
    expect(&column(&page, "To Do").locator("text=Task To Delete"))
        .not()
        .timeout(3_000)
        .to_be_visible();
}

fn footer_buttons() {
    let page = open_board();
    create_task(&page, "Test Task Gamma", "");
    expect(&card(&page, "Test Task Gamma"))
        .timeout(3_000)
        .to_be_visible();
    let window = open_card(&page, "Test Task Gamma");
    expect(&window.locator(r#"button:has-text("Delete")"#)).to_be_visible();
    expect(&window.locator(r#"button:has-text("Save")"#)).to_be_visible();
    expect(&window.locator(r#"button:has-text("Cancel")"#)).to_be_visible();
    close_by_escape(&page, &window);
}

fn column_header() {
    let page = open_board();
    column(&page, "Code Review")
        .locator("text=Code Review")
        .click();
    board_manager(&page).wait_visible(3_000);
    let tab = page.locator(r#"[data-testid="board-manager-tab"][data-tab-name="Code Review"]"#);
    expect(&tab).to_have_attribute("aria-selected", "true");
    page.press("Escape");
    board_manager(&page).wait_detached(2_000);
}

fn add_column() {
    let page = open_board();
    // The toolbar opens the manager on all columns. Its own button adds a draft.
    page.get_by_test_id("column-manager-button").click();
    expect(&board_manager(&page)).timeout(3_000).to_be_visible();
    page.get_by_test_id("board-manager-add-column").click();
    let name = page.get_by_test_id("board-manager-name");
    expect(&name).to_have_value("New column");
    name.fill("Custom Stage");
    page.get_by_test_id("board-manager-save").click();
    board_manager(&page).wait_detached(3_000);
    expect(&column(&page, "Custom Stage"))
        .timeout(3_000)
        .to_be_visible();
}

/// A task in To Do has a field for its text where another one says that no agent runs.
fn no_session_state() {
    let page = open_board_with(TASK);
    let window = open_card(&page, TASK);
    expect(&window.locator("textarea")).to_be_visible();
    close_by_escape(&page, &window);
}

fn no_agents() {
    let page = open_board();
    expect(&page.get_by_test_id("session-count")).to_contain_text("0 agents");
}

fn system_column() {
    let page = open_board();
    column(&page, "To Do").locator("text=To Do").click();
    board_manager(&page).wait_visible(3_000);
    expect(&page.get_by_test_id("board-manager-delete")).to_be_hidden();
    page.press("Escape");
    board_manager(&page).wait_detached(2_000);
}

fn no_branch() {
    let page = open_board_with(TASK);
    let window = open_card(&page, TASK);
    expect(&page.locator("text=Branch:")).not().to_be_visible();
    close_by_escape(&page, &window);
}

fn no_worktree_badge() {
    let page = open_board();
    expect(&page.locator("text=(worktree)"))
        .not()
        .to_be_visible();
}

/// The path of the second project lies among the worktrees of another one.
fn worktree_badge() {
    let page = open_board();
    page.evaluate(
        "() => {
          window.__mockFolderPath = '/mock/project/.kangentic/worktrees/my-feature-abc12345';
        }",
    );
    page.get_by_test_id("sidebar-new-project-button").click();
    dismiss_onboarding_checklist(&page);
    wait_for_board(&page);
    expect(&page.locator("text=(worktree)")).to_be_visible();
}

/// A second project beside the first one, open and with two tasks.
#[track_caller]
fn open_doomed_project() -> Page {
    let page = open_board();
    add_project(&page, "DelTest");
    for title in LEFTOVERS {
        create_task(&page, title, "");
    }
    page
}

/// Chooses Delete in the menu of a project, which asks first.
#[track_caller]
fn ask_to_delete(page: &Page, name: &str) {
    project(page, name).right_click();
    page.locator(".fixed.bg-surface-raised")
        .locator("text=Delete")
        .click();
}

fn delete_question(page: &Page) -> Locator {
    page.locator(r#"h3:has-text("Delete Project")"#)
}

#[track_caller]
fn confirm_delete(page: &Page) {
    page.get_by_role(&Role::exactly("button", "Delete")).click();
}

fn delete_project() {
    let page = open_doomed_project();
    expect(&card(&page, LEFTOVERS[0])).to_be_visible();
    expect(&card(&page, LEFTOVERS[1])).to_be_visible();
    expect(&column(&page, "To Do")).to_be_visible();

    ask_to_delete(&page, "DelTest");
    expect(&delete_question(&page)).to_be_visible();
    confirm_delete(&page);
    expect(&project(&page, "DelTest"))
        .not()
        .timeout(3_000)
        .to_be_visible();
    let left = page.evaluate(
        "async () => (await window.electronAPI.tasks.list())
          .map((task) => task.title).filter((title) => title.startsWith('Leftover'))",
    );
    assert_eq!(
        left,
        json!([]),
        "tasks of the deleted project are still there"
    );
}

fn project_after_deletion() {
    let page = open_doomed_project();
    ask_to_delete(&page, "DelTest");
    confirm_delete(&page);
    project(&page, "DelTest").wait_hidden(5_000);

    add_project(&page, "PostDel");
    expect(&column(&page, "To Do")).to_be_visible();
    expect(&column(&page, "Done")).to_be_visible();
    let to_do = column(&page, "To Do");
    expect(&to_do.locator("text=Leftover One"))
        .not()
        .to_be_visible();
    expect(&to_do.locator("text=Leftover Two"))
        .not()
        .to_be_visible();
    // The board also works.
    create_task(&page, "Fresh Task", "");
    expect(&card(&page, "Fresh Task")).to_be_visible();
}

fn cancel_delete() {
    let page = open_board_with("Fresh Task");
    ask_to_delete(&page, PROJECT);
    expect(&delete_question(&page)).to_be_visible();
    page.locator(r#"button:has-text("Cancel")"#).click();
    delete_question(&page).wait_hidden(2_000);

    expect(&delete_question(&page)).not().to_be_visible();
    expect(&project(&page, PROJECT)).to_be_visible();
    expect(&column(&page, "To Do")).to_be_visible();
    expect(&card(&page, "Fresh Task")).to_be_visible();
}

/// Three projects. The newest is the first in the list.
#[track_caller]
fn three_projects() -> Page {
    let page = launch_page();
    for name in ["Alpha", "Beta", "Gamma"] {
        add_project(&page, name);
    }
    page
}

fn rows(page: &Page) -> Locator {
    page.locator(r#"[role="button"]:has([data-testid^="project-name-"])"#)
}

/// The names in the list of projects from top to bottom, right now.
#[track_caller]
fn names(page: &Page) -> Value {
    texts(&rows(page).locator(r#"[data-testid^="project-name-"]"#))
}

#[track_caller]
fn texts(all: &Locator) -> Value {
    all.evaluate_all("(all) => all.map((one) => one.textContent)")
}

/// Turns the list round through the core, so that it is Alpha, Beta, Gamma.
#[track_caller]
fn turn_round(page: &Page) {
    page.evaluate(
        "async () => {
          const projects = await window.electronAPI.projects.list();
          await window.electronAPI.projects.reorder([...projects].reverse().map((project) => project.id));
          await window.__zustandStores.project.getState().loadProjects();
        }",
    );
}

/// Drags the first project over the lower part of the second one.
#[track_caller]
fn drag_first_down(page: &Page) {
    let (x, y) = rows(page).nth(0).bounding_box().middle();
    let second = rows(page).nth(1).bounding_box();
    page.mouse_move(x, y);
    page.mouse_down();
    // A drag begins after 5 pixels, and the row is then drawn as one that is held.
    page.mouse_move_in(x, y + 10.0, 3);
    page.wait_for_function(
        "() => [...document.querySelectorAll('[data-testid^=\"project-block-\"]')]
          .some((row) => row.style.opacity === '0.4')",
        (),
        2_000,
    );
    page.mouse_move_in(second.middle().0, second.y + second.height * 0.75, 15);
    // The list has to know which row lies under the last step of the mouse.
    settle_frames(page, 2);
    page.mouse_up();
}

fn newest_on_top() {
    let page = three_projects();
    let names = names(&page);
    assert_eq!(names[0], "Gamma");
    assert_eq!(names[1], "Beta");
    assert_eq!(names[2], "Alpha");
}

fn order_after_reload() {
    let page = three_projects();
    page.evaluate("() => window.__zustandStores.project.getState().loadProjects()");
    let names = names(&page);
    assert_eq!(names[0], "Gamma");
    assert_eq!(names[1], "Beta");
    assert_eq!(names[2], "Alpha");
}

fn drag_project() {
    let page = three_projects();
    turn_round(&page);
    expect(&rows(&page).locator(r#"[data-testid^="project-name-"]"#))
        .to_have_texts(&["Alpha", "Beta", "Gamma"]);
    drag_first_down(&page);
    poll(|| names(&page)[0].clone())
        .timeout(3_000)
        .until(|first| *first != "Alpha");
    let names = names(&page);
    let place = names
        .as_array()
        .and_then(|names| names.iter().position(|name| *name == "Alpha"));
    assert!(
        place.is_some_and(|place| place > 0),
        "Alpha did not move down: {names}"
    );
}

fn drag_is_stored() {
    let page = three_projects();
    let before = names(&page);
    drag_first_down(&page);
    page.wait_for_function(
        "(first) => {
          const name = document.querySelector('[data-testid^=\"project-name-\"]');
          return name !== null && name.textContent !== first;
        }",
        &before[0],
        3_000,
    );
    let sidebar = page.locator(".bg-surface-raised").first();
    let shown = texts(&sidebar.locator(r#"[data-testid^="project-name-"]"#));
    let stored = page.evaluate(
        "async () => (await window.electronAPI.projects.list()).map((project) => project.name)",
    );
    assert_eq!(stored, shown);
}
