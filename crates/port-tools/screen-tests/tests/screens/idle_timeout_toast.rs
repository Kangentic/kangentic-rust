//! The notice for an agent that was paused because it had nothing to do for some minutes. It names the task, and a click opens it.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, PROJECT, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Agent paused toast (idle timeout) > one idle minute reads \"1 minute\", and the card opens the task",
        one_minute,
    ),
    (
        "Agent paused toast (idle timeout) > several idle minutes read \"N minutes\"",
        several_minutes,
    ),
]);

/// The notice about an agent that was idle for so long.
#[track_caller]
fn pause_after(minutes: u32) -> (Page, Locator) {
    let page = OneAgent {
        task: json!({ "title": "Fix the drag ghost" }),
        lane: Some("Code Review"),
        ..OneAgent::default()
    }
    .launch();
    // The notice takes the title from the board.
    page.locator(&format!("[data-board-lanes] [data-task-id=\"{TASK}\"]"))
        .wait_visible(10_000);
    // Notices go by themselves after four seconds. This one has to be there for the click.
    page.evaluate(
        "() => window.__zustandStores.config.setState(({ config }) => {
          const toasts = { ...config.notifications.toasts, durationSeconds: 60 };
          return { config: { ...config, notifications: { ...config.notifications, toasts } } };
        })",
    );
    poll(|| page.evaluate("() => typeof window.__mockFireIdleTimeout === 'function'")).to_be(true);
    page.evaluate_with(
        "(told) => { window.__mockFireIdleTimeout(...told); }",
        json!([SESSION, TASK, minutes, PROJECT]),
    );
    let toast = page.get_by_test_id("toast");
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Agent paused");
    (page, toast)
}

fn one_minute() {
    let (page, toast) = pause_after(1);
    let body = toast.get_by_test_id("toast-body");
    expect(&body).to_have_text("\"Fix the drag ghost\" was idle for 1 minute.");
    expect(&toast).to_have_attribute("data-variant", "info");

    let open_task =
        || page.evaluate("() => window.__zustandStores.session.getState().detailTaskId ?? null");
    assert_eq!(open_task(), Value::Null);
    // It has no button. The whole notice opens the task.
    body.click();
    poll(open_task).timeout(10_000).to_be(TASK);
}

fn several_minutes() {
    let (_page, toast) = pause_after(5);
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("\"Fix the drag ghost\" was idle for 5 minutes.");
}
