//! What Copilot prints and what its files say, from their text alone: `record/copilot-texts.ts`.

use kangentic_agent_copilot::copilot::*;
use kangentic_agent_copilot::{ActivityDetection, SettingsChangeSpec};
use kangentic_shared_types::SubmissionContextType;
use serde_json::json;

use crate::computer::{Computer, LINUX, WINDOWS};
use crate::fake_disk::FakeDisk;
use crate::outside::printed;
use crate::{assert_constant, each_case, finish};

#[test]
fn reads_what_the_cli_prints() {
    each_case("copilot-version", |case| {
        case.assert_returns(&parse_copilot_version(&case.argument::<String>(0)));
    });
    each_case("copilot-stream", |case| {
        let mut parser = CopilotStreamParser::default();
        let parts: Vec<String> = case.argument(0);
        let answers = parts.iter().map(|part| parser.parse_telemetry(part));
        case.assert_returns(&answers.collect::<Vec<_>>());
    });
    each_case("copilot-setup-failure", |case| {
        let failure = CopilotAdapter::identify_user_setup_failure(&case.argument::<String>(0));
        case.assert_returns(&failure);
    });
    each_case("copilot-first-output", |case| {
        case.assert_returns(&CopilotAdapter::detect_first_output(
            &case.argument::<String>(0),
        ));
    });
}

#[test]
fn reads_an_answer() {
    each_case("copilot-answer-events", |case| {
        let mut reducer = CopilotAnswerReducer::default();
        let text: String = case.argument(0);
        let events = text
            .split('\n')
            .map(|line| Vec::from_iter(reducer.read(line)));
        case.assert_returns(&events.collect::<Vec<_>>());
    });
    each_case("copilot-answer", |case| {
        case.assert_result(&extract_copilot_answer(&case.argument::<String>(0)));
    });
}

#[test]
fn names_a_model() {
    each_case("copilot-model-name", |case| {
        let id: String = case.argument(0);
        let shown = CopilotAdapter::model_display_name(&format!(" {id} "));
        case.assert_returns(&(prettify_model_id(&id), shown));
    });
    each_case("copilot-command-model", |case| {
        let command: String = case.argument(0);
        let model = CopilotAdapter::configured_model_from_command(&command);
        case.assert_returns(&(copilot_model_flag_value(&command), model));
    });
}

#[test]
fn reads_and_types_commands() {
    each_case("copilot-recent-commands", |case| {
        case.assert_returns(&read_recent_copilot_commands(&case.argument::<String>(0)));
    });
    each_case("copilot-event-line", |case| {
        case.assert_returns(&CopilotAdapter::parse_event(&case.argument::<String>(0)));
    });
    each_case("copilot-injection", |case| {
        let [model, effort]: [Option<String>; 2] = [1, 3].map(|index| case.argument(index));
        let change = SettingsChangeSpec {
            model_changed: case.argument(0),
            model: model.as_deref(),
            effort_changed: case.argument(2),
            effort: effort.as_deref(),
        };
        case.assert_returns(&CopilotAdapter::injection_sequence(change));
    });
    for (fixture, platform) in [
        ("copilot-session-folder-name-linux", LINUX),
        ("copilot-session-folder-name-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            case.assert_returns(&is_session_folder_name(
                &case.argument::<String>(0),
                platform,
            ));
        });
    }
}

#[test]
fn says_what_copilot_can_do() {
    let events = copilot_hook_events().unwrap();
    let events = events
        .iter()
        .map(|hook| json!({ "event": hook.event, "type": hook.event_type, "directives": hook.directives }));
    assert_constant("copilot-hook-events", &events.collect::<Vec<_>>());

    let verifies = [
        SubmissionContextType::Paste,
        SubmissionContextType::CommandInjection,
    ]
    .map(CopilotAdapter::verifies_submission);
    let remote_files = CopilotAdapter::REMOTE_FILES;
    assert!(remote_files.private.is_empty());
    assert_eq!(CopilotAdapter::ACTIVITY, ActivityDetection::HooksAndPty);
    assert_constant(
        "copilot-facts",
        &json!({
            "name": CopilotAdapter::NAME,
            "displayName": CopilotAdapter::DISPLAY_NAME,
            "reportsCompaction": CopilotAdapter::REPORTS_COMPACTION,
            "sessionType": CopilotAdapter::SESSION_TYPE,
            "processNames": CopilotAdapter::PROCESS_NAMES,
            "supportsCallerSessionId": CopilotAdapter::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": if CopilotAdapter::TYPES_RESUME_PROMPT { "typed" } else { "argument" },
            "kangenticMcp": if CopilotAdapter::HAS_MCP_PER_SESSION { "per-session" } else { "none" },
            "backgroundCommands": CopilotAdapter::BACKGROUND_COMMANDS,
            "permissions": CopilotAdapter::permissions(),
            "defaultPermission": CopilotAdapter::DEFAULT_PERMISSION,
            "supportsWslCli": CopilotAdapter::SUPPORTS_WSL_CLI,
            "remoteCliName": CopilotAdapter::REMOTE_CLI_NAME,
            "remoteFiles": { "home": remote_files.home, "project": remote_files.project },
            "remoteSessionFiles": COPILOT_REMOTE_SESSION_FILES,
            "isFullRewrite": CopilotAdapter::STATUS_FILE_IS_FULL_REWRITE,
            "reportsTurnEnd": CopilotAdapter::REPORTS_TURN_END,
            "activity": "hooks_and_pty",
            "needsSessionIdToVerify": CopilotAdapter::NEEDS_AGENT_SESSION_ID_TO_VERIFY,
            "escalates": CopilotAdapter::ESCALATES_FAILED_VERIFICATION,
            "verifies": verifies,
            "exitSequence": CopilotAdapter::EXIT_SEQUENCE,
            "answerCapabilities": CopilotAdapter::answer_capabilities(),
            "backgroundCommandSpec": copilot_background_command_spec(),
        }),
    );
}

/// `detect returns found: true with override path` of the original's `copilot-adapter.test.ts`, and the paths it
/// looks in when `PATH` has no Copilot.
#[test]
fn finds_the_cli() {
    use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;

    for (path, given) in [
        ("/opt/copilot", Some("/opt/copilot")),
        ("/usr/local/bin/copilot", None),
        ("/home/dev/.local/bin/copilot", None),
    ] {
        let disk = FakeDisk::default();
        disk.put(path, "#!");
        let computer =
            Computer::with_programs(LINUX, disk, |_| printed("GitHub Copilot CLI 1.0.88.\n"));
        let adapter = CopilotAdapter::new(computer.services());
        let info = finish(adapter.detect(given, DetectOptions::default()));
        let found = (info.found, info.path.as_deref(), info.version.as_deref());
        assert_eq!(found, (true, Some(path), Some("1.0.88")));
    }
}
