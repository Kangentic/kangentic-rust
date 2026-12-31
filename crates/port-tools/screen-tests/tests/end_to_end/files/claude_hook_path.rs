//! The hooks that the program writes for Claude run in a shell, and what they say reaches the program.
//!
//! Here the mock reads the settings it was started with and runs their commands as Claude does. A wrong quote, a wrong path of the bridge
//! or a mangled word would show nowhere else.
use std::fs;

use serde_json::Value;

use crate::agents::Desk;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{activity, events, wait_for_task_scrollback};

pub const FILE: File = File::free(&[(
    "hook commands from settings.json run through a shell and drive the activity state",
    runs_its_hooks,
)]);

fn runs_its_hooks() {
    let environment = [("MOCK_CLAUDE_RUN_HOOKS", "1")];
    let desk = Desk::start_with("claude-hook-path", &["claude"], "default", &environment);
    let page = &desk.page;
    let task = desk.plan("Hook path", "Run the real hook commands");
    // The mock says this after its last hook.
    let session = wait_for_task_scrollback(page, &task, "MOCK_CLAUDE_HOOKS_DONE:", 25_000).session;

    let seen = poll(|| events(page).remove(&session).unwrap_or_default())
        .timeout(15_000)
        .until(|seen| {
            let kinds = ["session_start", "prompt", "tool_start", "tool_end", "idle"];
            kinds
                .iter()
                .all(|kind| seen.iter().any(|event| event["type"] == *kind))
        });
    let place = |kind: &str| seen.iter().position(|event| event["type"] == kind);
    let told = |kind: &str| place(kind).map_or(&Value::Null, |place| &seen[place]);
    let named = |event: &Value| {
        let part = |name: &str| event[name].as_str().unwrap_or_default().to_owned();
        [part("tool"), part("toolId"), part("detail")]
    };
    assert_eq!(
        named(told("tool_start")),
        ["Read", "toolu_mock_hook_path_1", "hello.txt"]
    );
    assert_eq!(
        named(told("tool_end"))[..2],
        ["Read", "toolu_mock_hook_path_1"]
    );
    let last_end = seen.iter().rposition(|event| event["type"] == "idle");
    assert!(last_end > place("tool_end"));

    let lines = fs::read_to_string(desk.session_folder(&session).join("events.jsonl"))
        .expect("the events of the session");
    let start = lines
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|event| event["type"] == "session_start");
    let told = start
        .as_ref()
        .and_then(|start| start["hookContext"].as_str());
    assert!(told.is_some_and(|told| told.contains("\"hook_event_name\":\"SessionStart\"")));

    poll(|| activity(page).remove(&session))
        .timeout(15_000)
        .to_be(Some("idle".to_owned()));
}
