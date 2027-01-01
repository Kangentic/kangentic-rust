//! What Antigravity's modules read out of a text.

use kangentic_agent_antigravity::antigravity::AntigravityAdapter;
use kangentic_agent_antigravity::antigravity::answer::*;
use kangentic_agent_antigravity::antigravity::capabilities::*;
use kangentic_agent_antigravity::antigravity::cleanup::clean_antigravity_transcript;
use kangentic_agent_antigravity::antigravity::print::extract_print_result;
use kangentic_agent_antigravity::antigravity::session_text::*;
use kangentic_agent_antigravity::antigravity::startup::*;
use kangentic_agent_antigravity::antigravity::status::*;
use kangentic_agent_antigravity::antigravity::transcript::*;
use kangentic_agent_common::agent::cli::cli_target::place_from_stored;
use kangentic_agent_launch::conversation::TranscriptPageRead;
use serde_json::{Map, Value, json};

use crate::fake_disk::FakeDisk;
use crate::load;
use crate::support::{Cleanup, PageRequest};

const ID: &str = "6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f";
/// `now` of the recordings.
const NOW_MS: i64 = 1_798_113_600_000;
const FILE: &str = "/s/transcript.jsonl";

/// The original writes the members of the entry for what was left out in another order than the app's type does.
fn with_the_marker_in_order(mut entries: Value) -> Value {
    let marker = entries.get_mut(0).and_then(Value::as_object_mut);
    let is_step = |marker: &Map<String, Value>| marker["uuid"].as_str().unwrap().contains("step-");
    if let Some(marker) = marker.filter(|marker| !is_step(marker)) {
        for name in ["kind", "subtype", "uuid", "ts", "earlierHistory", "text"] {
            let Some(member) = marker.shift_remove(name) else {
                continue;
            };
            marker.insert(name.to_owned(), member);
        }
    }
    entries
}

#[test]
fn reads_the_status_line() {
    for case in load("agy-status") {
        let mut told = json!(parse_status(&case.argument::<String>(0)));
        // The app's type names the session last, and agy's parser first. Nobody reads the order.
        if let Some(members) = told.as_object_mut()
            && let Some(id) = members.shift_remove("firstCaptureSessionId")
        {
            members.shift_insert(0, "firstCaptureSessionId".to_owned(), id);
        }
        case.assert_returns(&told);
    }
    for case in load("agy-status-events") {
        let previous: Option<String> = case.argument(1);
        let raw: String = case.argument(0);
        case.assert_returns(&parse_status_events(
            &raw,
            previous.as_deref(),
            case.argument(2),
        ));
    }
    let event = parse_event(r#"{"ts":1,"type":"idle"}"#);
    assert_eq!(json!(event), json!({ "ts": 1, "type": "idle" }));
    for line in ["not json", "null", "[]", r#""x""#] {
        assert!(parse_event(line).is_none(), "{line}");
    }
}

#[test]
fn reads_a_conversation() {
    for case in load("agy-transcript") {
        let disk = FakeDisk::default();
        disk.put("/transcript.jsonl", case.argument::<String>(0));
        let id: Option<String> = case.argument(1);
        let parsed = parse_transcript_file(&disk, "/transcript.jsonl", id.as_deref(), u64::MAX);
        case.assert_returns(&parsed.entries);
    }
    for case in load("agy-transcript-file") {
        let (disk, id) = (FakeDisk::of(&case), case.argument::<Option<String>>(1));
        let parsed = parse_transcript_file(&disk, FILE, id.as_deref(), case.argument(2));
        let entries = with_the_marker_in_order(json!(parsed.entries));
        case.assert_returns(&json!({ "entries": entries, "sourcePath": parsed.source_path }));
    }
    for case in load("agy-transcript-page") {
        let request = case.argument::<PageRequest>(1).into();
        let read = read_transcript_page(&FakeDisk::of(&case), &|| NOW_MS, ID, FILE, &request);
        let TranscriptPageRead::Page(page) = read else {
            panic!("no page: {read:?}")
        };
        let mut page: Value = serde_json::to_value(page.of_conversation(ID.to_owned())).unwrap();
        page.as_object_mut().unwrap().shift_remove("conversationId");
        page["entries"] = with_the_marker_in_order(page["entries"].take());
        case.assert_returns(&json!({ "status": "ok", "page": page }));
    }
    for case in load("agy-user-turn") {
        let turn = extract_user_turn(&case.argument::<String>(0));
        let turn = turn.map(|turn| {
            let sent_at = turn.timestamp_ms.map(kangentic_shared_types::Number::new);
            json!({ "timestampMs": sent_at, "text": turn.text })
        });
        case.assert_returns(&turn);
    }
}

/// `transcriptToolCounts` of the adapter.
#[test]
fn counts_the_calls_of_each_tool() {
    let disk = FakeDisk::default();
    let call = |name: &str| json!({ "name": name, "args": {} });
    let step = |index: u32, calls| json!({ "step_index": index, "type": "PLANNER_RESPONSE", "tool_calls": calls });
    let lines = [
        step(0, json!([call("list"), call("view_file")])),
        step(1, json!([call("list")])),
    ];
    disk.put("/t.jsonl", lines.map(|line| line.to_string()).join("\n"));
    let entries = parse_transcript_file(&disk, "/t.jsonl", None, u64::MAX).entries;
    let stat = |name: &str, calls: u32| json!({ "toolName": name, "callCount": calls, "totalDurationMs": 0, "interruptedCount": 0 });
    assert_eq!(
        json!(tool_counts(&entries)),
        json!({ "toolCallCount": 3, "toolBreakdown": [stat("list", 2), stat("view_file", 1)] })
    );
    assert!(tool_counts(&[]).is_none());
}

#[test]
fn reads_what_a_cli_says_it_can_do() {
    for case in load("agy-help") {
        let help: String = case.argument(0);
        case.assert_returns(
            &json!({ "efforts": parse_effort_levels(&help), "features": parse_help_features(&help) }),
        );
    }
    for case in load("agy-models") {
        case.assert_returns(&parse_models_output(&case.argument::<String>(0)));
    }
}

#[test]
fn reads_an_answer() {
    for case in load("agy-answer-line") {
        let line: String = case.argument(0);
        case.assert_returns(&json!({
            "events": answer_events(&line),
            "conversation": stream_conversation_id(&line),
            "isResult": is_result_line(&line),
        }));
    }
    for case in load("agy-answer-stream") {
        let stdout: String = case.argument(0);
        case.assert_returns(
            &json!({ "usage": stream_usage(&stdout), "response": stream_response(&stdout) }),
        );
    }
    for case in load("agy-answer-args") {
        let [model, effort]: [Option<String>; 2] = [case.argument(0), case.argument(1)];
        case.assert_returns(&answer_args(model.as_deref(), effort.as_deref()));
    }
    for case in load("agy-user-message") {
        case.assert_returns(&user_message(&case.argument::<String>(0)));
    }
    for case in load("agy-print-result") {
        let result = extract_print_result(&case.argument::<String>(0));
        case.assert_returns(&result.map(|result| {
            json!({ "response": result.response, "conversationId": result.conversation_id, "usage": result.usage })
        }));
    }
}

#[test]
fn reads_a_terminal() {
    for case in load("agy-startup") {
        let output: String = case.argument(0);
        case.assert_returns(
            &json!({ "screen": names_startup_screen(&output), "failure": identify_user_setup_failure(&output) }),
        );
    }
    for case in load("agy-startup-waits") {
        case.assert_returns(&startup_screen_waits_on_user(case.argument(0)));
    }
    for case in load("agy-cleanup") {
        case.assert_returns(&clean_antigravity_transcript(
            &case.argument::<String>(0),
            &Cleanup,
        ));
    }
    for case in load("agy-idle") {
        case.assert_returns(&shows_idle_prompt(&case.argument::<String>(0)));
    }
}

#[test]
fn finds_the_conversation_and_the_model() {
    for case in load("agy-hook-conversation") {
        case.assert_returns(&conversation_id_from_hook(&case.argument::<String>(0)));
    }
    for case in load("agy-output-conversation") {
        case.assert_returns(&conversation_id_from_output(&case.argument::<String>(0)));
    }
    for case in load("agy-model-from-command") {
        case.assert_returns(&configured_model_from_command(&case.argument::<String>(0)));
    }
    for case in load("agy-model-name") {
        case.assert_returns(&model_display_name(&case.argument::<String>(0)));
    }
    for case in load("agy-injection") {
        case.assert_returns(&injection_sequence(&case.argument(0)));
    }
}

#[test]
fn declares_what_the_original_does() {
    type Agy = AntigravityAdapter;
    for case in load("agy-facts") {
        let files = Agy::REMOTE_FILES;
        let tools = Agy::file_change_tools().into_iter();
        let tools = tools.map(|tool| json!({ "tool": tool.tool, "pathField": tool.path_field }));
        let variables = [("name".to_owned(), "test".to_owned())];
        case.assert_returns(&json!({
            "name": Agy::NAME,
            "displayName": Agy::DISPLAY_NAME,
            "sessionType": Agy::SESSION_TYPE,
            "processNames": Agy::PROCESS_NAMES,
            "supportsCallerSessionId": Agy::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": Agy::RESUME_PROMPT_DELIVERY,
            "capturesInteractiveSessionId": Agy::CAPTURES_INTERACTIVE_SESSION_ID,
            "kangenticMcp": Agy::KANGENTIC_MCP,
            "kangenticMcpMissesFirstTurn": Agy::KANGENTIC_MCP_MISSES_FIRST_TURN,
            "supportsWslCli": Agy::SUPPORTS_WSL_CLI,
            "remoteCliName": Agy::REMOTE_CLI_NAME,
            "remoteFiles": { "home": files.home, "project": files.project, "private": files.private },
            "remoteSessionFiles": Agy::REMOTE_SESSION_FILES,
            "permissions": Agy::permissions(),
            "defaultPermission": Agy::DEFAULT_PERMISSION,
            "reportsRateLimits": Agy::REPORTS_RATE_LIMITS,
            "fileChangeTools": tools.collect::<Vec<_>>(),
            "answerCapabilities": Agy::answer_capabilities(),
            "exitSequence": Agy::EXIT_SEQUENCE,
            "telemetry": Agy::live_telemetry_unsupported(),
            "slash": [Agy::CAN_VERIFY_SLASH_SUBMISSION, Agy::CAN_ESCALATE_ON_VERIFICATION_FAILURE],
            "firstOutput": [Agy::detect_first_output(""), Agy::detect_first_output("x")],
            "template": Agy::interpolate_template("{{name}} - {{unknown}}", &variables.into()),
            "reportsTurnEnd": Agy::REPORTS_TURN_END,
            "idlePromptEndsOpenTurn": Agy::IDLE_PROMPT_ENDS_OPEN_TURN,
            "activity": Agy::ACTIVITY,
            "isFullRewrite": Agy::STATUS_FILE_IS_FULL_REWRITE,
            "conversationStartsAtFirstPrompt": Agy::CONVERSATION_STARTS_AT_FIRST_PROMPT,
        }));
    }
}

/// `antigravity-ssh-remote.test.ts`
#[test]
fn names_the_conversation_to_fetch_from_a_host() {
    use crate::bench::Bench;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::shared::child_env::Environment;

    let host = serde_json::from_value(json!({
        "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "bash", "localHome": "/mirror",
        "roots": [], "linuxCliPath": "agy",
    }))
    .unwrap();
    let distro = serde_json::from_value(json!({ "kind": "wsl", "distro": "Ubuntu" })).unwrap();
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    let id = "6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f";
    let copy = format!(
        "/mirror/.gemini/antigravity-cli/brain/{id}/.system_generated/logs/transcript.jsonl"
    );
    assert_eq!(
        adapter.remote_transcript_files(id, &host),
        std::slice::from_ref(&copy)
    );
    assert!(adapter.remote_transcript_files(id, &distro).is_empty());

    let place = place_from_stored(&host).unwrap();
    assert!(
        adapter
            .parse_transcript(id, Some(&place))
            .entries
            .is_empty()
    );
    let line = json!({ "step_index": 0, "type": "USER_INPUT", "created_at": "2026-12-24T10:00:00Z", "content": "Fix it" });
    bench.disk.put(&copy, line.to_string());
    let parsed = adapter.parse_transcript(id, Some(&place));
    assert_eq!(
        (parsed.entries.len(), parsed.source_path.as_deref()),
        (1, Some(copy.as_str()))
    );
    // The time agy writes is cut to the second, so a message sent a moment later still counts.
    let sent_at = 1_798_106_400_000.0;
    let was_submitted = |text, sent_at| adapter.was_submitted(Some(id), Some(&host), text, sent_at);
    assert!(was_submitted("Fix it", sent_at + 900.0));
    assert!(!was_submitted("Fix it", sent_at + 60_000.0));
    assert!(!was_submitted("Something else", sent_at));
    assert!(!adapter.was_submitted(None, Some(&host), "Fix it", sent_at));
}
