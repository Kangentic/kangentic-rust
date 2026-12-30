//! A task with the pages and canvases that its agent saved, and the Artifacts view that shows them.
//!
//! The mock has no page inside the viewer: the element is there and can do nothing. `stub_viewer` puts something in its place that
//! notes what the view asks of it, and hands the view the events that such a page sends. Nothing here asserts.
use serde_json::{Value, json};

use crate::app::{fill, load_app, mock_page, open_app_after};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};

pub const PROJECT: &str = "proj-artifacts-view";
/// The task in Planning, whose agent runs.
pub const TASK: &str = "task-art";
pub const SESSION: &str = "sess-art";
/// The task in To Do, whose window opens on its form.
pub const TODO: &str = "task-todo";

/// A canvas with three versions.
pub fn pricing() -> Value {
    json!({
        "id": "art-pricing", "taskId": TASK, "name": "Pricing page", "kind": "canvas", "original": null,
        "versions": [
            { "number": 1, "savedAt": "2026-12-01T10:00:00.000Z", "bytes": 2048 },
            { "number": 2, "savedAt": "2026-12-02T10:00:00.000Z", "bytes": 4096 },
            { "number": 3, "savedAt": "2026-12-03T10:00:00.000Z", "bytes": 8192 },
        ],
        "nextVersion": 4,
        "createdAt": "2026-12-01T10:00:00.000Z", "updatedAt": "2026-12-03T10:00:00.000Z",
    })
}

/// A page with one version.
pub fn release_notes() -> Value {
    json!({
        "id": "art-notes", "taskId": TASK, "name": "Release notes", "kind": "page", "original": null,
        "versions": [{ "number": 1, "savedAt": "2026-12-04T10:00:00.000Z", "bytes": 1024 }],
        "nextVersion": 2,
        "createdAt": "2026-12-04T10:00:00.000Z", "updatedAt": "2026-12-04T10:00:00.000Z",
    })
}

/// These artifacts on the task with the agent.
pub fn of_task(artifacts: &[Value]) -> Value {
    json!({ TASK: artifacts })
}

/// The task with the canvas alone.
pub fn one() -> Value {
    of_task(&[pricing()])
}

/// The task with both, so that the overview still has a card after one is deleted.
pub fn two() -> Value {
    of_task(&[pricing(), release_notes()])
}

/// The board with these artifacts. `todo` is what differs in the task in To Do, `first` runs before the mock, and `more` after the
/// seed.
#[track_caller]
pub fn open_board_with(artifacts: &Value, todo: &Value, first: &[&str], more: &[&str]) -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let seed = seed(artifacts, todo);
    let mut scripts = vec![seed.as_str()];
    scripts.extend(more);
    let page = open_app_after(&how, first, &scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

#[track_caller]
pub fn open_board(artifacts: &Value) -> Page {
    open_board_with(artifacts, &json!({}), &[], &[])
}

/// The window of the task with the agent, over the board. `more` runs after the seed.
#[track_caller]
pub fn open_task(artifacts: &Value, more: &[&str]) -> Page {
    let page = open_board_with(artifacts, &json!({}), &[], more);
    click_card(&page, TASK);
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    page
}

/// A page that is the window of its own of a task, with what the window was told.
#[track_caller]
pub fn open_window(artifacts: &Value, params: &Value, first: &[&str], more: &[&str]) -> Page {
    let how = Open {
        size: Some((1200, 820)),
        ..Open::default()
    };
    let seed = seed(artifacts, &json!({}));
    let window = fill(
        include_str!("screens/seeds/artifacts_view_window.js"),
        &[("PARAMS", &params.to_string())],
    );
    let mut scripts = vec![seed.as_str(), window.as_str()];
    scripts.extend(more);
    let page = mock_page(&how, first, &scripts);
    load_app(&page);
    page
}

/// What the window of the task with the agent is told, and `more` beside it.
pub fn window_params(more: &[(&str, Value)]) -> Value {
    let mut params = json!({
        "taskId": TASK, "projectId": PROJECT, "taskDisplayId": 1, "taskTitle": "Artifacts task",
    });
    for (name, value) in more {
        params[*name] = value.clone();
    }
    params
}

fn seed(artifacts: &Value, todo: &Value) -> String {
    fill(
        include_str!("screens/seeds/artifacts_view.js"),
        &[
            ("ARTIFACTS", &artifacts.to_string()),
            ("TODO_PATCH", &todo.to_string()),
        ],
    )
}

pub fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#))
}

/// The title on the card, which is where a user clicks.
pub fn card_title(page: &Page, task: &str) -> Locator {
    let title = if task == TODO {
        "Unstarted task"
    } else {
        "Artifacts task"
    };
    card(page, task).get_by_text(title).first()
}

#[track_caller]
pub fn click_card(page: &Page, task: &str) {
    card_title(page, task).click();
}

/// Stands in for the page inside the viewer: its commands, its events, and where its marks are. A viewer that was taken down and
/// drawn again needs another one.
#[track_caller]
pub fn stub_viewer(page: &Page) {
    page.get_by_test_id("artifact-viewer-webview")
        .wait_attached(30_000);
    page.evaluate(include_str!("screens/seeds/artifacts_view_viewer.js").trim_end());
}

/// Sends the view an event of the page inside the viewer.
#[track_caller]
pub fn push(page: &Page, event: &Value) {
    page.evaluate_with("(event) => { window.__pushViewerEvent(event); }", event);
}

/// What the stand-in noted under this name.
#[track_caller]
pub fn viewer(page: &Page, name: &str) -> Value {
    page.evaluate_with("(name) => window.__viewerStub[name]", name)
}

/// How often each part of the zoom control reached the viewer.
#[track_caller]
pub fn zoom_presses(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const { resets, widthFits, fits } = window.__viewerStub;
          return { resets, widthFits, fits };
        }",
    )
}

/// Where the canvas of the task stands, as the app keeps it, or null.
#[track_caller]
pub fn kept_place(page: &Page) -> Value {
    page.evaluate_with(
        "(task) => window.__zustandStores.session.getState().artifactsPlace[task] ?? null",
        TASK,
    )
}

/// The core says what the agent of a session does, such as `thinking`.
#[track_caller]
pub fn set_activity(page: &Page, session: &str, activity: &str) {
    page.evaluate_with(
        "([session, activity]) => {
          window.__zustandStores.session.setState((state) => ({
            sessionActivity: { ...state.sessionActivity, [session]: activity },
          }));
        }",
        [session, activity],
    );
}

/// Chooses the agent that draws, or none for null.
#[track_caller]
pub fn set_designer(page: &Page, agent: &Value) {
    page.evaluate_with(
        "(designAgent) => {
          window.__zustandStores.config.setState((state) => ({
            config: { ...state.config, artifacts: { ...state.config.artifacts, designAgent } },
          }));
        }",
        agent,
    );
}

/// The one that all tests choose.
pub fn designer() -> Value {
    json!({ "agent": "claude", "model": "haiku", "effort": "low" })
}

/// An agent saves an artifact that was not there. The core says to open the first one of a task, and not of one in To Do unless
/// `opens_anyway`.
#[track_caller]
pub fn agent_saves(page: &Page, artifact: &Value, opens_anyway: bool) {
    page.evaluate_with(
        "([project, artifact, forceOpens]) => {
          window.__mockAgentSavesArtifact(project, artifact, forceOpens ? { forceOpens } : undefined);
        }",
        json!([PROJECT, artifact, opens_anyway]),
    );
}

/// An agent saves version 4 of the canvas. The mock has no such call, so its list has that version from now on, and the deletion of
/// another one is what tells the page of a change.
#[track_caller]
pub fn agent_saves_version_4(page: &Page, deleted: u32) {
    page.evaluate_with(
        "([task, artifact, project, deleted]) => {
          const api = window.electronAPI.localArtifacts;
          const readList = api.list.bind(api);
          const saved = { number: 4, savedAt: '2026-12-05T10:00:00.000Z', bytes: 512 };
          api.list = async (...from) => (await readList(...from)).map((one) => (
            one.id === artifact ? { ...one, versions: [...one.versions, saved], nextVersion: 5 } : one
          ));
          return api.deleteVersion(task, artifact, deleted, project);
        }",
        json!([TASK, "art-pricing", PROJECT, deleted]),
    );
}

/// An agent asks to show an artifact, in its newest version when it names none.
#[track_caller]
pub fn agent_shows(page: &Page, artifact: &str, version: Option<u32>) {
    page.evaluate_with(
        "([project, task, artifact, version]) => {
          window.__mockAgentShowsArtifact(project, task, artifact, version);
        }",
        json!([PROJECT, TASK, artifact, version]),
    );
}

/// The core says that the turn which read a message about the artifact has ended.
#[track_caller]
pub fn end_build(page: &Page, artifact: &str, session: &str) {
    page.evaluate_with(
        "(event) => { window.__mockEndArtifactBuild(event); }",
        json!({
            "projectId": PROJECT, "taskId": TASK, "artifactId": artifact, "sessionId": session,
        }),
    );
}

/// A move that no drag made, such as one of an automation or an agent.
#[track_caller]
pub fn move_task(page: &Page, lane: &str) {
    page.evaluate_with(
        "([taskId, targetSwimlaneId, project]) => (
          window.electronAPI.tasks.move({ taskId, targetSwimlaneId, targetPosition: 0 }, project)
        )",
        [TASK, lane, PROJECT],
    );
}

/// Opens the window of the task in To Do as the search, the Agent Monitor and a notice do.
#[track_caller]
pub fn open_todo_from_elsewhere(page: &Page) {
    page.evaluate_with(
        "(task) => { window.__zustandStores.session.getState().setDetailTaskId(task); }",
        TODO,
    );
}

/// Drops files on an element: for each its name, its bytes and its type.
#[track_caller]
pub fn drop_files(target: &Locator, files: &Value) {
    target.evaluate_with(
        "(target, files) => {
          const dataTransfer = new DataTransfer();
          for (const [name, bytes, type] of files) {
            dataTransfer.items.add(new File([new Uint8Array(bytes)], name, { type }));
          }
          target.dispatchEvent(new DragEvent('drop', { dataTransfer, bubbles: true, cancelable: true }));
        }",
        files,
    );
}

/// Pastes a text while no field has the keyboard.
#[track_caller]
pub fn paste_text(page: &Page, text: &str) {
    page.evaluate_with(
        "(text) => {
          const clipboardData = new DataTransfer();
          clipboardData.setData('text/plain', text);
          document.body.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
        }",
        text,
    );
}

/// Takes the keyboard away from whatever has it.
#[track_caller]
pub fn let_go_of_keyboard(page: &Page) {
    page.evaluate("() => { document.activeElement?.blur(); }");
}

/// Lets go of a button of the mouse over the element: 2 is the right one, 3 the one for back, 4 the one for forward. The mouse of the
/// tests has no such buttons, so the event is made.
#[track_caller]
pub fn mouse_button(target: &Locator, button: u32) {
    target.dispatch_event("mouseup", &json!({ "button": button, "bubbles": true }));
}

#[track_caller]
pub fn add_style(page: &Page, css: &str) {
    page.evaluate_with(
        "(css) => {
          const style = document.createElement('style');
          style.textContent = css;
          document.head.append(style);
        }",
        css,
    );
}
