//! A user who opens a paused task finds its agent on the way back. Without these tests an open could leave the agent paused, or a window
//! that an agent opened, or that a start brought back, could wake one that was paused on purpose.
use serde_json::{Value, json};

use crate::app::fill;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, PROJECT, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Opening a task asks main to resume it > closing the window does not ask again",
        closing,
    ),
    (
        "Opening a task asks main to resume it > a click on the Agent paused toast asks",
        click_on_toast,
    ),
    (
        "Opening a task asks main to resume it > the pause itself does not ask, should one land on an open window",
        pause_under_open_window,
    ),
    (
        "Opening a task asks main to resume it > a card that opens its edit form does not ask",
        edit_form,
    ),
    (
        "Opening a task asks main to resume it > an agent opening the task does not ask",
        opened_by_an_agent,
    ),
    (
        "Opening a task asks main to resume it > switching back to a project asks for the window left open there, every time",
        back_to_a_project,
    ),
    (
        "Opening a task asks main to resume it > a first switch to a project asks for the windows its saved layout brings back",
        first_switch,
    ),
    (
        "Opening a task asks main to resume it > switching away saves the window left open in the project's layout, and not one closed first",
        layout_names_open_windows,
    ),
    (
        "Opening a task asks main to resume it > the window a launch restores does not ask",
        restored_at_start,
    ),
]);

const OTHER_PROJECT: &str = "project-other";
const TODO_TASK: &str = "task-todo";
const TITLE: &str = "Retry the sync";

/// The app on the project `start`, with a paused task in the first one. With `saved_layout` its window was open when the app ended.
#[track_caller]
fn launch_on(start: &str, saved_layout: bool) -> Page {
    let config = if saved_layout {
        json!({ "workspaceByProject": { PROJECT: {
            "version": 1,
            "windows": [{
                "taskId": TASK, "title": TITLE, "geometry": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 },
                "restoreGeometry": null, "state": "floating",
            }],
            "tileTree": null,
            "tileTreeRect": { "x": 0, "y": 0, "w": 1, "h": 1 },
            "focusedTaskId": TASK,
        } } })
    } else {
        Value::Null
    };
    let page = OneAgent {
        lane: Some("Executing"),
        task: json!({ "title": TITLE, "session_id": null, "projectId": PROJECT }),
        session: json!({ "id": SESSION, "status": "suspended", "pid": null }),
        config,
        after: fill(
            include_str!("seeds/task_resume_on_open.js"),
            &[("START", start)],
        ),
        ..OneAgent::default()
    }
    .launch();
    let ready = if start == PROJECT {
        card(&page, TASK)
    } else {
        page.locator(r#"[data-swimlane-name="Executing"]"#)
    };
    ready.wait_visible(10_000);
    page
}

/// The app on the project of the paused task, with no window open.
#[track_caller]
fn launch() -> Page {
    launch_on(PROJECT, false)
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-board-lanes] [data-task-id="{task}"]"#))
}

fn task_window(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

/// Goes to a project as a click in the sidebar does.
#[track_caller]
fn open_project(page: &Page, project: &str) {
    page.evaluate_with(
        "async (id) => { await window.__zustandStores.project.getState().openProject(id); }",
        project,
    );
}

/// What the page asked the core to resume so far.
#[track_caller]
fn asked(page: &Page) -> Value {
    page.evaluate("() => window.__mockResumeOnOpenCalls ?? []")
}

/// The paused task, asked for so many times.
fn asks(times: usize) -> Value {
    vec![json!({ "taskId": TASK, "projectId": PROJECT }); times].into()
}

/// The core says that it paused the agent of the task.
#[track_caller]
fn tell_of_pause(page: &Page) {
    page.evaluate_with(
        "([session, task, project]) => { window.__mockFireIdleTimeout(session, task, 30, project); }",
        [SESSION, TASK, PROJECT],
    );
}

fn pause_notice(page: &Page) -> Locator {
    page.get_by_text(format!("\"{TITLE}\" was idle for 30 minutes."))
}

/// A user who closes the window leaves. The agent stays as it is.
fn closing() {
    let page = launch();
    card(&page, TASK).click();
    expect(&task_window(&page)).to_be_visible();
    poll(|| asked(&page)).to_be(asks(1));

    page.press("Escape");
    expect(&task_window(&page)).to_have_count(0);
    assert_eq!(asked(&page), asks(1));
}

fn click_on_toast() {
    let page = launch();
    tell_of_pause(&page);
    pause_notice(&page).click();
    poll(|| asked(&page)).to_be(asks(1));
}

fn pause_under_open_window() {
    let page = launch();
    let count = || asked(&page).as_array().map_or(0, Vec::len);
    card(&page, TASK).click();
    poll(count).to_be(1);

    tell_of_pause(&page);
    // The page has heard of the pause, so it would have asked by now.
    expect(&pause_notice(&page)).to_be_visible();
    assert_eq!(count(), 1);
}

fn edit_form() {
    let page = launch();
    card(&page, TODO_TASK).click();
    expect(&task_window(&page)).to_be_visible();
    assert_eq!(asked(&page), asks(0));
}

fn opened_by_an_agent() {
    let page = launch();
    page.evaluate_with(
        "([project, task]) => { window.__mockBrowser.emitPaneOpenRequest(project, task); }",
        [PROJECT, TASK],
    );
    expect(&task_window(&page)).to_be_visible();
    assert_eq!(asked(&page), asks(0));
}

/// The window stays open in the project that nobody looks at. To come back to it is to open it again.
fn back_to_a_project() {
    let page = launch();
    card(&page, TASK).click();
    poll(|| asked(&page)).to_be(asks(1));

    // Twice, so that it is not only the first time.
    for times in [2, 3] {
        open_project(&page, OTHER_PROJECT);
        expect(&task_window(&page)).to_have_count(0);
        open_project(&page, PROJECT);
        expect(&task_window(&page)).to_be_visible();
        poll(|| asked(&page)).to_be(asks(times));
    }
}

fn first_switch() {
    let page = launch_on(OTHER_PROJECT, true);
    open_project(&page, PROJECT);
    expect(&task_window(&page)).to_be_visible();
    poll(|| asked(&page)).to_be(asks(1));
}

/// The core pauses no agent whose window was left open in another project, and it learns that from the layout the page saves.
fn layout_names_open_windows() {
    let page = launch();
    let saved_windows = || -> Vec<String> {
        page.read(
            "async (project) => {
              const saved = await window.electronAPI.config.getGlobal();
              return (saved.workspaceByProject?.[project]?.windows ?? [])
                .filter((one) => (one.kind ?? 'task-detail') === 'task-detail')
                .map((one) => one.taskId);
            }",
            PROJECT,
        )
    };

    // Left open.
    card(&page, TASK).click();
    expect(&task_window(&page)).to_be_visible();
    open_project(&page, OTHER_PROJECT);
    expect(&task_window(&page)).to_have_count(0);
    poll(saved_windows).until(|tasks| *tasks == [TASK]);

    // Closed first.
    open_project(&page, PROJECT);
    expect(&task_window(&page)).to_be_visible();
    page.press("Escape");
    expect(&task_window(&page)).to_have_count(0);
    open_project(&page, OTHER_PROJECT);
    poll(saved_windows).until(Vec::is_empty);
}

/// Else no pause would outlive a start of the app.
fn restored_at_start() {
    let page = launch_on(PROJECT, true);
    expect(&task_window(&page)).to_be_visible();
    assert_eq!(asked(&page), asks(0));
}
