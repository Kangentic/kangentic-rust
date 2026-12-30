//! Pause session and Resume session in the menu of a task, on the board and in the Agent Monitor. Without these tests a pause could reach
//! the wrong project, a finished task could offer a resume that is always refused, or a board could go on showing a session that is over.
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator};
use crate::monitor_writes::{
    self, Asked, OTHER_PROJECT_ID, PROJECT_ID, Task, board_reads, calls, card_in_lane,
    fail_suspend_after_commit, forget_call_counts, hold_next_suspend, is_suspend_held,
    open_monitor, open_row_menu, release_suspend, session_id_of, switch_to_project,
    visit_other_board_and_back,
};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Task menu session row on the board > Pause session on a running task pauses it with the open project",
        pause_on_the_board,
    ),
    (
        "Task menu session row on the board > Resume session on a paused task resumes it with the open project",
        resume_on_the_board,
    ),
    (
        "Task menu session row on the board > a paused task in Done shows Resume disabled, with the refusal as its tooltip",
        refused_in_done,
    ),
    (
        "Task menu session row on the board > a To Do task with no session gets no session row",
        no_row_without_a_session,
    ),
    (
        "Task menu session row on the board > Pause session that commits and then fails still reloads the board",
        pause_that_fails_late,
    ),
    (
        "Task menu session row on the board > Pause session that lands after the user left the board drops its snapshot",
        pause_after_leaving,
    ),
    (
        "Task menu session row in the Agent Monitor > Pause session on a row of another project is stamped with that project",
        pause_from_a_monitor_row,
    ),
    (
        "Task menu session row in the Agent Monitor > a paused archived task shows Resume disabled, with the refusal as its tooltip",
        refused_when_archived,
    ),
    (
        "Task menu session row in the Agent Monitor > header Pause in a monitor-hosted detail of another project is stamped with that project",
        pause_from_a_monitor_window,
    ),
]);

const TASK: &str = "task-session-toggle";
/// A task of the open project whose agent runs.
const RUNNING: Task = Task {
    id: TASK,
    display_id: 71,
    title: "Paused and resumed from a menu",
    lane: "Executing",
    worktree: false,
    session: true,
    session_status: None,
    archived: false,
    other_project: false,
};
const PAUSED: Task = Task {
    session_status: Some("suspended"),
    ..RUNNING
};
/// What the core would answer to a resume of a finished task.
const DONE_REFUSAL: &str = "This task is complete. Move it out of Done to continue working on it.";

#[track_caller]
fn launch(task: Task) -> Page {
    monitor_writes::launch(&[task], false, "")
}

#[track_caller]
fn open_card_menu(page: &Page, lane: &str) -> Locator {
    card_in_lane(page, lane, TASK).right_click();
    let menu = page.get_by_test_id("task-context-menu");
    menu.wait_visible(10_000);
    menu
}

/// The row with Pause session or Resume session.
fn session_row(menu: &Locator) -> Locator {
    menu.get_by_test_id("context-toggle-session")
}

/// One call for the task, with this project.
fn once(project: &str) -> Vec<(String, Option<String>)> {
    vec![(TASK.to_owned(), Some(project.to_owned()))]
}

/// Waits until the core was asked for it once, with this project.
#[track_caller]
fn expect_asked_once(page: &Page, asked: Asked, project: &str) {
    poll(|| calls(page, asked)).to_be(once(project));
}

/// A row that is refused stays where it is, and a click on it asks for nothing.
#[track_caller]
fn expect_refused(page: &Page, menu: &Locator) {
    let row = session_row(menu);
    expect(&row).to_have_attribute("aria-disabled", "true");
    expect(&row).to_have_accessible_description(DONE_REFUSAL);

    // A usual click would wait for the row to be enabled.
    row.click_with(Click {
        force: true,
        ..Click::default()
    });
    expect(menu).to_be_visible();
    let resumed = calls(page, Asked::Resume);
    assert!(resumed.is_empty(), "it asked for {resumed:?}");
}

fn pause_on_the_board() {
    let page = launch(RUNNING);
    let menu = open_card_menu(&page, "Executing");
    let row = session_row(&menu);
    expect(&row).to_have_text("Pause session");
    expect(&row).to_have_attribute("data-session-state", "active");

    row.click();
    expect(&menu).to_have_count(0);
    expect_asked_once(&page, Asked::Suspend, PROJECT_ID);

    let row = session_row(&open_card_menu(&page, "Executing"));
    expect(&row).to_have_text("Resume session");
    expect(&row).to_have_attribute("data-session-state", "suspended");
}

fn resume_on_the_board() {
    let page = launch(PAUSED);
    let menu = open_card_menu(&page, "Executing");
    let row = session_row(&menu);
    expect(&row).to_have_text("Resume session");
    expect(&row)
        .not()
        .to_have_attribute("aria-disabled", "true");

    row.click();
    expect(&menu).to_have_count(0);
    expect_asked_once(&page, Asked::Resume, PROJECT_ID);

    let menu = open_card_menu(&page, "Executing");
    expect(&session_row(&menu)).to_have_text("Pause session");
}

fn refused_in_done() {
    let page = launch(Task {
        lane: "Done",
        ..PAUSED
    });
    let menu = open_card_menu(&page, "Done");
    expect(&session_row(&menu)).to_have_text("Resume session");
    expect_refused(&page, &menu);
}

fn no_row_without_a_session() {
    let page = launch(Task {
        lane: "To Do",
        session: false,
        ..RUNNING
    });
    let menu = open_card_menu(&page, "To Do");
    expect(&menu.get_by_test_id("context-edit-task")).to_be_visible();
    expect(&session_row(&menu)).to_have_count(0);
}

/// The core takes the session off the task before it stops the agent. So a pause that fails has changed the task all the same, and the
/// board has to be read again.
fn pause_that_fails_late() {
    let page = launch(RUNNING);
    fail_suspend_after_commit(&page, "PTY did not stop after the pause committed");
    let menu = open_card_menu(&page, "Executing");
    // As late as possible, so that what the start reads is not counted.
    forget_call_counts(&page);
    session_row(&menu).click();

    let toast = page
        .get_by_test_id("toast")
        .having_text("Couldn't pause session");
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("PTY did not stop after the pause committed.");
    assert_eq!(calls(&page, Asked::Suspend), once(PROJECT_ID));
    poll(|| board_reads(&page)).until(|reads| *reads > 0);
}

/// A board that was left is kept, and shown again without reading it. A pause that ends in the meantime has to throw the kept one away,
/// or the task still has its old session when the user comes back.
fn pause_after_leaving() {
    let page = launch(RUNNING);
    visit_other_board_and_back(&page);
    hold_next_suspend(&page);
    session_row(&open_card_menu(&page, "Executing")).click();
    poll(|| is_suspend_held(&page)).to_be(true);

    // The name says which board is open, because the mock shows a task without a project on each of them.
    let name = page.get_by_test_id("titlebar-project-name");
    switch_to_project(&page, OTHER_PROJECT_ID);
    expect(&name).to_have_text("Monitor Writes Other");
    release_suspend(&page);
    expect_asked_once(&page, Asked::Suspend, PROJECT_ID);

    forget_call_counts(&page);
    switch_to_project(&page, PROJECT_ID);
    expect(&name).to_have_text("Monitor Writes Test");
    poll(|| board_reads(&page)).until(|reads| *reads > 0);
}

fn pause_from_a_monitor_row() {
    let page = launch(Task {
        other_project: true,
        ..RUNNING
    });
    open_monitor(&page);
    let menu = open_row_menu(&page, TASK);
    session_row(&menu).click();
    expect(&menu).to_have_count(0);
    expect_asked_once(&page, Asked::Suspend, OTHER_PROJECT_ID);
}

fn refused_when_archived() {
    let page = launch(Task {
        lane: "Done",
        archived: true,
        ..PAUSED
    });
    open_monitor(&page);
    let menu = open_row_menu(&page, TASK);
    expect_refused(&page, &menu);
}

fn pause_from_a_monitor_window() {
    let page = launch(Task {
        other_project: true,
        ..RUNNING
    });
    open_monitor(&page);
    page.get_by_test_id("monitor-page")
        .locator(&format!(r#"[data-session-id="{}"]"#, session_id_of(TASK)))
        .get_by_test_id("monitor-card-title")
        .click();
    let window = page.locator(r#"#monitor-detail-layer-root [data-testid^="window-frame-"]"#);
    expect(&window).to_have_count(1);

    window.get_by_test_id("header-toggle-session-btn").click();
    expect_asked_once(&page, Asked::Suspend, OTHER_PROJECT_ID);
}
