//! An agent that takes long to start. Its card says what it waits for. After eight seconds a toast says it too, and stays until the
//! agent has started or the task is back in To Do.
use serde_json::json;

use crate::app::{WINDOW, load_app, mock_page, wait_for_sessions};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, TASK};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "spawn stall: waiting label + notification > renders the distinct git-queue waiting label on the card",
        label_on_card,
    ),
    (
        "spawn stall: waiting label + notification > raises a stall toast after the threshold, and a click on its card opens the task",
        toast_after_threshold,
    ),
    (
        "spawn stall: waiting label + notification > auto-dismisses the stall toast when spawnProgress is cleared",
        agent_started,
    ),
    (
        "spawn stall: waiting label + notification > a move back to To Do takes the stall toast away",
        back_to_todo,
    ),
    (
        "spawn stall: waiting label + notification > toast message reflects the actual label, not always \"waiting on the git queue\"",
        other_reason,
    ),
    (
        "spawn stall: waiting label + notification > a staleness-decorated queue-wait label still classifies as a git-queue wait",
        reason_with_a_note,
    ),
]);

const STALL_THRESHOLD_MS: i64 = 8_000;
const QUEUE_MESSAGE: &str = r#""Stalling Task" is waiting on the git queue."#;

/// The board with a task in Planning that has no agent yet. The time of the page is that of a clock the test can move.
#[track_caller]
fn launch() -> Page {
    let seed = OneAgent {
        task: json!({ "title": "Stalling Task" }),
        lane: Some("Planning"),
        without_session: true,
        ..OneAgent::default()
    }
    .seed();
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[&seed]);
    page.install_clock(None);
    load_app(&page);
    page.wait_for_selector("text=Kangentic", 15_000);
    wait_for_sessions(&page);
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .wait_visible(15_000);
    page
}

/// What the core says the start of the agent is at. `None` is the end of it.
#[track_caller]
fn set_progress(page: &Page, label: Option<&str>) {
    page.evaluate_with(
        "([task, label]) => { window.__zustandStores.session.getState().setSpawnProgress(task, label); }",
        json!([TASK, label]),
    );
}

/// Lets the agent be at this for longer than eight seconds. A toast comes then.
#[track_caller]
fn stall_at(page: &Page, label: &str) {
    set_progress(page, Some(label));
    page.fast_forward(STALL_THRESHOLD_MS + 500);
}

fn label_on_card() {
    let page = launch();
    expect(&page.locator("text=Stalling Task")).to_be_visible();
    set_progress(&page, Some("Removing worktree (waiting 45s)"));
    let bar = page
        .get_by_test_id("status-bar")
        .having_text("Removing worktree");
    expect(&bar).to_be_visible();
    expect(&bar).to_contain_text("(waiting 45s)");
}

fn toast_after_threshold() {
    let page = launch();
    set_progress(&page, Some("Waiting..."));
    page.fast_forward(STALL_THRESHOLD_MS - 1_000);
    assert_eq!(toast_count_right_now(&page, ""), 0);

    page.fast_forward(1_200);
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Still preparing");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(QUEUE_MESSAGE);
    // It stays, and has no button.
    expect(&toast).to_have_attribute("data-persistent", "true");
    assert_eq!(toast.get_by_test_id("toast-action").count(), 0);

    toast.get_by_test_id("toast-body").click();
    poll(|| page.evaluate("() => window.__zustandStores.session.getState().detailTaskId"))
        .timeout(10_000)
        .to_be(TASK);
}

fn agent_started() {
    let page = launch();
    stall_at(&page, "Waiting...");
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_be_visible();
    set_progress(&page, None);
    expect(&toast).that_stays().timeout(3_000).to_have_count(0);
}

fn back_to_todo() {
    let page = launch();
    stall_at(&page, "Waiting...");
    let toast = page.get_by_test_id("toast").having_text("Still preparing");
    expect(&toast).to_be_visible();
    // This is what a drop on the column does.
    page.evaluate_with(
        "async (taskId) => {
          await window.__zustandStores.board.getState().moveTask({ taskId, targetSwimlaneId: 'lane-0', targetPosition: 0 });
        }",
        TASK,
    );
    let card = format!(r#"[data-swimlane-name="To Do"] [data-task-id="{TASK}"]"#);
    expect(&page.locator(&card)).to_be_visible();
    expect(&toast).that_stays().timeout(3_000).to_have_count(0);
}

fn other_reason() {
    let page = launch();
    stall_at(&page, "Fetching latest...");
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text(r#""Stalling Task" is fetching latest."#);
    expect(&toast)
        .not()
        .to_contain_text("waiting on the git queue");
}

/// A note can stand behind the seconds. It is a wait for git still, and the note is not in the toast.
fn reason_with_a_note() {
    let page = launch();
    stall_at(&page, "Removing worktree (waiting 45s) (base fetch failed)");
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text(QUEUE_MESSAGE);
    expect(&toast).not().to_contain_text("base fetch failed");
}
