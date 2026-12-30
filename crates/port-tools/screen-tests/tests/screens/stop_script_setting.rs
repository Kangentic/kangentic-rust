//! The Stop script of a project: its row in Settings > Git, and the notice when a run failed.
//!
//! The row has a card of its own, because the script also runs for a task without a worktree. What is typed goes into the file that the
//! team shares, and the mock keeps each of these saves.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id};
use crate::board::create_task;
use crate::counted::present;
use crate::expect::{expect, poll, until_it_passes};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Git tab: Stop script row > starts empty, with its placeholder, in a card of its own",
        empty_at_first,
    ),
    (
        "Git tab: Stop script row > still shows with worktrees off, when the Worktrees card has closed",
        without_worktrees,
    ),
    (
        "Git tab: Stop script row > saves to kangentic.json, and the row reads it back after a reopen",
        saved_and_read_back,
    ),
    (
        "Git tab: Stop script row > a cleared field saves null, which removes the key",
        cleared,
    ),
    (
        "Git tab: Stop script row > stays disabled until its value has loaded, so a blur cannot clear the script",
        disabled_until_loaded,
    ),
    (
        "Git tab: Stop script row > a refused save tells the user",
        refused_save,
    ),
    (
        "Git tab: Stop script row, per project > edits the project the panel targets, not the open board",
        other_project,
    ),
    (
        "Stop script failed toast > reads as a timed warning naming the task, the exit code and the script's last line",
        notice_of_a_failure,
    ),
    (
        "Stop script failed toast > stays out of a project the user is not looking at",
        failure_in_another_project,
    ),
    (
        "Stop script failed toast > a click on the toast opens the task",
        click_on_the_notice,
    ),
]);

#[track_caller]
fn launch() -> Page {
    let page = launch_page();
    create_project(&page, &format!("stop-script-{}", run_id()));
    page
}

fn row(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-git.stopScript")
}

fn field(page: &Page) -> Locator {
    row(page).locator("input")
}

/// Opens Settings > Git. A click can come before the button it lands on listens, so it tries again until the row is there.
#[track_caller]
fn open_git_tab(page: &Page) {
    let panel = page.get_by_test_id("settings-panel");
    let git = page
        .get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Git"));
    until_it_passes(12_000, || {
        if !panel.is_visible() {
            page.get_by_test_id("settings-button").click();
        }
        expect(&panel).timeout(2_000).to_be_visible();
        git.try_click(2_000).expect("the Git tab takes a click");
        expect(&row(page)).timeout(2_000).to_be_visible();
    });
}

#[track_caller]
fn close_settings(page: &Page) {
    page.press("Escape");
    page.get_by_test_id("settings-panel").wait_hidden(5_000);
}

#[track_caller]
fn commit(page: &Page, script: &str) {
    field(page).fill(script);
    field(page).press("Enter");
}

/// Each script that was saved, the oldest first. `null` takes it out of the file.
#[track_caller]
fn saved_scripts(page: &Page) -> Value {
    page.evaluate("() => window.__mockStopScriptSaves ?? []")
}

fn empty_at_first() {
    let page = launch();
    open_git_tab(&page);
    expect(&field(&page)).to_have_value("");
    expect(&field(&page)).to_have_attribute("placeholder", "npm run stop");
    expect(&page.get_by_text_exactly("Leftover processes")).to_be_visible();
    let about = "How this project stops what a task leaves running.";
    expect(&page.get_by_text_exactly(about)).to_be_visible();
}

fn without_worktrees() {
    let page = launch();
    open_git_tab(&page);
    let of_worktrees = page.get_by_test_id("setting-row-git.initScript");
    expect(&of_worktrees).to_be_visible();
    page.get_by_test_id("setting-row-git.worktreesEnabled")
        .click();
    expect(&of_worktrees).to_have_count(0);
    expect(&row(&page)).to_be_visible();
}

fn saved_and_read_back() {
    let page = launch();
    open_git_tab(&page);
    commit(&page, "npm run stack:stop");
    poll(|| saved_scripts(&page)).to_be(json!(["npm run stack:stop"]));
    close_settings(&page);
    open_git_tab(&page);
    expect(&field(&page)).to_have_value("npm run stack:stop");
}

fn cleared() {
    let page = launch();
    open_git_tab(&page);
    commit(&page, "npm run stop");
    poll(|| saved_scripts(&page)).to_be(json!(["npm run stop"]));
    commit(&page, "");
    poll(|| saved_scripts(&page)).to_be(json!(["npm run stop", null]));
}

fn disabled_until_loaded() {
    let page = launch();
    open_git_tab(&page);
    commit(&page, "npm run stop");
    poll(|| saved_scripts(&page)).to_be(json!(["npm run stop"]));
    close_settings(&page);

    // The settings of the project stay on their way until the test lets them go.
    page.evaluate(
        "() => {
          const readConfig = window.electronAPI.config.get;
          const released = new Promise((resolve) => { window.__releaseConfigRead = resolve; });
          window.electronAPI.config.get = async (...parts) => {
            await released;
            return readConfig(...parts);
          };
        }",
    );
    open_git_tab(&page);
    expect(&field(&page)).to_be_disabled();
    expect(&field(&page)).to_have_value("");

    page.evaluate("() => { window.__releaseConfigRead(); }");
    expect(&field(&page)).to_be_enabled();
    expect(&field(&page)).to_have_value("npm run stop");
    assert_eq!(saved_scripts(&page), json!(["npm run stop"]));
}

fn refused_save() {
    let page = launch();
    open_git_tab(&page);
    page.evaluate(
        "() => { window.__mockStopScriptSaveError = 'kangentic.json has merge conflict markers'; }",
    );
    commit(&page, "npm run stop");
    let toast = page
        .get_by_test_id("toast")
        .having_text("Couldn't save Stop script");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_contain_text("merge conflict markers");
}

#[derive(Deserialize, Serialize)]
struct Project {
    id: String,
    name: String,
    path: String,
}

/// Has the settings show the Git tab of this project, whatever project is open.
#[track_caller]
fn show_settings_of(page: &Page, project: &Project) {
    page.evaluate_with(
        "(project) => {
          window.__zustandStores.config.getState().openProjectSettings(project.path, project.name, 'git');
        }",
        project,
    );
}

#[track_caller]
fn saved_projects(page: &Page) -> Value {
    page.evaluate("() => window.__mockStopScriptSaveProjects ?? []")
}

fn other_project() {
    let page = launch();
    let open_name = format!("stop-script-second-{}", run_id());
    create_project(&page, &open_name);
    let projects: Vec<Project> = page.read(
        "async () => (await window.electronAPI.projects.list()).map(({ id, name, path }) => ({ id, name, path }))",
        Value::Null,
    );
    let open = projects.iter().find(|project| project.name == open_name);
    let other = projects.iter().find(|project| project.name != open_name);
    let open = present(open, "open project");
    let other = present(other, "other project");
    page.evaluate_with(
        "([other, open]) => {
          window.__mockStopScriptByProject = { [other]: 'npm run other:stop', [open]: 'npm run open:stop' };
        }",
        [&other.id, &open.id],
    );

    // The board stays with the second project while the settings show the first.
    show_settings_of(&page, other);
    expect(&field(&page)).to_have_value("npm run other:stop");
    commit(&page, "npm run other:edited");
    poll(|| saved_scripts(&page)).to_be(json!(["npm run other:edited"]));
    assert_eq!(saved_projects(&page), json!([other.id]));
    expect(&field(&page)).to_have_value("npm run other:edited");

    // Back to the open one: it has its own script, and nothing was saved on the way.
    show_settings_of(&page, open);
    expect(&field(&page)).to_have_value("npm run open:stop");
    assert_eq!(saved_projects(&page), json!([other.id]));
    assert_eq!(saved_scripts(&page), json!(["npm run other:edited"]));
}

/// Says that the script of a task has failed. `others` goes over the usual fields: the open project, and a task `Fix login`.
#[track_caller]
fn fire_failure(page: &Page, failure: Value, others: Value) {
    page.evaluate_with(
        "async ([failure, others]) => {
          const project = await window.electronAPI.projects.getCurrent();
          const usual = { projectId: project?.id, taskId: 'task-1', taskTitle: 'Fix login' };
          window.__mockFireStopScriptFailed?.({ ...usual, failure, ...others });
        }",
        json!([failure, others]),
    );
}

fn failure_notice(page: &Page) -> Locator {
    page.get_by_test_id("toast")
        .having_text("Stop script failed")
}

fn notice_of_a_failure() {
    let page = launch();
    let detail = "'stack:stop' is not recognized as an internal or external command.";
    fire_failure(
        &page,
        json!({ "kind": "exit-code", "exitCode": 1, "detail": detail }),
        json!({}),
    );
    let toast = failure_notice(&page);
    expect(&toast).to_be_visible();
    expect(&toast).to_have_attribute("data-variant", "warning");
    expect(&toast).to_have_attribute("data-persistent", "false");
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Stop script failed");
    let body = format!("\"Fix login\": exited with code 1. {detail}");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(body);
    expect(&toast.get_by_test_id("toast-countdown")).to_have_count(1);
    assert_eq!(toast.get_by_test_id("toast-action").count(), 0);
}

fn failure_in_another_project() {
    let page = launch();
    let failure = json!({ "kind": "timeout", "timeoutMs": 30_000 });
    // Notices come in their order. So once that of the open project is there, one before it would be too.
    fire_failure(
        &page,
        failure.clone(),
        json!({ "projectId": "another-project", "taskTitle": "Foreign task" }),
    );
    fire_failure(&page, failure, json!({ "taskTitle": "Matching task" }));

    let toasts = failure_notice(&page);
    let body = toasts.get_by_test_id("toast-body");
    expect(&body.having_text("Matching task")).to_be_visible();
    expect(&toasts).to_have_count(1);
    expect(&body).to_have_text("\"Matching task\": timed out after 30 seconds.");
}

fn click_on_the_notice() {
    let page = launch();
    create_task(&page, "Fix login", "");
    let task: Option<String> = page.read(
        "async () => (await window.electronAPI.tasks.list()).find((task) => task.title === 'Fix login')?.id ?? null",
        Value::Null,
    );
    let task = present(task, "task");
    fire_failure(
        &page,
        json!({ "kind": "exit-code", "exitCode": 1 }),
        json!({ "taskId": task }),
    );
    let toast = failure_notice(&page);
    expect(&toast).to_be_visible();
    toast.get_by_test_id("toast-body").click();
    poll(|| page.evaluate("() => window.__zustandStores.session.getState().detailTaskId"))
        .to_be(json!(task));
}
