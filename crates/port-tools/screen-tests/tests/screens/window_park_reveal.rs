//! A task window that is open while the user looks at the backlog. Its terminal takes nothing in then, and is drawn again from the saved
//! output when the user comes back. Without this it comes back empty, with lines twice, or with a session that has ended.
//!
//! A terminal draws on a canvas, so its text is read as a person takes it: a drag over all of it, Ctrl+C, and what was copied.
use serde_json::json;

use crate::app::{mark_first_output, settle_frames, wait_for_sessions};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;
use crate::terminal::fire_session_data;

pub const FILE: File = File::free(&[
    (
        "Parked window: PTY drop while parked, scrollback catch-up on reveal > backlog-parked terminal drops live bytes and repaints from scrollback on reveal",
        drops_and_catches_up,
    ),
    (
        "Parked window: what happened to its session while it was hidden > a session started again behind Backlog is the one the window shows",
        started_again_while_hidden,
    ),
    (
        "Parked window: what happened to its session while it was hidden > a session paused behind Backlog leaves a window that offers to resume it",
        paused_while_hidden,
    ),
    (
        "Parked window: board session resolved by anchor, not the stale window field > a respawned session parks/focuses by its live id, ignoring the window store's stale captured sessionId",
        started_again_while_open,
    ),
]);

const INITIAL: &str = "INITIAL-SCROLLBACK-FRAME";
const CAUGHT_UP: &str = "CAUGHT-UP-WHILE-PARKED";
const LIVE: &str = "LIVE-BYTES-WHILE-PARKED";

/// A board with a task in Code Review whose agent runs.
#[track_caller]
fn launch() -> Page {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({ "base_branch": "main" }),
        ..OneAgent::default()
    }
    .launch();
    wait_for_sessions(&page);
    page
}

fn window(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

#[track_caller]
fn open_task(page: &Page) {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=The one task")
        .first()
        .click();
}

/// Goes to the backlog. The window stays, and cannot be seen.
#[track_caller]
fn hide(page: &Page) {
    page.get_by_test_id("view-toggle-backlog").click();
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
    expect(&window(page)).to_be_attached();
}

#[track_caller]
fn open_and_hide(page: &Page) {
    open_task(page);
    expect(&window(page).locator(".xterm-helper-textarea").first())
        .timeout(10_000)
        .to_be_attached();
    hide(page);
}

#[track_caller]
fn back_to_the_board(page: &Page) {
    page.get_by_test_id("view-toggle-board").click();
}

/// The core gives this out as all that the session has said.
#[track_caller]
fn save_output(page: &Page, session: &str, output: &str) {
    page.evaluate_with(
        "([session, output]) => {
          window.electronAPI.sessions.getScrollback = async (asked) => (asked === session ? output : '');
        }",
        [session, output],
    );
}

/// The text that the terminal shows. Nothing for an empty one.
#[track_caller]
fn read_screen(page: &Page) -> String {
    let screen = window(page).locator(".xterm-screen").first();
    let Some(area) = screen.try_bounding_box() else {
        return String::new();
    };
    page.evaluate("() => { window.electronAPI.clipboard.__writeTextCalls.length = 0; }");
    page.mouse_move(area.x + 2.0, area.y + 2.0);
    page.mouse_down();
    page.mouse_move_in(area.right() - 2.0, area.bottom() - 2.0, 4);
    page.mouse_up();
    page.press("Control+c");
    settle_frames(page, 2);
    page.read(
        "() => window.electronAPI.clipboard.__writeTextCalls.join('')",
        (),
    )
}

/// Waits until the terminal shows this, and gives back all that it shows then.
#[track_caller]
fn wait_for_words(page: &Page, words: &str) -> String {
    poll(|| read_screen(page))
        .timeout(10_000)
        .until(|text| text.contains(words))
}

/// Waits until the page has asked the core for the output of this session, or for that of others only.
#[track_caller]
fn wait_until_followed(page: &Page, session: &str, is_followed: bool) {
    let last = || -> Option<Vec<String>> {
        page.read(
            "() => window.electronAPI.sessions.__setFocusedCalls.at(-1) ?? null",
            (),
        )
    };
    poll(last).until(|sessions| {
        sessions
            .as_ref()
            .is_some_and(|ids| ids.iter().any(|id| id == session) == is_followed)
    });
}

/// Starts the session of the task again, as Resume does. Gives back the id of the new one.
#[track_caller]
fn resume(page: &Page) -> String {
    page.read(
        "async (task) => (await window.__zustandStores.session.getState().resumeSession(task)).id",
        TASK,
    )
}

fn drops_and_catches_up() {
    let page = launch();
    mark_first_output(&page, SESSION);
    save_output(&page, SESSION, &format!("{INITIAL}\r\n"));
    open_task(&page);
    window(&page).wait_visible(5_000);
    window(&page)
        .locator(".xterm-helper-textarea")
        .first()
        .wait_attached(10_000);
    wait_for_words(&page, INITIAL);

    hide(&page);
    wait_until_followed(&page, SESSION, false);

    // The core sends nothing now, but something can still be on its way. The terminal must not take it in. The core keeps all of it.
    fire_session_data(&page, SESSION, &format!("{LIVE}\r\n"));
    save_output(&page, SESSION, &format!("{INITIAL}\r\n{CAUGHT_UP}\r\n"));

    back_to_the_board(&page);
    expect(&window(&page)).to_be_visible();
    let text = wait_for_words(&page, CAUGHT_UP);
    assert!(!text.contains(LIVE), "{text}");
    assert_eq!(text.matches(INITIAL).count(), 1, "{text}");
    wait_until_followed(&page, SESSION, true);
}

fn started_again_while_hidden() {
    let page = launch();
    mark_first_output(&page, SESSION);
    open_and_hide(&page);

    // Each session has its own saved output.
    page.evaluate_with(
        r"(before) => {
          window.electronAPI.sessions.getScrollback = async (asked) =>
            (asked === before ? 'SCREEN-OF-THE-OLD-SESSION\r\n' : 'SCREEN-OF-THE-NEW-SESSION\r\n');
        }",
        SESSION,
    );
    let session = resume(&page);
    mark_first_output(&page, &session);
    assert_ne!(session, SESSION);

    back_to_the_board(&page);
    let text = wait_for_words(&page, "SCREEN-OF-THE-NEW-SESSION");
    assert!(!text.contains("SCREEN-OF-THE-OLD-SESSION"), "{text}");
}

fn paused_while_hidden() {
    let page = launch();
    open_and_hide(&page);
    page.evaluate_with(
        "async (task) => { await window.__zustandStores.session.getState().suspendSession(task); }",
        TASK,
    );

    back_to_the_board(&page);
    let window = window(&page);
    let resume = window.get_by_role(&Role::named("button", "Resume session"));
    expect(&resume.first()).to_be_visible();
    expect(&window.locator(".xterm-screen")).to_have_count(0);
}

/// The window keeps the session that it was opened with. What is hidden and shown again has to be the one that runs now.
fn started_again_while_open() {
    let page = launch();
    open_task(&page);
    window(&page).wait_visible(5_000);
    wait_until_followed(&page, SESSION, true);

    let session = resume(&page);
    assert_ne!(session, SESSION);
    wait_until_followed(&page, &session, true);
    // If the window knew the new one, the rest would show nothing.
    let kept = page.evaluate_with(
        "(task) => Object.values(window.__zustandStores.window.getState().windows)
          .find((one) => one.anchor === task)?.sessionId",
        TASK,
    );
    assert_eq!(kept, SESSION);

    save_output(&page, &session, &format!("{INITIAL}\r\n"));
    mark_first_output(&page, &session);
    fire_session_data(&page, &session, "LIVE-FROM-THE-NEW-SESSION\r\n");
    wait_for_words(&page, "LIVE-FROM-THE-NEW-SESSION");

    hide(&page);
    wait_until_followed(&page, &session, false);
    fire_session_data(&page, &session, &format!("{LIVE}\r\n"));
    save_output(&page, &session, &format!("{CAUGHT_UP}\r\n"));

    back_to_the_board(&page);
    expect(&window(&page)).to_be_visible();
    let text = wait_for_words(&page, CAUGHT_UP);
    assert!(!text.contains(LIVE), "{text}");
    wait_until_followed(&page, &session, true);
}
