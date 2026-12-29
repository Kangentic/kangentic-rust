//! What each agent's screen says when it does not start. The recordings are those of the agents' own crates. A screen that
//! is read by another agent's rules leaves the user with a dead terminal and no word about it.

use kangentic_agent_core::adapter::AgentAdapter;
use kangentic_port_fixtures::load;
use kangentic_shared_types::StartupScreenFacts;
use serde_json::{Value, json};

use super::computer::Computer;

/// The folder of an agent's own crate.
fn of(agent: &str) -> String {
    format!("{}/../adapters/{agent}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn a_login_that_is_missing_is_found_on_the_screen() {
    let computer = Computer::new();
    for (name, folder, recording) in [
        ("copilot", "copilot", "copilot-setup-failure"),
        ("cursor", "cursor", "cursor-setup-failure"),
        ("droid", "droid", "droid-setup-failure"),
        ("grok", "grok", "grok-setup-failure"),
        ("warp", "warp", "warp-setup-failure"),
    ] {
        let agent = computer.agents.get(name).expect("an agent");
        for case in load(&of(folder), recording) {
            let screen: String = case.argument(0);
            case.assert_returns(&agent.identify_user_setup_failure(&screen));
        }
    }
    // Their recordings hold more than this one answer, so a line of each stands here.
    for (name, line) in [
        (
            "claude",
            "Authentication required · Sign in again to continue",
        ),
        ("gemini", "Authentication consent could not be obtained."),
        (
            "opencode",
            "Authentication is missing or has expired (the endpoint is likely behind an SSO or \
             identity-aware proxy).",
        ),
    ] {
        let agent = computer.agents.get(name).expect("an agent");
        let found = agent.identify_user_setup_failure(line);
        let expected = json!({ "failure": "login_required", "line": line });
        assert_eq!(json!(found), expected, "{name}");
    }
}

/// What the recording of Codex holds of one screen, besides the dialog that only its own crate knows.
fn codex_reads(agent: &dyn AgentAdapter, screen: &str) -> Value {
    json!({
        "screen": agent.names_startup_screen(screen),
        "setup": agent.identify_user_setup_failure(screen),
        "missing": agent.names_missing_conversation(screen, "00000000-0000-4000-8000-000000000000"),
        "notice": agent.describe_startup_failure(screen),
    })
}

#[test]
fn a_start_that_failed_is_told_as_the_original_tells_it() {
    let computer = Computer::new();
    let codex = computer.agents.get("codex").expect("an agent");
    let recording = format!("{}/fixtures/codex-startup-failure.json", of("codex"));
    let recording = std::fs::read_to_string(recording).expect("a recording");
    let recording: Value = serde_json::from_str(&recording).expect("a recording");
    for case in recording["cases"].as_array().expect("cases") {
        let screen = case["input"][0].as_str().expect("a screen");
        let mut expected = case["output"].clone();
        let _ = expected.as_object_mut().expect("answers").remove("dialog");
        assert_eq!(codex_reads(&**codex, screen), expected);
    }
    for case in load(&of("codex"), "codex-startup-screen-waits") {
        let facts = StartupScreenFacts {
            hook_trust: case.argument(1),
        };
        case.assert_returns(&codex.startup_screen_waits_on_user(case.argument(0), &facts));
    }

    let antigravity = computer.agents.get("antigravity").expect("an agent");
    for case in load(&of("antigravity"), "agy-startup") {
        let screen: String = case.argument(0);
        case.assert_returns(&json!({
            "screen": antigravity.names_startup_screen(&screen),
            "failure": antigravity.identify_user_setup_failure(&screen),
        }));
    }
    let facts = StartupScreenFacts { hook_trust: None };
    for case in load(&of("antigravity"), "agy-startup-waits") {
        case.assert_returns(&antigravity.startup_screen_waits_on_user(case.argument(0), &facts));
    }
}

/// The app shows the terminal once the agent has drawn something.
#[test]
fn the_first_output_of_an_agent_is_noticed() {
    let computer = Computer::new();
    for agent in ["copilot", "cursor", "grok"] {
        let adapter = computer.agents.get(agent).expect("an agent");
        for case in load(&of(agent), &format!("{agent}-first-output")) {
            let data: String = case.argument(0);
            case.assert_returns(&adapter.detect_first_output(&data));
        }
    }
    for agent in computer.agents.adapters() {
        assert!(!agent.detect_first_output(""), "{}", agent.name());
    }
}
