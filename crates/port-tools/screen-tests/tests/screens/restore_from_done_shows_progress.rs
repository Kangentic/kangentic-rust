//! A task that comes back from Done says what goes on until its agent runs, on its card and in its window.
//!
//! In that time it still has its old session, which is suspended. The card once said Paused, and the window offered to resume, or
//! showed the terminal of the old session.
use serde_json::{Value, json};

use crate::app::wait_for_sessions;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

use super::move_to_done_confirm::dragging::{lane, one_card};

pub const FILE: File = File::free(&[
    (
        "Restore from Done reports progress on both surfaces > the card shows the spawn label instead of Paused",
        card,
    ),
    (
        "Restore from Done reports progress on both surfaces > the detail shows the launch overlay, not the dead terminal and not a Resume button",
        detail,
    ),
]);

const LABEL: &str = "Creating worktree...";

/// The board with a task that is back in Executing. Its new agent has not started.
#[track_caller]
fn launch() -> Page {
    let page = OneAgent {
        session: json!({ "status": "suspended", "agentSessionId": "agent-one" }),
        without_session: false,
        size: Some((1600, 1000)),
        ..one_card(json!({ "branch_name": "feature/restore-progress" }))
    }
    .launch();
    wait_for_sessions(&page);
    lane(&page, "Executing").wait_visible(15_000);
    page
}

/// What the core tells while it makes the work tree again.
#[track_caller]
fn tell_progress(page: &Page) {
    page.evaluate_with(
        "([task, label]) => {
          const store = window.__zustandStores.session;
          store.setState({ spawnProgress: { ...store.getState().spawnProgress, [task]: label } });
        }",
        [TASK, LABEL],
    );
}

fn card() {
    let page = launch();
    let card = page.locator(&format!(r#"[data-task-id="{TASK}"]"#));
    expect(&card).timeout(10_000).to_be_visible();
    expect(&card).to_contain_text("Paused");
    tell_progress(&page);
    expect(&card).timeout(5_000).to_contain_text(LABEL);
    expect(&card).not().to_contain_text("Paused");
}

fn detail() {
    let page = launch();
    page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().setDetailTaskId(id); }",
        TASK,
    );
    let window_of_task = || {
        page.evaluate_with(
            "(id) => {
              const { windows } = window.__zustandStores.window.getState();
              return Object.values(windows).find((one) => one.anchor === id)?.id ?? null;
            }",
            TASK,
        )
    };
    let window = poll(window_of_task)
        .timeout(5_000)
        .until(|id| *id != Value::Null);
    let window = window.as_str().expect("the id of a window is a text");
    let frame = page.locator(&format!(r#"[data-testid="window-frame-{window}"]"#));
    frame
        .locator(r#"[data-testid="task-detail-dialog"]"#)
        .wait_visible(5_000);

    let resume = frame.locator(r#"button:has-text("Resume session")"#);
    expect(&resume).to_be_visible();
    tell_progress(&page);
    expect(&frame).timeout(5_000).to_contain_text(LABEL);
    expect(&resume).to_have_count(0);
    expect(&frame.locator(".xterm")).to_have_count(0);
}
