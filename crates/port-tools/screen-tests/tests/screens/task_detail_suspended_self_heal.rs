//! The page can believe that an agent is paused while it still runs. The window of the task then asks the core. Without these tests
//! a user would see "Resume session" over an agent that works, or lose that button for one that is really paused.
use serde_json::json;

use crate::app::settle_frames;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, PROJECT, SESSION, TASK};
use crate::page::{Page, unexpected_errors};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Task detail proactive reconcile - heal path > opens directly into the active terminal when reconcile returns a running session",
        heals_on_opening,
    ),
    (
        "Task detail proactive reconcile - survives project-switch round-trip > Resume button stays hidden after switching projects and re-opening the dialog",
        heals_after_another_project,
    ),
    (
        "Task detail proactive reconcile - genuinely suspended > keeps the Resume button when reconcile confirms no live session",
        really_paused,
    ),
    (
        "Task detail - stale suspended row listed ahead of the live session > opens into the live terminal without the reconcile probe",
        live_row_wins,
    ),
]);

/// The board with a task in Executing whose session the page has as paused. `more` is another seed.
#[track_caller]
fn launch(more: &str) -> Page {
    let page = OneAgent {
        lane: Some("Executing"),
        task: json!({ "session_id": null }),
        session: json!({ "id": SESSION, "status": "suspended", "pid": null }),
        after: more.to_owned(),
        ..OneAgent::default()
    }
    .launch();
    executing(&page).wait_visible(10_000);
    page
}

fn executing(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Executing"]"#)
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn resume_button(page: &Page) -> Locator {
    dialog(page).locator(r#"button:has-text("Resume session")"#)
}

/// From now on the core answers that the same session runs.
#[track_caller]
fn answer_that_it_runs(page: &Page) {
    page.evaluate_with(
        "(session) => {
          window.electronAPI.sessions.reconcile = async (taskId) => ({
            id: session, taskId, projectId: '', pid: 4242, status: 'running', shell: 'bash', cwd: '/mock/sample-app',
            startedAt: new Date().toISOString(), exitCode: null, resuming: false,
          });
        }",
        SESSION,
    );
}

#[track_caller]
fn open_task(page: &Page) {
    let card = page.locator(&format!(r#"[data-task-id="{TASK}"]"#));
    card.wait_visible(5_000);
    card.click();
    dialog(page).wait_visible(5_000);
}

fn heals_on_opening() {
    let page = launch("");
    answer_that_it_runs(&page);
    open_task(&page);
    expect(&resume_button(&page)).timeout(3_000).to_be_hidden();
}

/// Each switch of the project reads the sessions again, and the core's list still has this one as paused.
fn heals_after_another_project() {
    // It opens the window twice and a project between.
    set_timeout(45_000);
    let page = launch(include_str!(
        "seeds/task_detail_suspended_self_heal_other_project.js"
    ));
    answer_that_it_runs(&page);
    open_task(&page);
    expect(&resume_button(&page)).timeout(3_000).to_be_hidden();

    // The window lies over the projects.
    page.get_by_test_id("task-detail-close").click();
    dialog(&page).wait_hidden(3_000);
    page.get_by_test_id("project-row-project-other").click();
    page.get_by_test_id(&format!("project-row-{PROJECT}"))
        .click();
    executing(&page).wait_visible(5_000);

    open_task(&page);
    expect(&resume_button(&page)).timeout(3_000).to_be_hidden();
}

fn really_paused() {
    let page = launch("");
    page.evaluate(
        "() => {
          window.electronAPI.sessions.reconcile = async () => {
            document.documentElement.dataset.reconcileAnswered = 'yes';
            return null;
          };
        }",
    );
    open_task(&page);
    let resume = resume_button(&page);
    expect(&resume).timeout(3_000).to_be_visible();

    // The core has answered, and the page has drawn what came of it.
    expect(&page.locator("html")).to_have_attribute("data-reconcile-answered", "yes");
    settle_frames(&page, 2);
    expect(&resume).to_be_visible();
    let errors = unexpected_errors();
    assert!(errors.is_empty(), "{errors:?}");
}

/// The page once took the first row of a task and not the one that runs.
fn live_row_wins() {
    let page = launch(include_str!(
        "seeds/task_detail_suspended_self_heal_live_row.js"
    ));
    // An answer would mend the page, and hide that it took the wrong row.
    page.evaluate("() => { window.electronAPI.sessions.reconcile = async () => null; }");
    open_task(&page);
    expect(&resume_button(&page)).timeout(3_000).to_be_hidden();
    // The button is hidden because the row that runs won, and not because there is no session at all.
    expect(&dialog(&page).get_by_text("No active session"))
        .timeout(3_000)
        .to_be_hidden();
    expect(&dialog(&page).locator(".xterm")).to_be_visible();
    settle_frames(&page, 2);
    let errors = unexpected_errors();
    assert!(errors.is_empty(), "{errors:?}");
}
