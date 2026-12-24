//! What Qwen's modules read out of a text.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agents_antigravity_qwen::qwen_code::QwenAdapter;
use kangentic_agents_antigravity_qwen::qwen_code::accounts::account_support;
use kangentic_agents_antigravity_qwen::qwen_code::cleanup::clean_qwen_transcript;
use kangentic_agents_antigravity_qwen::qwen_code::command::*;
use kangentic_agents_antigravity_qwen::qwen_code::home::project_slug;
use kangentic_agents_antigravity_qwen::qwen_code::session_text::*;
use kangentic_agents_antigravity_qwen::qwen_code::submission::extract_user_turn;
use kangentic_agents_antigravity_qwen::qwen_code::transcript::*;
use kangentic_agents_antigravity_qwen::spawn::IdentifyRejectedHomeSettings;
use serde_json::{Value, json};

use crate::load;
use crate::support::Cleanup;

#[test]
fn reads_a_record() {
    for case in load("qwen-session-history") {
        case.assert_returns(&parse_session_history(&case.argument::<String>(0)));
    }
    for case in load("qwen-turn-usage") {
        case.assert_returns(&turn_usage(Some(&case.argument::<Value>(0))));
    }
    assert!(turn_usage(None).is_none());
    for case in load("qwen-response-text") {
        case.assert_returns(&function_response_text(Some(&case.argument::<Value>(0))));
    }
    for case in load("qwen-user-turn") {
        let turn = extract_user_turn(&case.argument::<String>(0)).map(|turn| {
            let sent_at = turn.timestamp_ms.map(kangentic_shared_types::Number::new);
            json!({ "timestampMs": sent_at, "text": turn.text })
        });
        case.assert_returns(&turn);
    }
}

#[test]
fn finds_the_conversation_and_the_model() {
    for case in load("qwen-session-start") {
        case.assert_returns(&parse_session_start(&case.argument::<String>(0)));
    }
    for case in load("qwen-hook-session") {
        case.assert_returns(&session_id_from_hook(&case.argument::<String>(0)));
    }
    for case in load("qwen-output-session") {
        case.assert_returns(&session_id_from_output(&case.argument::<String>(0)));
    }
    for case in load("qwen-model-from-command") {
        case.assert_returns(&configured_model_from_command(&case.argument::<String>(0)));
    }
    for case in load("qwen-injection") {
        case.assert_returns(&injection_sequence(&case.argument(0)));
    }
    let event = parse_event(r#"{"ts":1,"type":"idle"}"#);
    assert_eq!(json!(event), json!({ "ts": 1, "type": "idle" }));
    assert!(parse_event("not json").is_none());
    assert!(parse_status("{}").is_none());
}

#[test]
fn reads_a_terminal() {
    let none: IdentifyRejectedHomeSettings = Arc::new(|_, _| None);
    for case in load("qwen-startup") {
        let output: String = case.argument(0);
        case.assert_returns(&identify_user_setup_failure(&output, "/settings.json", &none));
    }
    for case in load("qwen-idle") {
        case.assert_returns(&shows_idle_prompt(&case.argument::<String>(0)));
    }
    for case in load("qwen-cleanup") {
        case.assert_returns(&clean_qwen_transcript(&case.argument::<String>(0), &Cleanup));
    }
}

#[test]
fn names_a_project() {
    for case in load("qwen-slug") {
        let platform = match case.argument::<String>(1).as_str() {
            "win32" => Platform::Windows,
            "darwin" => Platform::MacOs,
            _ => Platform::Linux,
        };
        case.assert_returns(&project_slug(&case.argument::<String>(0), platform));
    }
}

#[test]
fn declares_what_the_original_does() {
    type Qwen = QwenAdapter;
    for case in load("qwen-versions") {
        let version: Option<String> = case.argument(0);
        let version = version.as_deref();
        case.assert_returns(&[
            supports_mcp_config_flag(version),
            supports_auto_approval_mode(version),
        ]);
    }
    for case in load("qwen-accounts") {
        let support = account_support();
        case.assert_returns(&json!({
            "keys": support.key_env_vars,
            "overriding": support.base.overriding_credential_env_vars,
            "file": support.env_file_var,
        }));
    }
    for case in load("qwen-facts") {
        let first_output = ["", "x", "a\x1b[?25lb"].map(Qwen::detect_first_output);
        let files = Qwen::REMOTE_FILES;
        let tools = Qwen::file_change_tools().into_iter();
        let tools = tools.map(|tool| json!({ "tool": tool.tool, "pathField": tool.path_field }));
        let variables = [("name".to_owned(), "test".to_owned())];
        case.assert_returns(&json!({
            "name": Qwen::NAME,
            "displayName": Qwen::DISPLAY_NAME,
            "sessionType": Qwen::SESSION_TYPE,
            "processNames": Qwen::PROCESS_NAMES,
            "reportsCompaction": Qwen::REPORTS_COMPACTION,
            "supportsCallerSessionId": Qwen::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": Qwen::RESUME_PROMPT_DELIVERY,
            "kangenticMcp": Qwen::KANGENTIC_MCP,
            "backgroundCommands": Qwen::BACKGROUND_COMMANDS,
            "supportsWslCli": Qwen::SUPPORTS_WSL_CLI,
            "remoteCliName": Qwen::REMOTE_CLI_NAME,
            "remoteFiles": { "home": files.home, "project": files.project },
            "permissions": Qwen::permissions(),
            "defaultPermission": Qwen::DEFAULT_PERMISSION,
            "fileChangeTools": tools.collect::<Vec<_>>(),
            "answerCapabilities": Qwen::answer_capabilities(),
            "exitSequence": Qwen::EXIT_SEQUENCE,
            "canEscalate": Qwen::CAN_ESCALATE_ON_VERIFICATION_FAILURE,
            "firstOutput": first_output,
            "template": Qwen::interpolate_template("{{name}} - {{unknown}} - {{name}}", &variables.into()),
            "scopesTranscriptReadsByTime": Qwen::SCOPES_TRANSCRIPT_READS_BY_TIME,
            "subagentSpawnToolName": Qwen::SUBAGENT_SPAWN_TOOL_NAME,
            "reportsTurnEnd": Qwen::REPORTS_TURN_END,
            "activity": Qwen::ACTIVITY,
            "statusIsFullRewrite": Qwen::STATUS_FILE_IS_FULL_REWRITE,
            "historyIsFullRewrite": Qwen::SESSION_HISTORY_IS_FULL_REWRITE,
            "followsSessionStartMoves": Qwen::FOLLOWS_SESSION_START_MOVES,
        }));
    }
}
