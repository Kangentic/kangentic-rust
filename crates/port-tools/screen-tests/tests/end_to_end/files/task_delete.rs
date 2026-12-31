//! A user can put a task away or delete it whatever its agent does: while it runs, after it ended, while it waits for its turn, and when
//! there never was one. Without this a card stays that nobody can remove, or an agent starts for a task that is gone.
use std::rc::Rc;

use crate::agents::Desk;
use crate::board::{
    column_id, create_task, drag_task, is_archived, move_task, session_on_card, task_id,
    wait_for_board,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::{File, shared};
use crate::sessions::{Row, kill, sessions, wait_for_task_session};

pub const FILE: File = File::sharing(&[
    (
        "Task Delete > archive task with active session from detail dialog",
        archives_one_that_runs,
    ),
    (
        "Task Delete > archive task with exited session from detail dialog",
        archives_one_that_ended,
    ),
    (
        "Task Delete > a deleted task is gone, one whose session waits in the queue and one that never had a session",
        deletes_one_that_waits_and_one_without_an_agent,
    ),
]);

/// The program with its board in view, whatever the case before left open.
fn desk() -> Rc<Desk> {
    let desk = shared(|| Desk::start("task-delete", &["claude"], "default"));
    desk.page.press("Escape");
    wait_for_board(&desk.page);
    desk
}

/// Makes a task and drags it to Code Review, where its agent starts. Gives back the task and its session.
fn start_by_mouse(page: &Page, title: &str) -> (String, String) {
    create_task(page, title, "Is put away later");
    let task = task_id(page, title);
    drag_task(page, title, "Code Review");
    let column = page.locator("[data-swimlane-name=\"Code Review\"]");
    expect(&column.locator(&format!("text={title}")).first()).to_be_visible();
    // Until the picture that followed the mouse is gone there are two cards of the task, and a click opens two windows.
    expect(&page.locator(".drag-overlay"))
        .timeout(2_000)
        .to_have_count(0);
    let session = wait_for_task_session(page, &task, 15_000);
    poll(|| session_on_card(page, &task)).to_be(Some(session.clone()));
    (task, session)
}

fn open_window(page: &Page, title: &str) -> Locator {
    page.locator("[data-testid=\"swimlane\"]")
        .locator(&format!("text={title}"))
        .first()
        .click();
    let window = page.locator("[data-testid=\"task-detail-dialog\"]");
    window.wait_visible(10_000);
    window
}

/// Puts a task away through the menu of its window.
fn archive_in_window(page: &Page, title: &str) {
    let window = open_window(page, title);
    let menu = window.locator("button[aria-label=\"Actions\"]");
    menu.wait_visible(10_000);
    menu.click();
    // The menu hangs on the page itself and not in the window.
    let archive = page.locator("button").having_text(pattern("^Archive$", ""));
    archive.wait_visible(10_000);
    archive.click();
    wait_for_board(page);
}

/// The cards with this title in every column but Done, which lists what was put away.
fn cards_at_work(page: &Page, title: &str) -> Locator {
    page.locator("[data-testid=\"swimlane\"]:not([data-swimlane-name=\"Done\"])")
        .locator(&format!("text={title}"))
}

/// The session that a task's card belongs to.
fn session_of_card(page: &Page, task: &str) -> Option<Row> {
    let session = session_on_card(page, task)?;
    sessions(page).into_iter().find(|row| row.id == session)
}

fn runs_or_waits(row: &Row) -> bool {
    row.status == "running" || row.status == "queued"
}

/// How many agents may run at once.
fn set_limit(page: &Page, limit: u32) {
    page.evaluate_with(
        "async (limit) => {
          const config = await window.electronAPI.config.get();
          config.agent.maxConcurrentSessions = limit;
          await window.electronAPI.config.set(config);
        }",
        limit,
    );
}

fn archives_one_that_runs() {
    let desk = desk();
    let page = &desk.page;
    let title = "Archived at work";
    let (task, _) = start_by_mouse(page, title);
    // The card shows this once the page knows that the agent runs. A window that opens before it is one for editing.
    let card = page.locator(&format!("[data-task-id=\"{task}\"]"));
    card.locator("[data-testid=\"usage-bar\"]")
        .wait_visible(10_000);
    archive_in_window(page, title);
    // The agent is given time to end before the task is put away.
    poll(|| is_archived(page, &task)).to_be(true);
    expect(&cards_at_work(page, title)).to_have_count(0);
}

fn archives_one_that_ended() {
    let desk = desk();
    let page = &desk.page;
    let title = "Archived when over";
    let (_, session) = start_by_mouse(page, title);
    kill(page, &session);
    // By its own id, because a card that lost its session would say nothing of one that still runs.
    let runs = || {
        let mut rows = sessions(page).into_iter();
        rows.any(|row| row.id == session && row.status == "running")
    };
    poll(runs).to_be(false);
    archive_in_window(page, title);
    expect(&cards_at_work(page, title)).to_have_count(0);
}

fn deletes_one_that_waits_and_one_without_an_agent() {
    let desk = desk();
    let page = &desk.page;
    // What the other cases left would take the only place.
    for row in sessions(page).iter().filter(|row| runs_or_waits(row)) {
        kill(page, &row.id);
    }
    poll(|| {
        sessions(page)
            .iter()
            .filter(|row| runs_or_waits(row))
            .count()
    })
    .to_be(0);
    set_limit(page, 1);
    let [first, second] = ["Has the only place", "Waits for the place"].map(|title| {
        create_task(page, title, "One of two");
        task_id(page, title)
    });
    let planning = column_id(page, "Planning");
    move_task(page, &first, &planning);
    let first_session = wait_for_task_session(page, &first, 15_000);
    move_task(page, &second, &planning);
    let waiting = poll(|| session_of_card(page, &second))
        .timeout(10_000)
        .until(|row| row.as_ref().is_some_and(|row| row.status == "queued"))
        .expect("the session that waits");

    page.evaluate_with("(id) => window.electronAPI.tasks.delete(id)", &second);
    wait_for_board(page);
    let is_there = || {
        page.read::<bool>(
            "async (id) => (await window.electronAPI.tasks.list()).some((task) => task.id === id)",
            &second,
        )
    };
    poll(is_there).to_be(false);
    // It neither waits any more nor started without its task. One that was ended can still be in the list.
    let left = sessions(page);
    let mut same = left.iter().filter(|row| row.id == waiting.id);
    assert!(!same.any(runs_or_waits), "{left:?}");
    let status = session_of_card(page, &first).map(|row| row.status);
    assert_eq!(status.as_deref(), Some("running"));
    set_limit(page, 5);
    kill(page, &first_session);

    // A task that never had an agent has the button in its window.
    let title = "Never had an agent";
    create_task(page, title, "Stays in To Do");
    open_window(page, title)
        .locator("button:has-text(\"Delete\")")
        .click();
    let question = page
        .locator(".fixed.inset-0")
        .having_text("This action cannot be undone.");
    question.wait_visible(3_000);
    question.locator("button:has-text(\"Delete\")").click();
    wait_for_board(page);
    let cards = page
        .locator("[data-testid=\"swimlane\"]")
        .locator(&format!("text={title}"));
    expect(&cards).to_have_count(0);
}
