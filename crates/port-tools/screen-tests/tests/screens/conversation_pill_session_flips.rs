//! The button "View conversation" while the session of the task changes under the open window. A session that runs is proof enough. For any
//! other the page asks for the list of conversations, and until the answer is there the button stays as it was.
use serde_json::json;

use super::conversation_viewer::conversations::seeded;
use crate::board::open_also;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, PROJECT, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Conversation pill follows the row > a running row that pauses keeps the pill enabled while the listing is pending, then settles to it",
        pauses,
    ),
    (
        "Conversation pill follows the row > a suspended row replaced by another that has a record re-checks the listing and enables the pill",
        is_replaced,
    ),
]);

struct Task {
    page: Page,
    pill: Locator,
}

impl Task {
    /// A held list answers only after `__releaseList`. It is empty until a test puts something in.
    #[track_caller]
    fn launch(is_held: bool) -> Self {
        let page = OneAgent {
            lane: Some("Code Review"),
            ..seeded("")
        }
        .launch();
        page.evaluate_with(
            "(isHeld) => {
              window.__listCalls = 0;
              window.__list = [];
              const gate = new Promise((resolve) => { window.__releaseList = resolve; });
              window.__mockTranscriptsListSessionsOverride = async () => {
                window.__listCalls += 1;
                if (isHeld) await gate;
                return [...window.__list];
              };
            }",
            is_held,
        );
        Self {
            pill: page.get_by_test_id("conversation-pill"),
            page,
        }
    }

    /// Gives the task this session in place of the one it had, as news from the core does.
    #[track_caller]
    fn set_session(&self, id: &str, status: &str) {
        let pid = (status == "running").then_some(4242);
        self.page.evaluate_with(
            "(session) => {
              const whole = { ...session, startedAt: new Date().toISOString() };
              const byTask = new Map([[whole.taskId, whole]]);
              window.__zustandStores.session.setState({ sessions: [whole], _sessionByTaskId: byTask });
            }",
            json!({
                "id": id,
                "taskId": TASK,
                "projectId": PROJECT,
                "pid": pid,
                "status": status,
                "shell": "",
                "cwd": "/mock/sample-app",
                "exitCode": null,
                "resuming": false,
            }),
        );
    }

    #[track_caller]
    fn open(&self) {
        open_also(&self.page, TASK);
        self.page
            .get_by_test_id("task-detail-dialog")
            .wait_visible(5_000);
    }

    /// How often the page has asked for the list.
    #[track_caller]
    fn list_calls(&self) -> usize {
        self.page.read("() => window.__listCalls", ())
    }
}

fn pauses() {
    let task = Task::launch(true);
    task.set_session("session-first", "running");
    task.open();
    expect(&task.pill).to_be_enabled();
    assert_eq!(task.list_calls(), 0);

    task.set_session("session-first", "suspended");
    poll(|| task.list_calls()).until(|calls| *calls >= 1);
    expect(&task.pill).to_be_enabled();

    task.page.evaluate("() => { window.__releaseList(); }");
    expect(&task.pill).to_be_disabled();
}

fn is_replaced() {
    let task = Task::launch(false);
    task.set_session("session-first", "suspended");
    task.open();
    poll(|| task.list_calls()).until(|calls| *calls >= 1);
    expect(&task.pill).to_be_disabled();
    let before = task.list_calls();

    task.page.evaluate(
        "() => { window.__list = [window.__run('session-second', { exitedAt: null })]; }",
    );
    task.set_session("session-second", "suspended");
    expect(&task.pill).to_be_enabled();
    assert!(task.list_calls() > before);
}
