//! A task's window comes back from the backlog with its agent's text in the width of the terminal. A full-screen agent's text that is
//! written in another width stays broken over the wrong lines until the agent draws again.
use serde_json::{Value, json};

use crate::counted::present;
use crate::expect::poll;
use crate::layout_change::{TerminalEvent, read_terminal_trace};
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Reveal replay writes at the grid width > a Board -> Backlog -> Board round trip fits on the renderer it keeps",
    comes_back_in_its_width,
)]);

const LANE: &str = r#"[data-swimlane-name="Code Review"]"#;
const TITLE: &str = "Reveal Grid Width Task";

/// What the page noted about this terminal, the oldest first.
#[track_caller]
fn trace(page: &Page) -> Vec<TerminalEvent> {
    let events = [
        "fit",
        "replay-write",
        "replay-done",
        "terminal-reveal",
        "webgl-suspend",
        "webgl-resume",
    ];
    let mut trace = read_terminal_trace(page, 0, &events);
    trace.retain(|one| one.session_id.as_deref() == Some(SESSION));
    trace
}

fn count_of(trace: &[TerminalEvent], event: &str) -> usize {
    trace.iter().filter(|one| one.event == event).count()
}

fn last_place(trace: &[TerminalEvent], event: &str) -> Option<usize> {
    trace.iter().rposition(|one| one.event == event)
}

/// The board with a running task in Code Review. WebGL stays on, unlike in most tests of terminals: a parked terminal gives its WebGL
/// away and draws with text for a while, whose letters are wider. That is what this is about, so nothing here can read the terminal's text.
#[track_caller]
fn launch() -> Page {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "title": TITLE,
            "description": "Task used to verify the reveal replay writes at the grid width",
            "worktree_path": "/mock/worktrees/reveal-grid-width",
            "branch_name": "feature/reveal-grid-width",
            "base_branch": "main",
            "use_worktree": null,
        }),
        ..OneAgent::default()
    }
    .launch();
    page.locator(LANE).wait_visible(15_000);
    page
}

fn comes_back_in_its_width() {
    set_timeout(45_000);
    let page = launch();
    // The usual stand-in has no earlier text, and then the terminal writes nothing when it comes back.
    page.evaluate_with(
        r"(session) => {
          window.__zustandStores.session.getState().markFirstOutput(session);
          window.electronAPI.sessions.getScrollback = async () => 'REVEAL-GRID-WIDTH-FRAME\r\n';
        }",
        SESSION,
    );
    page.locator(LANE)
        .locator(&format!("text={TITLE}"))
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    dialog
        .locator(".xterm-helper-textarea")
        .first()
        .wait_attached(10_000);

    // The first writing ends before the window goes, so that only the one of the way back is left to come.
    poll(|| count_of(&trace(&page), "replay-done"))
        .timeout(15_000)
        .until(|done| *done > 0);
    let mounted = trace(&page);
    let mounted_columns = last_place(&mounted, "replay-done")
        .and_then(|place| mounted[place].detail["cols"].as_u64());
    assert!(
        mounted_columns.is_some_and(|columns| columns > 10),
        "the first writing has no width: {mounted_columns:?}"
    );
    // The terminal opens twice, in the panel and then in the window. The last one is the window's.
    let mounted_width = mounted
        .iter()
        .rfind(|one| one.event == "fit" && one.detail["phase"] == "initial")
        .map_or(Value::Null, |fit| fit.detail["hostWidth"].clone());
    let reveals = count_of(&mounted, "terminal-reveal");

    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("view-toggle-board").click();
    poll(|| count_of(&trace(&page), "terminal-reveal"))
        .timeout(15_000)
        .until(|seen| *seen > reveals);
    poll(|| {
        let trace = trace(&page);
        let revealed = last_place(&trace, "terminal-reveal").unwrap_or_default();
        count_of(&trace[revealed..], "replay-done") > 0
    })
    .timeout(15_000)
    .to_be(true);

    let trace = trace(&page);
    let events: Vec<&str> = trace.iter().map(|one| one.event.as_str()).collect();
    let revealed = last_place(&trace, "terminal-reveal");
    let suspended = last_place(&trace, "webgl-suspend");
    let resumed = last_place(&trace, "webgl-resume");
    // Without this nothing below would say anything.
    assert!(
        suspended.is_some(),
        "the terminal never gave its WebGL away, or this computer has none: {events:?}"
    );
    assert!(resumed > suspended, "it never got it back: {events:?}");
    // So it takes its width with the letters it keeps.
    assert!(resumed < revealed, "it got it back too late: {events:?}");

    let after = &trace[revealed.unwrap_or_default()..];
    let fit = present(
        after
            .iter()
            .find(|one| one.event == "fit" && one.detail["phase"] == "reload-initial"),
        "fit on the way back",
    );
    assert_eq!(fit.detail["applied"], true, "the old width stayed");
    // The window itself is as wide as before. The columns are not compared, because the width of the letters is in them.
    assert_eq!(fit.detail["hostWidth"], mounted_width);

    let find = |event: &str| after.iter().find(|one| one.event == event);
    let done = present(find("replay-done"), "end of the writing on the way back");
    let write = present(find("replay-write"), "writing on the way back");
    assert_eq!(
        write.detail["cols"], done.detail["cols"],
        "the text was written in one width, and the terminal ended in another"
    );
    assert_eq!(done.detail["widthReason"], "width-held");
}
