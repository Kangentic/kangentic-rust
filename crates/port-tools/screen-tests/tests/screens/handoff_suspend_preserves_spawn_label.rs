//! An agent that starts anew in the same column, for another model or another agent, says so all the time in between.
//!
//! The core sets the words for it first and then tells that the session is suspended. That second message once took the words away
//! again, and for seconds the card said Paused and the detail offered to resume. So the message comes here the way the core sends it.
use serde_json::json;

use crate::app::{open_app, wait_for_sessions};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "A same-column respawn keeps its label through the suspend push > the card shows the respawn label through the suspend push, never Paused",
        card,
    ),
    (
        "A same-column respawn keeps its label through the suspend push > the detail shows the launch overlay through the suspend push, never a Resume button",
        detail,
    ),
]);

const TASK: &str = "task-handoff-suspend";
const LABEL: &str = "Switching model...";

/// The board with a task whose agent runs.
#[track_caller]
fn launch() -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let seed = include_str!("seeds/handoff_suspend_preserves_spawn_label.js");
    let page = open_app(&how, &[seed]);
    page.wait_for_selector("text=Kangentic", 15_000);
    wait_for_sessions(&page);
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(15_000);
    page
}

/// What the core does to start an agent anew: it sets the words while the session still runs, and then tells that it is suspended.
///
/// The detail then asks the core for the session. The mock would answer with the one that still runs, because it only passes the
/// message on, and that would take the words away. The core has no such session any more, so here the answer is none.
#[track_caller]
fn suspend_for_respawn(page: &Page) {
    page.evaluate_with(
        "({ task, label }) => {
          window.electronAPI.sessions.reconcile = async () => null;
          const store = window.__zustandStores.session;
          store.setState({ spawnProgress: { ...store.getState().spawnProgress, [task]: label } });
          window.__mockFireStatus('session-handoff-suspend', {
            id: 'session-handoff-suspend', taskId: task, projectId: '', pid: null, status: 'suspended',
            shell: 'pwsh', cwd: '/mock/handoff-suspend-test', startedAt: new Date().toISOString(),
            exitCode: null, resuming: false, agentSessionId: 'agent-handoff-suspend',
          });
        }",
        json!({ "task": TASK, "label": LABEL }),
    );
}

fn card() {
    let page = launch();
    let card = page.locator(&format!(r#"[data-task-id="{TASK}"]"#));
    expect(&card).timeout(10_000).to_be_visible();
    suspend_for_respawn(&page);
    expect(&card).to_contain_text(LABEL);
    expect(&card).not().to_contain_text("Paused");
}

fn detail() {
    let page = launch();
    page.evaluate_with(
        "(task) => { window.__zustandStores.session.getState().setDetailTaskId(task); }",
        TASK,
    );
    let window = poll(|| -> Option<String> {
        page.read(
            "(task) => Object.values(window.__zustandStores.window.getState().windows)
              .find((one) => one.anchor === task)?.id ?? null",
            TASK,
        )
    })
    .until(Option::is_some)
    .unwrap_or_default();
    let frame = page.get_by_test_id(&format!("window-frame-{window}"));
    frame
        .get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    suspend_for_respawn(&page);
    expect(&frame).to_contain_text(LABEL);
    expect(&frame.locator(r#"button:has-text("Resume session")"#)).to_have_count(0);
}
