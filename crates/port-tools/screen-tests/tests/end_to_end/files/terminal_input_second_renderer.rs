//! A second window types into a terminal and reads it on a way of its own.
//!
//! Each window has its own way to the terminals, and gets only what the sessions print that it shows. So a key typed in the window of the
//! agent monitor has to come back there, and once that window is closed the main one still has to work. Only two real windows show it.
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::board::{column_id, create_project, create_task, move_task, task_id};
use crate::expect::poll;
use crate::folders::{Data, Project, mock};
use crate::locator::Find;
use crate::page::Page;
use crate::program::App;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "a detached Agent Monitor types and reads on its own port, and closing it leaves the main window's port working",
    types_in_two_windows,
)]);

/// The session of a task whose agent has drawn something.
fn ready_session(page: &Page, task: &str) -> Option<String> {
    page.read(
        "async (task) => {
          const session = (await window.electronAPI.sessions.list()).find((one) => one.taskId === task && one.status === 'running');
          if (!session) return null;
          return (await window.electronAPI.sessions.getFirstOutput())[session.id] ? session.id : null;
        }",
        task,
    )
}

/// Keeps all that a session prints from now on, as this window hears it.
fn collect_output(page: &Page, session: &str) {
    page.evaluate_with(
        "(session) => {
          window.__collectedOutput = '';
          window.electronAPI.sessions.onData((from, data) => {
            if (from === session) window.__collectedOutput += data;
          });
        }",
        session,
    );
}

/// Types into the terminal of the open task until the text comes back in this window.
///
/// Nothing on the page says when a terminal is connected, and a key before that goes nowhere. So this types again when nothing came, as a
/// user does. The mock writes each letter on its line, so more of them do no harm.
#[track_caller]
fn type_until_echoed(page: &Page, text: &str) {
    let terminal = page
        .locator("[data-testid=\"task-detail-dialog\"] .xterm")
        .first();
    terminal.wait_visible(10_000);
    poll(|| {
        terminal.click();
        for letter in text.chars() {
            page.type_text(&letter.to_string());
            std::thread::sleep(Duration::from_millis(30));
        }
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            let output = page.evaluate("() => window.__collectedOutput ?? ''");
            if output.as_str().is_some_and(|output| output.contains(text)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    })
    .timeout(25_000)
    .pauses(&[0])
    .to_be(true);
}

fn types_in_two_windows() {
    set_timeout(135_000);
    let data = Data::new("terminal-input-second-renderer");
    let project = Project::new("terminal-input-second-renderer");
    data.write_settings(&json!({
        "agent": {
            "cliPaths": { "claude": mock("mock-claude-scroll") },
            "permissionMode": "default",
            "maxConcurrentSessions": 5,
        },
        "git": { "worktreesEnabled": false },
    }));
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &project);
    let title = "Typed into from two windows";
    create_task(&page, title, "Its terminal is open twice");
    let task = task_id(&page, title);
    move_task(&page, &task, &column_id(&page, "Executing"));
    let session = poll(|| ready_session(&page, &task))
        .timeout(30_000)
        .until(Option::is_some)
        .expect("a session");

    let monitor = app.new_window(|| {
        page.evaluate("() => window.electronAPI.popOut.open('monitor', {})");
    });
    let card = monitor
        .locator(&format!(
            "[data-testid=\"monitor-card\"][data-session-id=\"{session}\"]"
        ))
        .first();
    card.wait_visible(15_000);
    card.click();
    collect_output(&monitor, &session);
    type_until_echoed(&monitor, "kq7");

    page.evaluate_with(
        "(options) => window.electronAPI.popOut.close('monitor', options)",
        json!({}),
    );
    poll(|| app.has(&monitor)).timeout(10_000).to_be(false);

    collect_output(&page, &session);
    page.locator(&format!("[data-task-id=\"{task}\"]"))
        .first()
        .click();
    page.locator("[data-testid=\"task-detail-dialog\"]")
        .first()
        .wait_visible(10_000);
    type_until_echoed(&page, "mz3");
    let _: Value = page.evaluate("() => null");
}
