//! What an agent has cost still counts after its task is deleted. When it breaks, a user who tidies up the board sees the money and the
//! tokens of all that work vanish from the totals.
//!
//! The mock has no status line, so the test writes what it would say. Moving the task to Done puts its use into the history.
use std::fs;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::Desk;
use crate::board::{column_of, done_column, is_archived, move_task, session_on_card};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;
use crate::sessions::{wait_for_task_scrollback, wait_for_task_session};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Usage history - lifetime totals survive task deletion > totalCostUsd and token counts remain non-zero after deleting the source task",
    still_counts,
)]);

/// The totals of the open project over all time.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Totals {
    total_cost_usd: f64,
    total_input_tokens: u64,
    total_output_tokens: u64,
}

fn totals(page: &Page) -> Totals {
    page.read(
        "async () => {
          const project = await window.electronAPI.projects.getCurrent();
          if (!project) throw new Error('No project is open');
          return (await window.electronAPI.usage.getDashboardStats({ kind: 'project', projectId: project.id }, 'all')).kpis;
        }",
        Value::Null,
    )
}

/// Says in the session's file what its agent has used so far.
fn write_status(desk: &Desk, session: &str) {
    let folder = desk.session_folder(session);
    fs::create_dir_all(&folder).expect("the session's folder");
    let status = json!({
        "type": "status",
        "session_id": session,
        "model": { "id": "claude-sonnet-4-6", "display_name": "Sonnet 4.6" },
        "context_window": {
            "total_input_tokens": 3000,
            "total_output_tokens": 800,
            "context_window_size": 200_000,
            "used_percentage": 2.0,
            "current_usage": {
                "input_tokens": 2500,
                "output_tokens": 800,
                "cache_read_input_tokens": 500,
                "cache_creation_input_tokens": 0,
            },
        },
        "cost": { "total_cost_usd": 0.05, "total_duration_ms": 8000 },
    });
    fs::write(folder.join("status.json"), status.to_string()).expect("a status");
}

fn still_counts() {
    set_timeout(90_000);
    let desk = Desk::start("usage-history-survives-delete", &["claude"], "acceptEdits");
    let page = &desk.page;
    let task = desk.plan("Has a cost", "Generate some cost");
    let session = wait_for_task_session(page, &task, 15_000);
    poll(|| session_on_card(page, &task)).to_be(Some(session.clone()));
    wait_for_task_scrollback(page, &task, "MOCK_CLAUDE_SESSION:", 15_000);
    write_status(&desk, &session);
    // The bar is there before the program has read the file, so only the name of the model says that it has.
    let bar = page.locator(&format!(
        "[data-task-id=\"{task}\"] [data-testid=\"usage-bar\"]"
    ));
    expect(&bar).timeout(15_000).to_contain_text("Sonnet 4.6");

    move_task(page, &task, &done_column(page));
    poll(|| is_archived(page, &task))
        .timeout(10_000)
        .to_be(true);
    let before = totals(page);
    assert!(before.total_cost_usd > 0.0);
    assert!(before.total_input_tokens > 0);
    assert!(before.total_output_tokens > 0);

    page.evaluate_with("(id) => window.electronAPI.tasks.delete(id)", &task);
    poll(|| column_of(page, &task).is_some() || is_archived(page, &task)).to_be(false);
    let after = totals(page);
    let difference = (after.total_cost_usd - before.total_cost_usd).abs();
    assert!(difference < 0.000_000_5, "{before:?} {after:?}");
    assert_eq!(after.total_input_tokens, before.total_input_tokens);
    assert_eq!(after.total_output_tokens, before.total_output_tokens);
}
