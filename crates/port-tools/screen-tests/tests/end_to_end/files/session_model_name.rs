//! A task's card names the model of its agent, wherever that agent writes it: Claude in the file of its status line, Codex and Gemini in
//! the files of their conversations. Gemini's card once said for ever that the agent starts.
use std::fs;
use std::rc::Rc;

use serde_json::json;

use crate::agents::Desk;
use crate::board::set_default_agent;
use crate::expect::expect;
use crate::locator::Find;
use crate::runner::{File, shared};
use crate::sessions::{wait_for_task_scrollback, wait_for_task_session};

pub const FILE: File = File::sharing(&[
    (
        "Agent model-name resolution on task card > Claude: card shows model name from status.json after session starts",
        claude,
    ),
    (
        "Agent model-name resolution on task card > Codex: card shows model name from rollout JSONL after session starts",
        codex,
    ),
    (
        "Agent model-name resolution on task card > Gemini: card shows model name from session JSON after session starts",
        gemini,
    ),
]);

fn desk() -> Rc<Desk> {
    shared(|| {
        Desk::start(
            "session-model-name",
            &["claude", "codex", "gemini"],
            "acceptEdits",
        )
    })
}

/// Makes a task that this agent works on, and waits until the agent says this.
fn work_with(desk: &Desk, agent: &str, marker: &str) -> String {
    set_default_agent(&desk.page, agent);
    let task = desk.plan(&format!("Model of {agent}"), "Verify model name resolution");
    wait_for_task_scrollback(&desk.page, &task, marker, 15_000);
    task
}

fn expect_model(desk: &Desk, task: &str, model: &str) {
    let bar = desk
        .page
        .locator(&format!("[data-task-id=\"{task}\"]"))
        .locator("[data-testid=\"usage-bar\"]");
    expect(&bar).timeout(15_000).to_be_visible();
    expect(&bar).timeout(15_000).to_contain_text(model);
    expect(&bar).not().to_contain_text("Loading agent...");
}

fn claude() {
    let desk = desk();
    let task = work_with(&desk, "claude", "MOCK_CLAUDE_SESSION:");
    // The mock has no status line, so this writes what it would.
    let session = wait_for_task_session(&desk.page, &task, 15_000);
    let folder = desk.session_folder(&session);
    fs::create_dir_all(&folder).expect("the session's folder");
    let status = json!({
        "type": "status",
        "session_id": session,
        "model": { "id": "claude-sonnet-4-6", "display_name": "Sonnet 4.6" },
        "token_usage": {
            "input_tokens": 1500,
            "cache_read_tokens": 200,
            "cache_creation_tokens": 0,
            "output_tokens": 100,
            "total_cost_usd": 0.02,
            "total_duration_ms": 5000,
            "context_window_size": 200_000,
        },
    });
    fs::write(folder.join("status.json"), status.to_string()).expect("a status");
    expect_model(&desk, &task, "Sonnet 4.6");
}

fn codex() {
    let desk = desk();
    let task = work_with(&desk, "codex", "MOCK_CODEX_SESSION:");
    expect_model(&desk, &task, "mock-codex-model");
}

fn gemini() {
    let desk = desk();
    let task = work_with(&desk, "gemini", "MOCK_GEMINI_SESSION:");
    expect_model(&desk, &task, "Gemini 3 Flash Preview");
}
