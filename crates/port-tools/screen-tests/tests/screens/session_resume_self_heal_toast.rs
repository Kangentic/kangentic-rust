//! After a fast change of projects the page can take a session for paused that still runs. A click on Resume then gets the same session
//! back, and a toast says that it was running already. A session that is new says nothing of the kind.
use serde_json::json;

use crate::app::settle_frames;
use crate::board::toast_count_right_now;
use crate::expect::expect;
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Resume self-heal toast (same session id returned) > shows the \"Reconnected\" info toast when resume returns the same session id",
        same_session,
    ),
    (
        "Normal session spawn does not show reconnect toast > does not show \"Reconnected\" toast when resume returns a different session id",
        new_session,
    ),
]);

/// The title of the toast. The count of none looks for it too.
const TITLE: &str = "Reconnected";

/// Opens a paused task and resumes it. The core answers with a session of this id, and the page notes that it has.
#[track_caller]
fn resume_into(session: &str) -> Page {
    let page = OneAgent {
        task: json!({ "session_id": null }),
        session: json!({ "id": SESSION, "status": "suspended", "pid": null }),
        lane: Some("Executing"),
        ..OneAgent::default()
    }
    .launch();
    page.evaluate_with(
        "(id) => {
          window.electronAPI.sessions.resume = async (taskId) => {
            document.body.dataset.resumeAnswered = 'yes';
            return {
              id, taskId, projectId: '', pid: 12345, status: 'running', shell: 'bash', cwd: '/mock/path',
              startedAt: new Date().toISOString(), exitCode: null, resuming: false,
            };
          };
        }",
        session,
    );

    let card = page.locator(&format!(r#"[data-task-id="{TASK}"]"#));
    card.wait_visible(5_000);
    card.click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    let resume = page.locator(r#"button:has-text("Resume session")"#);
    expect(&resume).timeout(3_000).to_be_visible();
    resume.click();
    page
}

/// Closes the task. A key that is pressed would go to the terminal in it, so the document gets the event itself.
#[track_caller]
fn close_task(page: &Page) {
    page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
    page.get_by_test_id("task-detail-dialog").wait_hidden(3_000);
}

fn same_session() {
    let page = resume_into(SESSION);
    let toast = page.get_by_test_id("toast").having_text(TITLE);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text(TITLE);
    expect(&toast.get_by_test_id("toast-body")).to_have_text("The session was already running.");
    close_task(&page);
}

fn new_session() {
    let page = resume_into("session-new");
    // A toast would come with what follows the answer, so it is there once the page has drawn.
    expect(&page.locator("body")).to_have_attribute("data-resume-answered", "yes");
    settle_frames(&page, 2);
    assert_eq!(toast_count_right_now(&page, TITLE), 0);
    close_task(&page);
}
