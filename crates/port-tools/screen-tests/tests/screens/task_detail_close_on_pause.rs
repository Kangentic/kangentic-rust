//! Who pauses an agent is done with the task for now, so its window closes by itself. Without this it stays open on a question to resume.
//! Or it closes when nobody asked for it, because a column, a command or a restart can pause an agent too.
//!
//! The window goes at once. The agent can take seconds to end.
use serde_json::{Value, json};

use crate::board::{let_any_close_finish, open_also};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "pausing from the header button closes the detail window",
        from_the_header,
    ),
    (
        "pausing releases the terminal-ownership claim so the bottom panel can reclaim it",
        gives_the_terminal_back,
    ),
    (
        "the window closes without waiting for the suspend to resolve",
        does_not_wait,
    ),
    (
        "the closing window never flashes the pause/resume prompt or blanks the terminal",
        keeps_its_terminal,
    ),
    (
        "closing an already-suspended window keeps its Resume prompt, never a terminal or a blank panel",
        keeps_its_prompt,
    ),
    (
        "pausing from the kebab menu closes the detail window",
        from_the_menu,
    ),
    (
        "pausing a tiled pane reconciles the layout exactly like the X button",
        half_of_the_screen,
    ),
    (
        "a suspend through the store action alone does NOT close the window",
        paused_by_a_command,
    ),
    (
        "a session that becomes suspended without a gesture does NOT close the window",
        paused_by_nobody,
    ),
    (
        "a failed suspend still closes the window but surfaces the error",
        failed_pause,
    ),
]);

const PAUSE: &str = r#"button[aria-label="Pause session"]"#;
const RESUME: &str = r#"button:has-text("Resume session")"#;
const CLOSE: &str = r#"[data-testid="task-detail-close"]"#;

/// Two tasks in Executing. The agent of the first is `running` or `suspended`, and that of the second runs.
#[track_caller]
fn launch(status: &str) -> Page {
    OneAgent {
        lane: Some("Executing"),
        activity: Some("idle"),
        session: json!({ "status": status }),
        after: include_str!("seeds/task_detail_close_on_pause.js").to_owned(),
        ..OneAgent::default()
    }
    .launch()
}

fn windows(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

/// Opens the window of the first task and waits until it has this.
#[track_caller]
fn open_until(page: &Page, part: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{TASK}"]"#)).click();
    let window = windows(page);
    expect(&window).timeout(10_000).to_be_visible();
    expect(&window.locator(part))
        .timeout(10_000)
        .to_be_visible();
    window
}

/// The same, for an agent that runs. The button is called "Pause session" already while the agent waits for its turn.
#[track_caller]
fn open_running(page: &Page) -> Locator {
    open_until(
        page,
        r#"[data-testid="header-toggle-session-btn"][data-session-state="active"]"#,
    )
}

/// Keeps the page from asking the core whether the session really is paused, which would set it right again.
#[track_caller]
fn leave_paused(page: &Page) {
    page.evaluate("() => { window.electronAPI.sessions.reconcile = async () => null; }");
}

#[track_caller]
fn watch_kills(page: &Page) {
    page.evaluate(
        "() => {
          window.__killCalls = [];
          window.electronAPI.sessions.kill = async (session) => { window.__killCalls.push(session); };
        }",
    );
}

/// The agent can go on later: it was paused, and nobody ended it.
#[track_caller]
fn expect_paused(page: &Page) {
    let status = page.evaluate_with(
        "(task) => window.__zustandStores.session.getState().sessions.find((one) => one.taskId === task)?.status",
        TASK,
    );
    assert_eq!(status, "suspended");
    assert_eq!(page.evaluate("() => window.__killCalls"), json!([]));
}

fn from_the_header() {
    let page = launch("running");
    let window = open_running(&page);
    watch_kills(&page);
    window.locator(PAUSE).click();
    expect(&window).timeout(10_000).to_be_hidden();
    expect_paused(&page);
}

/// Only one place shows a terminal. The panel at the bottom gets it when the window is gone.
fn gives_the_terminal_back() {
    let page = launch("running");
    let window = open_running(&page);
    let has_terminal = || {
        let sessions: Vec<String> = page.read(
            "() => window.__zustandStores.session.getState().dialogSessionIds",
            (),
        );
        sessions.iter().any(|session| session == SESSION)
    };
    poll(has_terminal).timeout(10_000).to_be(true);

    window.locator(PAUSE).click();
    expect(&window).timeout(10_000).to_be_hidden();
    poll(has_terminal).timeout(10_000).to_be(false);
}

fn does_not_wait() {
    let page = launch("running");
    let window = open_running(&page);
    page.evaluate(
        "() => {
          window.electronAPI.sessions.suspend = () => new Promise((resolve) => setTimeout(resolve, 2500));
        }",
    );
    window.locator(PAUSE).click();
    // Well below the time that the agent takes, and well above that of the animation.
    expect(&window).timeout(1_500).to_be_hidden();
}

/// Clicks a button of the window and looks at each frame until the window is gone. Gives back which words about a pause came up, and what
/// the window showed: `prompt`, `terminal`, `both`, `nothing` or `gone`, each time it changed.
#[track_caller]
fn watch_close(page: &Page, button: &str) -> (Vec<String>, Vec<String>) {
    page.read(
        r#"async (button) => {
          const find = () => document.querySelector('[data-testid="task-detail-dialog"]');
          const has = (words) => find()?.textContent.includes(words) ?? false;
          const words = new Set();
          const readWords = () => ['Resume session', 'Pausing agent'].filter(has).forEach((one) => words.add(one));
          const observer = new MutationObserver(readWords);
          observer.observe(document.body, { childList: true, subtree: true, characterData: true });

          const seen = [];
          const look = () => {
            readWords();
            const hasPrompt = has('Resume session');
            const hasTerminal = !!find()?.querySelector('.xterm');
            let shown = 'nothing';
            if (!find()) shown = 'gone';
            else if (hasPrompt) shown = hasTerminal ? 'both' : 'prompt';
            else if (hasTerminal) shown = 'terminal';
            if (seen.at(-1) !== shown) seen.push(shown);
          };
          look();
          find().querySelector(button).click();
          const start = performance.now();
          do {
            look();
            await new Promise((resolve) => requestAnimationFrame(resolve));
          } while (find() && performance.now() - start < 2000);
          look();
          observer.disconnect();
          return [[...words], seen];
        }"#,
        button,
    )
}

/// The window is there for a moment while it fades, and the agent counts as paused already.
fn keeps_its_terminal() {
    let page = launch("running");
    let window = open_running(&page);
    // It comes a frame after the button.
    window.locator(".xterm").first().wait_visible(10_000);

    let (words, seen) = watch_close(&page, PAUSE);
    assert!(words.is_empty(), "it said {words:?}");
    let has_lost_it = seen.iter().any(|one| one == "prompt" || one == "nothing");
    assert!(!has_lost_it, "{seen:?}");
    expect(&window).timeout(10_000).to_be_hidden();
}

fn keeps_its_prompt() {
    let page = launch("suspended");
    leave_paused(&page);
    let window = open_until(&page, RESUME);

    let (_, seen) = watch_close(&page, CLOSE);
    assert!(!seen.iter().any(|one| one == "terminal"), "{seen:?}");
    assert!(!seen.iter().any(|one| one == "nothing"), "{seen:?}");
    expect(&window).timeout(10_000).to_be_hidden();
}

fn from_the_menu() {
    let page = launch("running");
    let window = open_running(&page);
    watch_kills(&page);
    window.locator(r#"button[aria-label="Actions"]"#).click();
    // The menu lies outside of the window.
    let pause = page.get_by_test_id("toggle-session-btn");
    expect(&pause).to_be_visible();
    pause.click();
    expect(&window).timeout(10_000).to_be_hidden();
    expect_paused(&page);
}

/// What the app knows of its windows.
#[track_caller]
fn layout(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const { windows, tileTree, tileTreeRect } = window.__zustandStores.window.getState();
          const states = Object.values(windows).map((one) => one.state).sort();
          return { count: states.length, states, hasTileTree: tileTree !== null, tileRect: tileTreeRect };
        }",
    )
}

/// Puts the windows of both tasks side by side, and closes one and then the other with this button. Gives back the layout after each.
#[track_caller]
fn tile_and_close(page: &Page, button: &str) -> [Value; 2] {
    open_running(page);
    open_also(page, "task-two");
    let windows = windows(page);
    expect(&windows).to_have_count(2);

    // This is what a drag to the edge of a window ends in.
    page.evaluate(
        "() => {
          const { windows, dockIntoWindow } = window.__zustandStores.window.getState();
          const [first, second] = Object.keys(windows);
          dockIntoWindow(second, first, 'right');
        }",
    );
    poll(|| layout(page)["states"].clone()).to_be(json!(["tiled", "tiled"]));

    windows
        .having_text("Second Pane Task")
        .locator(button)
        .click();
    expect(&windows).to_have_count(1);
    let after_one = layout(page);

    windows.locator(button).click();
    expect(&windows).to_have_count(0);
    [after_one, layout(page)]
}

fn half_of_the_screen() {
    set_timeout(45_000);
    let page = launch("running");
    let by_the_cross = tile_and_close(&page, CLOSE);
    let by_a_pause = tile_and_close(&page, PAUSE);
    assert_eq!(by_a_pause, by_the_cross);
    assert_eq!(by_a_pause[1]["count"], 0);
    assert_eq!(by_a_pause[1]["hasTileTree"], false);
}

/// A command from the menu of the window pauses the agent this way too, and starts it again.
fn paused_by_a_command() {
    let page = launch("running");
    let window = open_running(&page);
    page.evaluate_with(
        "async (task) => { await window.__zustandStores.session.getState().suspendSession(task); }",
        TASK,
    );
    expect(&window.locator(RESUME))
        .timeout(10_000)
        .to_be_visible();
    let_any_close_finish(&page);
    expect(&window).to_be_visible();
}

/// This is how a move to another column or a restart looks to the page: the state is another one, and nobody clicked.
fn paused_by_nobody() {
    let page = launch("running");
    let window = open_running(&page);
    leave_paused(&page);
    page.evaluate_with(
        "(task) => {
          const { session } = window.__zustandStores;
          const sessions = session.getState().sessions
            .map((one) => (one.taskId === task ? { ...one, status: 'suspended' } : one));
          session.setState({ sessions, _sessionByTaskId: new Map(sessions.map((one) => [one.taskId, one])) });
        }",
        TASK,
    );
    expect(&window.locator(RESUME))
        .timeout(10_000)
        .to_be_visible();
    let_any_close_finish(&page);
    expect(&window).to_be_visible();
}

fn failed_pause() {
    let page = launch("running");
    let window = open_running(&page);
    page.evaluate(
        "() => {
          window.electronAPI.sessions.suspend = async () => { throw new Error('PTY refused to stop'); };
        }",
    );
    window.locator(PAUSE).click();
    let toast = page
        .get_by_test_id("toast")
        .having_text("Couldn't pause session");
    expect(&toast).timeout(10_000).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text("PTY refused to stop.");
    expect(&window).timeout(10_000).to_be_hidden();
}
