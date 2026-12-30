//! The notice of an automation that failed, and its button Run again. Without these a second run can go to another project than the
//! one that failed, start twice, or end without a word.
//!
//! The core's answer is held until the test lets it go. One that came at once could not tell a notice that goes at the click from
//! one that goes when the answer is there.
use serde_json::{Value, json};

use crate::app::launch_seeded;
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Automation failure toast: Run again > a run that succeeds raises a success toast naming the automation",
        succeeded,
    ),
    (
        "Automation failure toast: Run again > a run that ends failed raises a warning toast with its reason",
        ended_failed,
    ),
    (
        "Automation failure toast: Run again > a run that ends skipped raises a warning toast with its reason",
        ended_skipped,
    ),
    (
        "Automation failure toast: Run again > a run that ends interrupted raises a warning toast with its reason",
        ended_interrupted,
    ),
    (
        "Automation failure toast: Run again > a run that ends running raises a warning toast with its reason",
        ended_running,
    ),
    (
        "Automation failure toast: Run again > a run that never started toasts why, as an error",
        never_started,
    ),
    (
        "Automation failure toast: Run again > a call that rejects toasts the reason as an error, without the IPC wrapping",
        rejected,
    ),
    (
        "Automation failure toast: Run again > a failure pushed with no project belongs to the open one, for the card and for Run again",
        without_a_project,
    ),
    (
        "Automation failure toast: a row main will not run again > has no Run again, is timed, and its card still opens the task",
        not_offered,
    ),
    (
        "Automation failure toast after a project switch > Run again runs in the failure's project, not the one open at the click",
        run_after_a_switch,
    ),
    (
        "Automation failure toast after a project switch > a click on the card opens the failed task in its own project and leaves Run again up",
        card_after_a_switch,
    ),
]);

const PROJECT: &str = "proj-run-again";
const OTHER_PROJECT: &str = "proj-run-again-other";
const TASK: &str = "task-run-again";
const AUTOMATION: &str = "automation-run-again";
const NAME: &str = "Notify the channel";
const COLUMN: &str = "Code Review";
/// The task first, then the automation and its column, then what the core said.
const FAILURE_BODY: &str = "\"Fix the drag ghost\": \"Notify the channel\" failed on Code Review. \
                            Webhook returned 500.";

/// The app on the project of the failure, with a second project beside it.
#[track_caller]
fn open() -> Page {
    let page = launch_seeded(include_str!("seeds/automation_run_again_toast.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

/// What the core pushes when an automation failed.
fn failure() -> Value {
    json!({
        "runId": "run-run-again", "automationId": AUTOMATION, "automationName": NAME,
        "columnName": COLUMN, "taskId": TASK, "taskTitle": "Fix the drag ghost",
        "projectId": PROJECT, "status": "failed", "detail": "Webhook returned 500",
    })
}

/// The answer to Run again for a run that ended like this.
fn ended(status: &str, detail: Option<&str>) -> Value {
    json!({ "result": {
        "ok": true, "runId": "run-again-result", "automationName": NAME, "columnName": COLUMN,
        "status": status, "detail": detail,
    } })
}

/// Keeps what Run again asks the core for, and holds the answer until `release`. The outcome has a `result`, or the message of an
/// `error`.
#[track_caller]
fn hold_run_again(page: &Page, outcome: &Value) {
    page.evaluate_with(
        "(outcome) => {
          window.__runAgainCalls = [];
          window.electronAPI.automations.runAgain = (...args) => {
            window.__runAgainCalls.push(args);
            return new Promise((resolve, reject) => {
              window.__releaseRunAgain = () => {
                if (outcome.error) reject(new Error(outcome.error));
                else resolve(outcome.result);
              };
            });
          };
        }",
        outcome,
    );
}

#[track_caller]
fn release(page: &Page) {
    page.evaluate("() => { window.__releaseRunAgain?.(); }");
}

#[track_caller]
fn calls(page: &Page) -> Value {
    page.evaluate("() => window.__runAgainCalls")
}

/// This automation, for this task, in the project where it failed.
fn the_one_call() -> Value {
    json!([[AUTOMATION, TASK, PROJECT]])
}

/// Tells the page of the failure, once it listens.
#[track_caller]
fn fire_failure(page: &Page, failure: &Value) {
    poll(|| page.evaluate("() => typeof window.__mockFireAutomationRunFailed === 'function'"))
        .to_be(true);
    page.evaluate_with(
        "(failure) => { window.__mockFireAutomationRunFailed(failure); }",
        failure,
    );
}

fn toast_titled(page: &Page, title: &str) -> Locator {
    let title = page
        .get_by_test_id("toast-title")
        .get_by_text_exactly(title);
    page.get_by_test_id("toast").having(&title)
}

fn failure_toast(page: &Page) -> Locator {
    toast_titled(page, "Automation failed")
}

fn body(toast: &Locator) -> Locator {
    toast.get_by_test_id("toast-body")
}

fn action(toast: &Locator) -> Locator {
    toast.get_by_test_id("toast-action")
}

#[track_caller]
fn current_project(page: &Page) -> Value {
    page.evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null")
}

#[track_caller]
fn switch_to(page: &Page, project: &str) {
    page.evaluate_with(
        "async (id) => { await window.__zustandStores.project.getState().openProject(id); }",
        project,
    );
    poll(|| current_project(page))
        .timeout(10_000)
        .to_be(project);
}

#[track_caller]
fn project_opens(page: &Page) -> Value {
    page.evaluate("() => window.electronAPI.projects.__openCalls.slice()")
}

/// The task whose window is open.
#[track_caller]
fn open_task(page: &Page) -> Value {
    page.evaluate("() => window.__zustandStores.session.getState().detailTaskId ?? null")
}

/// Lets the automation fail and presses Run again. Before the answer comes, the notice has to be gone with nothing in its place.
#[track_caller]
fn press_run_again(page: &Page, outcome: &Value) {
    hold_run_again(page, outcome);
    fire_failure(page, &failure());

    let toast = failure_toast(page);
    expect(&toast).to_be_visible();
    expect(&body(&toast)).to_have_text(FAILURE_BODY);
    expect(&toast).to_have_attribute("data-variant", "warning");
    // It stays until the user does something, else the button would go away with it.
    expect(&toast).to_have_attribute("data-persistent", "true");
    let action = action(&toast);
    expect(&action).to_have_text("Run again");
    expect(&action.locator("svg.lucide-rotate-cw")).to_have_count(1);
    action.click();

    // There is no answer yet, so only the click can have taken it away.
    poll(|| toast_count_right_now(page, "Automation failed")).to_be(0_usize);
    assert_eq!(toast_count_right_now(page, ""), 0);
    assert_eq!(calls(page), the_one_call());
    release(page);
}

fn succeeded() {
    let page = open();
    press_run_again(&page, &ended("succeeded", None));
    let toast = toast_titled(&page, "Ran again");
    expect(&toast).to_be_visible();
    expect(&toast).to_have_attribute("data-variant", "success");
    expect(&body(&toast))
        .to_have_text("\"Notify the channel\" succeeded against the task's current state.");
    // It goes by itself, so it has no button.
    assert_eq!(action(&toast).count(), 0);
    assert_eq!(toast_count_right_now(&page, "Automation failed"), 0);
}

/// Any other end is a warning with words of its own, and what the core said comes after them.
#[track_caller]
fn expect_warning(status: &str, detail: Option<&str>, text: &str) {
    let page = open();
    press_run_again(&page, &ended(status, detail));
    let toast = toast_titled(&page, "Ran again");
    expect(&toast).to_be_visible();
    expect(&toast).to_have_attribute("data-variant", "warning");
    expect(&body(&toast)).to_have_text(text);
}

fn ended_failed() {
    expect_warning(
        "failed",
        Some("Webhook returned 500"),
        "\"Notify the channel\" failed against the task's current state. Webhook returned 500.",
    );
}

fn ended_skipped() {
    expect_warning(
        "skipped",
        Some("The column has no webhook."),
        "\"Notify the channel\" was skipped against the task's current state. The column has no webhook.",
    );
}

fn ended_interrupted() {
    expect_warning(
        "interrupted",
        None,
        "\"Notify the channel\" was interrupted against the task's current state.",
    );
}

fn ended_running() {
    expect_warning(
        "running",
        None,
        "\"Notify the channel\" is still running against the task's current state.",
    );
}

/// A run that did not begin is an error, and nothing says that it ran.
#[track_caller]
fn expect_error(outcome: &Value, text: &str) {
    let page = open();
    press_run_again(&page, outcome);
    let toast = toast_titled(&page, "Couldn't run again");
    expect(&toast).to_be_visible();
    expect(&toast).to_have_attribute("data-variant", "error");
    expect(&body(&toast)).to_have_text(text);
    assert_eq!(toast_count_right_now(&page, "Ran again"), 0);
}

fn never_started() {
    let error = "That automation no longer exists. \
                 It was probably deleted or renamed in the Column Manager.";
    expect_error(&json!({ "result": { "ok": false, "error": error } }), error);
}

/// What the core throws reaches the page with the name of the message and the kind of the error before it.
fn rejected() {
    let error =
        "Error invoking remote method 'automation:runAgain': Error: the project closed first";
    expect_error(&json!({ "error": error }), "The project closed first.");
}

/// The core sends an empty id when it knows no project. Then it is the open one, or the card would open nothing and Run again would
/// look for the automation nowhere.
fn without_a_project() {
    let page = open();
    hold_run_again(&page, &ended("succeeded", None));
    let mut failure = failure();
    failure["projectId"] = json!("");
    fire_failure(&page, &failure);
    let toast = failure_toast(&page);
    expect(&toast).to_be_visible();
    expect(&body(&toast)).to_have_text(FAILURE_BODY);

    // A card with nothing to open takes no click. Looked at first, so that this fails and no click waits for its time.
    expect(&toast).to_have_css("pointer-events", "auto");
    body(&toast).click();
    poll(|| open_task(&page)).to_be(TASK);
    // To open the task is no second run, and the notice stays.
    assert_eq!(calls(&page), json!([]));
    expect(&toast).to_be_visible();

    action(&toast).click();
    poll(|| calls(&page)).to_be(the_one_call());
    release(&page);
    expect(&toast_titled(&page, "Ran again")).to_be_visible();
}

/// The core refuses to repeat a message for a task that leaves its column, because the task is gone from there. So no button offers
/// it, and without a button the notice goes by itself.
fn not_offered() {
    let page = open();
    hold_run_again(&page, &ended("succeeded", None));
    let mut failure = failure();
    failure["runAgainOffered"] = json!(false);
    fire_failure(&page, &failure);
    let toast = failure_toast(&page);
    expect(&toast).to_be_visible();
    expect(&body(&toast)).to_have_text(FAILURE_BODY);
    expect(&toast).to_have_attribute("data-variant", "warning");
    // Right now, because the notice can go while something looks again.
    assert_eq!(action(&toast).count(), 0);
    expect(&toast)
        .not()
        .to_have_attribute("data-persistent", "true");

    body(&toast).click();
    poll(|| open_task(&page)).to_be(TASK);
    assert_eq!(calls(&page), json!([]));
}

/// The notice stays through a switch of the project. The core looks for the automation in the project it is told, and in the open one
/// there is none.
fn run_after_a_switch() {
    let page = open();
    hold_run_again(&page, &ended("succeeded", None));
    fire_failure(&page, &failure());
    let toast = failure_toast(&page);
    expect(&toast).to_be_visible();
    switch_to(&page, OTHER_PROJECT);
    expect(&toast).to_be_visible();

    action(&toast).click();
    poll(|| calls(&page)).to_be(the_one_call());
    release(&page);
    expect(&toast_titled(&page, "Ran again")).to_be_visible();
}

fn card_after_a_switch() {
    let page = open();
    hold_run_again(&page, &ended("succeeded", None));
    fire_failure(&page, &failure());
    let toast = failure_toast(&page);
    expect(&toast).to_be_visible();
    switch_to(&page, OTHER_PROJECT);
    assert_eq!(project_opens(&page), json!([OTHER_PROJECT]));

    // The task is not on this board, so the click first goes back to its project.
    body(&toast).click();
    poll(|| project_opens(&page)).to_be(json!([OTHER_PROJECT, PROJECT]));
    poll(|| current_project(&page))
        .timeout(10_000)
        .to_be(PROJECT);
    poll(|| open_task(&page)).timeout(10_000).to_be(TASK);

    // The user can still run it again after a look at the task.
    assert_eq!(calls(&page), json!([]));
    expect(&toast).to_be_visible();
    expect(&action(&toast)).to_have_text("Run again");
    action(&toast).click();
    poll(|| calls(&page)).to_be(the_one_call());
    release(&page);
    expect(&toast_titled(&page, "Ran again")).to_be_visible();
}
