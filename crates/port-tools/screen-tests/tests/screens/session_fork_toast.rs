//! An agent can go on in another conversation, as it does after `/clear`. Then one toast says that a resume follows the new one. It
//! stays quiet for the first conversation of a session, and for a session that is in another project, in a Command Terminal or over.
use serde_json::{Value, json};

use crate::app::wait_for_sessions;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, PROJECT, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Conversation-fork toast (agentSessionId flip on a running session) > shows exactly one info toast when the agent id flips to a different non-null value, and its card opens the task",
        one_toast,
    ),
    (
        "First id capture stays quiet (null -> id) > does not toast when a session captures its first agent id",
        first_conversation,
    ),
    (
        "Fork on a background (non-current) project stays quiet (project gate) > does not toast when the forked session belongs to a non-current project",
        other_project,
    ),
    (
        "Transient session (Command Terminal) fork stays quiet (transient gate) > does not toast when a transient (Command Terminal) session forks",
        command_terminal,
    ),
    (
        "Fork on a non-running session stays quiet (status gate) > does not toast when the id-flip push also reports a non-running status",
        ended_session,
    ),
]);

/// The title of the toast. The counts of none look for it too, so it has to be what the app really says.
const TITLE: &str = "Conversation moved";
const OLD: &str = "agent-session-a";
const NEW: &str = "agent-session-b";

/// Opens the board with this agent. A change of a session that the page does not know yet would say nothing.
#[track_caller]
fn launch(agent: OneAgent) -> Page {
    let page = OneAgent {
        lane: Some("Executing"),
        ..agent
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(10_000);
    wait_for_sessions(&page);
    page
}

/// Has the core say that the session is in the new conversation, with these fields other than usual.
#[track_caller]
fn move_conversation(page: &Page, changes: &Value) {
    page.evaluate_with(
        "([session, changes]) => {
          window.__mockFireStatus(session.id, { ...session, startedAt: new Date().toISOString(), ...changes });
        }",
        json!([
            {
                "id": SESSION, "taskId": TASK, "projectId": PROJECT, "pid": 4242, "status": "running", "shell": "bash",
                "cwd": "/mock/sample-app", "exitCode": null, "resuming": false, "agentSessionId": NEW,
            },
            changes,
        ]),
    );
}

/// The conversation that the store of the page has for the session.
#[track_caller]
fn stored_conversation(page: &Page) -> Value {
    page.evaluate_with(
        "(id) => window.__zustandStores.session.getState().sessions.find((one) => one.id === id)?.agentSessionId ?? null",
        SESSION,
    )
}

/// The toasts of this kind that the store holds now. The app decides about one while it hears of the change, so it is there already.
#[track_caller]
fn stored_toasts(page: &Page) -> usize {
    page.read(
        "(title) => window.__zustandStores.toast.getState().toasts.filter((toast) => toast.title === title).length",
        TITLE,
    )
}

/// The page knows the old conversation, and hears of the new one. Both are seen, so that no toast means that the app wanted none.
#[track_caller]
fn expect_no_toast(page: &Page, changes: &Value) {
    poll(|| stored_conversation(page)).to_be(OLD);
    move_conversation(page, changes);
    poll(|| stored_conversation(page)).to_be(NEW);
    assert_eq!(stored_toasts(page), 0);
}

fn one_toast() {
    let page = launch(OneAgent {
        session: json!({ "agentSessionId": OLD }),
        ..OneAgent::default()
    });
    move_conversation(&page, &json!({}));
    let toast = page.get_by_test_id("toast").having_text(TITLE);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text(TITLE);
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("Resume now follows the agent's new conversation.");

    // The same again is no change.
    move_conversation(&page, &json!({}));
    assert_eq!(stored_toasts(&page), 1);

    // It names no task, so a click on it is how the user finds which one it was.
    toast.get_by_test_id("toast-body").click();
    poll(|| page.evaluate("() => window.__zustandStores.session.getState().detailTaskId"))
        .timeout(10_000)
        .to_be(TASK);
}

fn first_conversation() {
    let page = launch(OneAgent {
        session: json!({ "agentSessionId": null }),
        ..OneAgent::default()
    });
    move_conversation(&page, &json!({}));
    poll(|| stored_conversation(&page)).to_be(NEW);
    assert_eq!(stored_toasts(&page), 0);
}

fn other_project() {
    let its_project = json!({ "projectId": "project-two" });
    let page = launch(OneAgent {
        task: its_project.clone(),
        session: json!({ "projectId": "project-two", "agentSessionId": OLD }),
        after: "window.__mockPreConfigure((state) => {
          state.projects.push({ ...state.projects[0], id: 'project-two', name: 'Other app', path: '/mock/other-app' });
        });"
        .to_owned(),
        ..OneAgent::default()
    });
    expect_no_toast(&page, &its_project);
}

fn command_terminal() {
    // Such a session has no task of its own.
    let its_session = json!({ "taskId": "task-of-terminal", "transient": true });
    let page = launch(OneAgent {
        task: json!({ "session_id": null }),
        session: json!({
            "id": SESSION, "taskId": "task-of-terminal", "transient": true, "agentSessionId": OLD,
        }),
        ..OneAgent::default()
    });
    expect_no_toast(&page, &its_session);
}

fn ended_session() {
    let page = launch(OneAgent {
        session: json!({ "agentSessionId": OLD }),
        ..OneAgent::default()
    });
    expect_no_toast(&page, &json!({ "status": "exited" }));
}
