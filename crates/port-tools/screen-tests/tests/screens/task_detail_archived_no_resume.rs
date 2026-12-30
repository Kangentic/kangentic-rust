//! A task in Done offers no Resume.
//!
//! Its session is suspended and its worktree is gone. Resume there once made the worktree again and started an agent, for a task that
//! has no card on the board. The core refuses that now, so none of the three places in the detail may offer it. A suspended task in
//! another column still has all three, which shows that the page of this test can draw them.
use serde_json::Value;

use crate::app::open_app;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page, unexpected_errors};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Task detail for an archived Done task > offers no pause/resume toggle anywhere",
        archived,
    ),
    (
        "Task detail for a suspended task in an ordinary column > still offers the pause/resume toggle (control group for the archived-task test)",
        in_a_column,
    ),
]);

/// The board with both tasks, once their sessions are in the store.
#[track_caller]
fn launch() -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let seed = include_str!("seeds/task_detail_archived_no_resume.js");
    let page = open_app(&how, &[seed]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="Done"]"#)
        .wait_visible(15_000);
    let suspended = || -> usize {
        page.read(
            "() => window.__zustandStores.session.getState().sessions
              .filter((session) => session.status === 'suspended').length",
            Value::Null,
        )
    };
    poll(suspended).to_be(2_usize);
    page
}

/// Opens the detail of a task, which for one in Done no card does. Gives back the frame of its window.
#[track_caller]
fn open_detail(page: &Page, task: &str, title: &str) -> Locator {
    page.evaluate_with(
        "(task) => { window.__zustandStores.session.getState().setDetailTaskId(task); }",
        task,
    );
    let window = poll(|| -> Option<String> {
        page.read(
            "(task) => Object.values(window.__zustandStores.window.getState().windows)
              .find((one) => one.anchor === task)?.id ?? null",
            task,
        )
    })
    .until(Option::is_some)
    .unwrap_or_default();
    let frame = page.get_by_test_id(&format!("window-frame-{window}"));
    frame
        .get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    expect(&frame.get_by_test_id("task-title-text")).to_have_text(title);
    frame
}

/// Opens the menu, sees how many toggles it has, and closes it again. Its first entry is always there, so a menu that never opened
/// does not look like one without a toggle.
#[track_caller]
fn expect_toggles_in_menu(page: &Page, frame: &Locator, count: usize) {
    let button = frame.locator(r#"button[aria-label="Actions"]"#);
    let always_there = page.get_by_test_id("view-conversation-btn");
    button.click();
    expect(&always_there).to_be_visible();
    expect(&page.get_by_test_id("toggle-session-btn")).to_have_count(count);
    button.click();
    expect(&always_there).to_have_count(0);
}

fn archived() {
    set_timeout(30_000);
    let page = launch();
    let frame = open_detail(&page, "task-archived-no-resume", "Completed Release Probe");
    expect(&frame.get_by_test_id("header-toggle-session-btn")).to_have_count(0);
    expect(&frame.locator(r#"button:has-text("Resume session")"#)).to_have_count(0);
    expect_toggles_in_menu(&page, &frame, 0);
    assert_eq!(unexpected_errors(), [""; 0]);
}

fn in_a_column() {
    set_timeout(30_000);
    let page = launch();
    let frame = open_detail(&page, "task-suspended-control", "Suspended Control Probe");
    expect(&frame.get_by_test_id("header-toggle-session-btn")).to_be_visible();
    expect(&frame.locator(r#"button:has-text("Resume session")"#)).to_be_visible();
    expect_toggles_in_menu(&page, &frame, 1);
    assert_eq!(unexpected_errors(), [""; 0]);
}
