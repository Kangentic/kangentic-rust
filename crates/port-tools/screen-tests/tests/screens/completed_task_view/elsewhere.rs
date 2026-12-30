//! Completed tasks in the Done column, and a task's window inside the Agent Monitor.
use std::slice::from_ref;

use serde_json::json;

use super::report::full_report;
use super::{App, Completed, session_of_the_window};
use crate::app::settle_frames;
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::monitor_writes::{self, Task, open_monitor, session_id_of};
use crate::page::Page;

/// The Done column with this in it.
#[track_caller]
fn open_done(completed: &Completed) -> (App, Locator) {
    let app = completed.launch();
    let done = app.locator(r#"[data-swimlane-name="Done"]"#);
    done.wait_visible(10_000);
    (app, done)
}

/// With the usual task and six more.
fn seven() -> Completed {
    Completed {
        others: 6,
        ..Completed::default()
    }
}

pub fn section_of_done() {
    let (_app, done) = open_done(&Completed::default());
    expect(&done).to_contain_text("Completed (1)");
    expect(&done.locator("text=Completed Test Task")).to_be_visible();
}

pub fn view_all() {
    let (_app, done) = open_done(&seven());
    expect(&done).to_contain_text("Completed (7)");
    expect(&done.get_by_test_id("compact-title")).to_have_count(7);
    let button = done.get_by_test_id("view-all-completed");
    expect(&button).to_be_visible();
    expect(&button).to_contain_text("View all");
    expect(&button.get_by_test_id("view-all-completed-count")).to_have_text("7");
}

pub fn dialog_of_all() {
    let (app, done) = open_done(&seven());
    done.get_by_test_id("view-all-completed").click();
    let dialog = app.get_by_test_id("completed-tasks-dialog");
    expect(&dialog).to_be_visible();
    expect(&dialog).to_contain_text("Completed Tasks (7)");
    expect(&dialog).to_contain_text("Agent runtime");
    expect(&dialog).not().to_contain_text("Duration");
}

pub fn nothing_done() {
    let (_app, done) = open_done(&Completed {
        without_task: true,
        ..Completed::default()
    });
    expect(&done).to_contain_text("Completed (0)");
    expect(&done).to_contain_text("No completed tasks yet");
}

/// Opens the window of a task from its row in the Agent Monitor, which shows it on top of itself.
#[track_caller]
fn open_in_the_monitor(page: &Page, task: &str) -> Locator {
    open_monitor(page);
    let title = format!(
        r#"[data-session-id="{}"] [data-testid="monitor-card-title"]"#,
        session_id_of(task)
    );
    page.get_by_test_id("monitor-page").locator(&title).click();
    let window = page.locator(r#"#monitor-detail-layer-root [data-testid^="window-frame-"]"#);
    expect(&window).to_have_count(1);
    window
}

/// The window for conversations would open below the Agent Monitor, so nothing here may offer it. Edit is in the menu of every task, so
/// with it the menu is there.
#[track_caller]
fn expect_menu_without_conversation(page: &Page, window: &Locator) {
    window
        .get_by_role(&Role::named("button", "Actions"))
        .click();
    let menu = page.get_by_role(&Role::of("menu"));
    expect(&menu.get_by_role(&Role::named("button", "Edit"))).to_be_visible();
    expect(&page.get_by_test_id("view-conversation-btn")).to_have_count(0);
}

pub fn completed_in_the_monitor() {
    let task = Task {
        id: "task-monitor-completed",
        display_id: 90,
        title: "Completed in the monitor",
        lane: "Done",
        session: true,
        session_status: Some("suspended"),
        archived: true,
        ..Task::default()
    };
    let more = format!(
        "window.__mockPreConfigure((state) => {{ state.taskReportCache['{}'] = {}; return {{}}; }});",
        task.id,
        full_report()
    );
    let page = monitor_writes::launch(from_ref(&task), false, &more);
    let window = open_in_the_monitor(&page, task.id);
    expect(&window.get_by_test_id("completed-task-view")).to_be_visible();
    expect(&window.get_by_test_id("completed-task-tabs")).to_be_visible();
    let pills = window.get_by_test_id("route-column-pill");
    expect(&pills).to_have_count(3);
    expect(&window.get_by_test_id("route-visit")).to_have_count(2);

    // They are buttons here too, because the conversation has a tab in the task's own window.
    let tags = pills.evaluate_all("(all) => all.map((one) => one.tagName)");
    assert_eq!(tags, json!(["BUTTON", "BUTTON", "BUTTON"]));
    pills.nth(2).click();
    expect(&window.get_by_role(&Role::named("tab", "Conversation")))
        .to_have_attribute("aria-selected", "true");
    expect(&window.get_by_test_id("completed-panel-conversation")).to_be_visible();
    settle_frames(&page, 2);
    expect(&page.get_by_test_id("conversation-window")).to_have_count(0);
    assert!(session_of_the_window(&page).is_null());

    expect_menu_without_conversation(&page, &window);
}

pub fn running_in_the_monitor() {
    let task = Task {
        id: "task-monitor-running",
        display_id: 91,
        title: "Running in the monitor",
        lane: "Executing",
        session: true,
        ..Task::default()
    };
    let page = monitor_writes::launch(from_ref(&task), false, "");
    let window = open_in_the_monitor(&page, task.id);
    // The folder is one of the pills of the head, so the head is drawn.
    expect(&window.locator(r#"[data-pill-id="folder"]"#)).to_be_visible();
    expect(&window.get_by_test_id("conversation-pill")).to_have_count(0);
    expect_menu_without_conversation(&page, &window);
}
