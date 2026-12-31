//! Gemini's hooks name the file of events by a variable, because all sessions of a folder share its settings. What they write there
//! changes what a user sees.
use std::fs;

use serde_json::{Value, json};

use crate::agents::{Desk, write_event};
use crate::counted::present;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{some_session_is, wait_for_scrollback};

pub const FILE: File = File::free(&[(
    "Gemini Agent -- Activity Detection (hooks + PTY) > hooks plumbing drives thinking -> idle activity transitions",
    follows_its_hooks,
)]);

/// The commands of all hooks in these settings.
fn commands(hooks: &Value) -> Vec<&str> {
    let entries = hooks.as_object().into_iter().flat_map(|all| all.values());
    entries
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|entry| entry["hooks"].as_array())
        .flatten()
        .filter_map(|hook| hook["command"].as_str())
        .collect()
}

fn follows_its_hooks() {
    let desk = Desk::start("gemini-activity-detection", &["gemini"], "acceptEdits");
    let page = &desk.page;
    desk.plan("Gemini activity", "Verify hook-driven activity transitions");
    wait_for_scrollback(page, "MOCK_GEMINI_SESSION:", 15_000);

    let settings = fs::read_to_string(desk.project.path().join(".gemini/settings.json"));
    let settings: Value = present(
        settings
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok()),
        "settings of Gemini in the project",
    );
    assert!(settings["hooks"].is_object());
    let mut events = commands(&settings["hooks"]);
    events.retain(|command| {
        command.contains("event-bridge") && !command.contains("background-shell-hint-bridge")
    });
    let by_variable = |command: &&str| command.contains("env:KANGENTIC_EVENTS_PATH");
    assert!(!events.is_empty() && events.iter().all(by_variable));

    let file = present(desk.newest_of_sessions("events.jsonl"), "file of events");
    assert!(file.starts_with(desk.project.path().join(".kangentic/sessions")));

    write_event(&file, json!({ "type": "tool_start", "tool": "Read" }));
    poll(|| some_session_is(page, "thinking")).to_be(true);
    write_event(&file, json!({ "type": "idle" }));
    poll(|| some_session_is(page, "idle")).to_be(true);
}
