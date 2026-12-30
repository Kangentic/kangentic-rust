//! Without these a Browser pane that an agent opens can swallow the user's next click on the card, open a second window for a task that
//! is shown elsewhere, or tick "opened a task" in the first steps for a user who opened none.
use serde_json::Value;

use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::monitor_writes::{PROJECT_ID, Task, board_card, launch};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "an agent open_pane push, hosting and its side effects > a stale detail signal on the task does not swallow the click that shows its parked window",
        stale_signal,
    ),
    (
        "an agent open_pane push, hosting and its side effects > a push mounts no window while the task's Browser pop-out is open",
        popped_out,
    ),
    (
        "an agent open_pane push, hosting and its side effects > an agent's parked window does not mark the user as having opened a task",
        agent_opens,
    ),
    (
        "an agent open_pane push, hosting and its side effects > the user's own open of a task marks the onboarding step",
        user_opens,
    ),
]);

const TASK_A: &str = "task-hosting-a";
const TASK_B: &str = "task-hosting-b";
const TITLE_A: &str = "Hosting Task A";
const TITLE_B: &str = "Hosting Task B";

/// Two tasks with an agent each.
#[track_caller]
fn open() -> Page {
    let task = |id, display_id, title| Task {
        id,
        display_id,
        title,
        lane: "Executing",
        session: true,
        ..Task::default()
    };
    launch(
        &[task(TASK_A, 71, TITLE_A), task(TASK_B, 72, TITLE_B)],
        false,
        include_str!("seeds/agent_open_pane_hosting.js"),
    )
}

#[track_caller]
fn emit_agent_open(page: &Page, task: &str) {
    page.evaluate_with(
        "([project, task]) => { window.__mockBrowser.emitPaneOpenRequest(project, task); }",
        [PROJECT_ID, task],
    );
}

/// Waits until the push has been taken. This flag is set before the page decides which window gets the pane, so once it shows, that
/// is decided, and the frames after it are for what the decision draws.
#[track_caller]
fn wait_until_taken(page: &Page, task: &str) {
    let is_open = || {
        page.evaluate_with(
            "(task) => window.__zustandStores.session.getState().browserOpenTasks.has(task)",
            task,
        )
    };
    poll(is_open).to_be(true);
    settle_frames(page, 2);
}

/// The task that the page was last told to show.
#[track_caller]
fn detail_task(page: &Page) -> Value {
    page.evaluate("() => window.__zustandStores.session.getState().detailTaskId")
}

/// The windows with this task, the parked ones too.
fn windows_of(page: &Page, title: &str) -> Locator {
    page.locator(r#"[data-testid^="window-frame-"]"#)
        .having_text(title)
}

fn board_windows(page: &Page) -> Locator {
    page.locator(r#"#window-layer-root [data-testid^="window-frame-"]"#)
}

/// Opens the first steps, and reads whether "opened a task" is ticked.
#[track_caller]
fn expect_opened_step(page: &Page, is_done: &str) {
    page.evaluate(
        "() => { window.__zustandStores.config.getState().setOnboardingChecklistOpen(true); }",
    );
    expect(&page.get_by_test_id("onboarding-step-taskDetailOpened"))
        .to_have_attribute("data-done", is_done);
}

fn stale_signal() {
    let page = open();
    // The page is told to show B, and the core never answers, so no window opens for it.
    page.evaluate_with(
        "(task) => {
          const ownership = window.electronAPI.taskDetailOwnership;
          window.__realRequestOpen = ownership.requestOpen;
          ownership.requestOpen = () => new Promise(() => undefined);
          window.__zustandStores.session.getState().setDetailTaskId(task);
        }",
        TASK_B,
    );
    assert_eq!(detail_task(&page), TASK_B);
    let frame = windows_of(&page, TITLE_B);
    expect(&frame).to_have_count(0);
    page.evaluate(
        "() => { window.electronAPI.taskDetailOwnership.requestOpen = window.__realRequestOpen; }",
    );

    emit_agent_open(&page, TASK_B);
    expect(&frame).timeout(10_000).to_have_count(1);
    expect(&frame).to_have_css("opacity", "0");
    let parked = frame
        .get_attribute("data-testid")
        .expect("it was found by this attribute");
    // Only when the page has let go of the task is a click on its card something new.
    poll(|| detail_task(&page)).to_be(Value::Null);

    board_card(&page, TASK_B).click();
    expect(&frame).timeout(10_000).to_have_css("opacity", "1");
    expect(&frame).to_have_attribute("data-testid", parked);
    expect(&frame).to_have_count(1);
}

fn popped_out() {
    let page = open();
    page.evaluate_with(
        "(key) => { window.__zustandStores.popOut.getState().setOpen([key]); }",
        format!("browser:{PROJECT_ID}:{TASK_A}"),
    );
    emit_agent_open(&page, TASK_A);
    wait_until_taken(&page, TASK_A);
    expect(&board_windows(&page)).to_have_count(0);
}

fn agent_opens() {
    let page = open();
    emit_agent_open(&page, TASK_A);
    expect(&windows_of(&page, TITLE_A))
        .timeout(10_000)
        .to_have_css("opacity", "0");
    // A change of the windows ticks the step, and after two frames it would have.
    settle_frames(&page, 2);
    expect_opened_step(&page, "false");
}

fn user_opens() {
    let page = open();
    board_card(&page, TASK_A).click();
    expect(&windows_of(&page, TITLE_A))
        .timeout(10_000)
        .to_have_css("opacity", "1");
    expect_opened_step(&page, "true");
}
