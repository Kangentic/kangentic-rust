//! What Cursor prints and what its files say, from their text alone: `record/cursor-texts.ts`.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_cursor::*;
use kangentic_agent_cursor::{ActivityDetection, SessionReading, SettingsChangeSpec};
use kangentic_agent_launch::accounts::{AgentAccountSupport, sessions_can_move};
use kangentic_agent_launch::launch::FreshSessionAgent;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::computer::{Computer, LINUX, SetClock};
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::outside::{failed, printed};
use crate::{assert_constant, each_case, finish, value_argument};

fn parser() -> CursorStreamParser {
    CursorStreamParser::new(Arc::default(), SetClock::at(RECORDED_AT_MS))
}

fn adapter() -> CursorAdapter {
    CursorAdapter::new(Computer::new(LINUX, FakeDisk::default()).services())
}

#[test]
fn reads_what_the_cli_prints() {
    each_case("cursor-version", |case| {
        case.assert_returns(&parse_cursor_version(&case.argument::<String>(0)));
    });
    each_case("cursor-stream", |case| {
        let mut parser = parser();
        let parts: Vec<String> = case.argument(0);
        let answers = parts.iter().map(|part| parser.parse_telemetry(part));
        case.assert_returns(&answers.collect::<Vec<_>>());
    });
    each_case("cursor-setup-failure", |case| {
        let failure = CursorAdapter::identify_user_setup_failure(&case.argument::<String>(0));
        case.assert_returns(&failure);
    });
    each_case("cursor-first-output", |case| {
        case.assert_returns(&CursorAdapter::detect_first_output(
            &case.argument::<String>(0),
        ));
    });
}

/// `replays a recorded interactive Cursor session to its status bar` of the original's `cursor-stream-parser.test.ts`.
#[test]
fn follows_the_status_bar_of_a_recorded_session() {
    let recording = include_str!(
        "../../../../../../../tests/captures/fixtures/demo/contoso-web-cursor-integration.json"
    );
    let recording: Value = serde_json::from_str(recording).unwrap();
    let mut parser = parser();
    let parts = recording["stream"].as_array().unwrap().iter();
    let readings = parts.filter_map(|part| parser.parse_telemetry(part["data"].as_str().unwrap()));
    let usages: Vec<_> = readings
        .filter_map(|reading: SessionReading| reading.usage)
        .collect();
    let windows = usages
        .iter()
        .filter_map(|usage| usage.context_window.as_ref());
    let percents: Vec<f64> = windows
        .filter_map(|window| window.used_percentage.map(|percent| percent.get()))
        .collect();
    assert!(percents.len() > 1);
    assert!(percents.is_sorted());
    assert_eq!(percents.last(), Some(&9.2));
    let mut models = usages.iter().filter_map(|usage| usage.model.as_ref());
    assert!(models.all(|model| model.display_name == "Auto"));
}

#[test]
fn reads_an_answer() {
    each_case("cursor-answer-events", |case| {
        let mut reducer = CursorAnswerReducer::default();
        let text: String = case.argument(0);
        let events = text
            .split('\n')
            .map(|line| Vec::from_iter(reducer.read(line)));
        case.assert_returns(&events.collect::<Vec<_>>());
    });
    each_case("cursor-answer", |case| {
        case.assert_result(&extract_cursor_answer(&case.argument::<String>(0)));
    });
    each_case("cursor-init-line", |case| {
        case.assert_returns(&cursor_init_session_id(&case.argument::<String>(0)));
    });
}

#[test]
fn reads_the_id_and_the_events_of_a_session() {
    each_case("cursor-event-line", |case| {
        case.assert_returns(&parse_cursor_hook_event(&case.argument::<String>(0)));
    });
    each_case("cursor-hook-session", |case| {
        case.assert_returns(&cursor_session_id_from_hook(&case.argument::<String>(0)));
    });
    each_case("cursor-output-session", |case| {
        let id = CursorAdapter::session_id_from_output(&case.argument::<String>(0));
        case.assert_returns(&id);
    });
}

#[test]
fn reads_a_message() {
    each_case("cursor-user-text", |case| {
        let text: String = case.argument(0);
        let clock = cursor_user_timestamp_ms(&text).unwrap_or(0);
        case.assert_returns(&json!([cursor_displayed_user_text(&text), clock]));
    });
    each_case("cursor-clock", |case| {
        let clock = parse_cursor_clock(&case.argument::<String>(0));
        case.assert_returns(&clock.unwrap_or(0));
    });
    each_case("cursor-minute-mark", |case| {
        case.assert_returns(&cursor_minute_mark(case.argument(0)));
    });
    each_case("cursor-blocks", |case| {
        let content = value_argument(case, 0).unwrap();
        case.assert_returns(&cursor_assistant_blocks(&content, "u"));
    });
    each_case("cursor-slug", |case| {
        case.assert_returns(&cursor_project_slug(&case.argument::<String>(0)));
    });
}

/// `CursorModelCatalog` as it is recorded.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
    models: Vec<String>,
    display_names: IndexMap<String, String>,
}

#[test]
fn finds_the_id_of_a_model() {
    each_case("cursor-models-list", |case| {
        let catalog = parse_cursor_models_output(&case.argument::<String>(0));
        case.assert_returns(
            &json!({ "models": catalog.models, "displayNames": catalog.display_names }),
        );
    });
    let recorded = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "cursor-catalog");
    let catalog: Catalog = recorded[0].argument(0);
    let own_ids = catalog
        .models
        .iter()
        .map(|id| resolve_cursor_model_id(id, &catalog.models, &catalog.display_names));
    recorded[0].assert_returns(&own_ids.collect::<Vec<_>>());
    let unknown = Catalog {
        models: Vec::new(),
        display_names: IndexMap::new(),
    };
    each_case("cursor-resolve-model", |case| {
        let known = if case.argument(1) { &catalog } else { &unknown };
        let id = resolve_cursor_model_id(
            &case.argument::<String>(0),
            &known.models,
            &known.display_names,
        );
        case.assert_returns(&id);
    });
    let adapter = adapter();
    each_case("cursor-command-model", |case| {
        case.assert_returns(&adapter.configured_model_from_command(&case.argument::<String>(0)));
    });
    each_case("cursor-injection", |case| {
        let [model, effort]: [Option<String>; 2] = [1, 3].map(|index| case.argument(index));
        let change = SettingsChangeSpec {
            model_changed: case.argument(0),
            model: model.as_deref(),
            effort_changed: case.argument(2),
            effort: effort.as_deref(),
        };
        case.assert_returns(&adapter.injection_sequence(change));
    });
}

#[test]
fn says_what_cursor_can_do() {
    let accounts = CursorAdapter::accounts();
    assert_eq!(sessions_can_move(Some(&accounts)), Some(true));
    let AgentAccountSupport::KeyFile(keys) = accounts else {
        unreachable!("Cursor's accounts are files of keys");
    };
    assert_eq!(keys.env_file_var, None);
    let remote_files = CursorAdapter::REMOTE_FILES;
    assert!(remote_files.private.is_empty());
    assert_eq!(CursorAdapter::ACTIVITY, ActivityDetection::HooksAndPty);
    let adapter = adapter();
    assert!(adapter.can_create_session_id());
    assert_constant(
        "cursor-facts",
        &json!({
            "name": CursorAdapter::NAME,
            "displayName": CursorAdapter::DISPLAY_NAME,
            "reportsCompaction": CursorAdapter::REPORTS_COMPACTION,
            "sessionType": CursorAdapter::SESSION_TYPE,
            "supportsCallerSessionId": adapter.supports_caller_session_id(),
            "resumePromptDelivery": if CursorAdapter::TYPES_RESUME_PROMPT { "typed" } else { "argument" },
            "kangenticMcp": if CursorAdapter::HAS_MCP_PER_SESSION { "per-session" } else { "none" },
            "transcriptHasTimestamps": CursorAdapter::TRANSCRIPT_HAS_TIMESTAMPS,
            "accounts": {
                "kind": "key-file",
                "keyEnvVars": keys.key_env_vars,
                "overridingCredentialEnvVars": keys.base.overriding_credential_env_vars,
            },
            "permissions": CursorAdapter::permissions(),
            "defaultPermission": CursorAdapter::DEFAULT_PERMISSION,
            "supportsWslCli": CursorAdapter::SUPPORTS_WSL_CLI,
            "remoteCliName": CursorAdapter::REMOTE_CLI_NAME,
            "remoteFiles": { "home": remote_files.home, "project": remote_files.project },
            "isFullRewrite": CursorAdapter::STATUS_FILE_IS_FULL_REWRITE,
            // The port has no method for what always answers nothing: a status line and a verifier.
            "status": null,
            "reportsTurnEnd": CursorAdapter::REPORTS_TURN_END,
            "activity": "hooks_and_pty",
            "verifies": [null, null],
            "injectionVerifier": null,
            "exitSequence": CursorAdapter::EXIT_SEQUENCE,
            "answerCapabilities": CursorAdapter::answer_capabilities(),
            "binaries": ["cursor-agent", "agent"],
        }),
    );
}

/// The `detect` cases of the original's `cursor-adapter.test.ts`: a given path, a program that does not run, and one
/// that is not Cursor.
#[test]
fn finds_the_cli() {
    let detect = |given: Option<&str>, path: &str, says: Option<&'static str>| {
        let computer = Computer::with_programs(LINUX, FakeDisk::default(), move |_| match says {
            Some(version) => printed(version),
            None => failed("not-started"),
        });
        let adapter = CursorAdapter::new(computer.with_program(path).services());
        let info = finish(adapter.detect(given, DetectOptions::default()));
        (info.found, info.version.clone())
    };
    let version = |version: &str| (true, Some(version.to_owned()));
    let given = "/custom/path/agent";
    assert_eq!(
        detect(Some(given), given, Some("2026.09.23-abc\n")),
        version("2026.09.23-abc")
    );
    assert!(!detect(Some(given), given, None).0);
    for path in ["/usr/local/bin/cursor-agent", "/home/dev/.local/bin/agent"] {
        assert_eq!(
            detect(None, path, Some("Cursor Agent 1.2.3")),
            version("1.2.3")
        );
    }
    // Grok's program is called `agent` as well.
    let other = detect(
        None,
        "/home/dev/.local/bin/agent",
        Some("grok 0.2.106 (bc7e5a9)"),
    );
    assert_eq!(other, (false, None));
}
