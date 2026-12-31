//! The settings that Claude starts with have our hooks, and what these write changes the mark on the task's card.
//!
//! The mock runs no hooks here, so a test writes what they would. `claude_hook_path` runs them.
use std::fs;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::agents::{Desk, write_event};
use crate::board::{create_task, drag_task, wait_for_board};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::runner::{File, shared};
use crate::sessions::{activity, wait_for_scrollback, wait_for_session_of};
use crate::steps::set_timeout;

pub const FILE: File = File::sharing(&[
    (
        "Claude Agent -- Merged Settings Hooks > merged settings file contains event-bridge hooks",
        has_our_hooks,
    ),
    (
        "Claude Agent -- Activity State > a fresh session is thinking, and its events take it and the mark of its card to idle and back",
        marks_its_card,
    ),
]);

fn desk() -> Rc<Desk> {
    let desk = shared(|| Desk::start("activity-detection", &["claude"], "default"));
    desk.page.press("Escape");
    wait_for_board(&desk.page);
    desk
}

/// The commands of the hooks of one kind.
fn commands(hooks: &Value) -> Vec<&str> {
    let entries = hooks.as_array().into_iter().flatten();
    entries
        .filter_map(|entry| entry["hooks"].as_array())
        .flatten()
        .filter_map(|hook| hook["command"].as_str())
        .collect()
}

fn has_our_hooks() {
    let desk = desk();
    let title = "Hooks check";
    create_task(&desk.page, title, "Check hooks in merged settings");
    drag_task(&desk.page, title, "Code Review");
    wait_for_scrollback(&desk.page, "MOCK_CLAUDE_SESSION:", 15_000);
    // It works at once in this column too, though nobody calls it one for agents.
    let session = wait_for_session_of(&desk.page, title, 10_000);
    poll(|| activity(&desk.page).remove(&session))
        .timeout(10_000)
        .to_be(Some("thinking".to_owned()));

    let file = present(
        desk.newest_of_sessions("settings.json"),
        "settings of a session",
    );
    let text = fs::read_to_string(file).expect("the settings of the session");
    let settings: Value = serde_json::from_str(&text).expect("settings in JSON");
    let hooks = &settings["hooks"];
    assert!(hooks.is_object());
    let calls = |kind: &str, event: &str| {
        let is_ours = |command: &&str| command.contains("event-bridge") && command.contains(event);
        commands(&hooks[kind]).iter().any(is_ours)
    };
    assert!(hooks["PreToolUse"].is_array());
    assert_ne!(hooks["PreToolUse"], json!([]));
    assert!(calls("PreToolUse", "tool_start"));
    assert!(hooks["UserPromptSubmit"].is_array());
    assert!(calls("UserPromptSubmit", "prompt"));
    assert!(hooks["Stop"].is_array());
    assert!(calls("Stop", "idle"));
    let stop = commands(&hooks["Stop"])[0];
    let after = stop
        .split_once(".kangentic/sessions/")
        .map(|(_, after)| after);
    assert!(
        after.is_some_and(|after| after.contains("events.jsonl")),
        "{stop}"
    );
}

fn marks_its_card() {
    set_timeout(135_000);
    let desk = desk();
    let page = &desk.page;
    let title = "Marked card";
    create_task(page, title, "Test the marks of the card");
    drag_task(page, title, "Planning");
    wait_for_scrollback(page, "MOCK_CLAUDE_SESSION:", 15_000);
    let session = wait_for_session_of(page, title, 10_000);
    let events = desk.session_folder(&session).join("events.jsonl");
    let is = |state: &str| {
        poll(|| activity(page).remove(&session))
            .timeout(10_000)
            .to_be(Some(state.to_owned()));
    };
    let card = page
        .locator("[data-swimlane-name=\"Planning\"]")
        .locator("[data-task-id]")
        .having_text(title);
    let mark = card.locator("[data-card-title-row] svg[data-mark]").first();

    // A new session works on its prompt at once, and the mock tells of no end.
    is("thinking");
    expect(&mark).to_have_attribute("data-mark", "agent-working");
    write_event(&events, json!({ "type": "idle" }));
    is("idle");
    expect(&mark).to_have_attribute("data-mark", "agent-idle");
    write_event(&events, json!({ "type": "tool_start", "tool": "Read" }));
    is("thinking");
    expect(&mark).to_have_attribute("data-mark", "agent-working");
    // The mock names no model, so the foot of the card still says that the agent starts.
    expect(&card.locator(".animate-spin").first()).to_be_visible();
}
