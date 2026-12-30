//! What each agent declares, and what the registry finds.

use std::io::ErrorKind;

use kangentic_agent_common::Platform;
use kangentic_agent_core::adapter::{
    AgentAdapter, AnswerRequest, Conversation, Feature, GoneConversation, PromptDelivery,
    RunTranscript, SettingsChangeSpec, WindowRequest,
};
use kangentic_agent_core::server_start_failure::McpServerStartFailure;
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_agent_launch::conversation::{CallWindow, TranscriptPageReadRequest};
use kangentic_mcp_server::StartError;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{SubmissionContextType, TranscriptPageDirection};
use serde_json::{Value, json};

use super::computer::Computer;

/// `[]` and "it has none" are the same here.
fn filled<T: serde::Serialize>(list: &[T]) -> Value {
    if list.is_empty() {
        Value::Null
    } else {
        json!(list)
    }
}

/// The members of the original that are no feature, as its recording shows them. One that is not there is `null`.
fn declared(adapter: &dyn AgentAdapter) -> Vec<(&'static str, Value)> {
    let facts = adapter.facts();
    let tools: Vec<Value> = facts
        .file_change_tools
        .iter()
        .map(|tool| json!({ "tool": tool.tool, "pathField": tool.path_field }))
        .collect();
    vec![
        ("name", json!(facts.name)),
        ("displayName", json!(facts.display_name)),
        ("sessionType", json!(facts.session_type)),
        ("processNames", filled(facts.process_names)),
        (
            "resumePromptDelivery",
            json!(facts.resume_prompt_delivery.as_str()),
        ),
        (
            "freshPromptDelivery",
            json!(facts.fresh_prompt_delivery.map(PromptDelivery::as_str)),
        ),
        ("permissions", json!(facts.permissions)),
        ("defaultPermission", json!(facts.default_permission)),
        ("remoteCliName", json!(facts.remote_cli_name)),
        ("launchOptions", filled(&adapter.launch_options())),
        ("kangenticMcp", json!(facts.kangentic_mcp)),
        ("designModel", json!(facts.design_model)),
        ("designEffort", json!(facts.design_effort)),
        ("promptEndKeys", json!(facts.prompt_end_keys)),
        (
            "hungTurn",
            facts.hung_turn.map_or(
                Value::Null,
                |spec| json!({ "quietLimitMs": spec.quiet_limit_ms, "interruptKeys": spec.interrupt_keys }),
            ),
        ),
        ("backgroundCommands", json!(facts.background_commands)),
        (
            "transcriptHasTimestamps",
            if facts.transcript_has_timestamps {
                Value::Null
            } else {
                json!(false)
            },
        ),
        (
            "subagentSpawnToolName",
            match facts.subagent_spawn_tools {
                [] => Value::Null,
                [one] => json!(one),
                several => json!(several),
            },
        ),
        ("fileChangeTools", filled(&tools)),
        (
            "liveTelemetryUnsupported",
            json!(adapter.live_telemetry_unsupported()),
        ),
        (
            "pastedImageNativeExtensions",
            filled(facts.pasted_image_native_extensions),
        ),
        (
            "pastedImageReferenceTemplate",
            json!(facts.pasted_image_reference_template),
        ),
        ("answerCapabilities", json!(facts.answer_capabilities)),
    ]
}

/// Where the port differs from the original on purpose: a program of its own does what the original needs Node.js
/// for, and the recording was made on a computer that had not found one.
fn differs(agent: &str, member: &str) -> bool {
    matches!(
        (agent, member),
        ("kimi", "kangenticMcp" | "backgroundCommands")
            | ("droid" | "goose", "kangenticMcpBlockedReason")
    )
}

#[test]
fn every_agent_declares_what_the_original_does() {
    let computer = Computer::new();
    let mut differences = Vec::new();
    let recording = include_str!("../../fixtures/adapter-members.json");
    let recording: Value = serde_json::from_str(recording).expect("a recording");
    let cases = load(env!("CARGO_MANIFEST_DIR"), "adapter-members");
    for (index, case) in cases.iter().enumerate() {
        let name: String = case.argument(0);
        let adapter = match computer.agents.get_or_throw(&name) {
            Ok(adapter) => adapter,
            Err(error) => {
                case.assert_result(&Err::<(), _>(error));
                continue;
            }
        };
        let facts = adapter.facts();
        let recorded = recording["cases"][index]["output"]
            .as_object()
            .expect("members");
        let mut check = |member: &str, original: Value, port: Value| {
            if original != port && !differs(&name, member) {
                differences.push(format!(
                    "{name}.{member}: {original} in the original, {port} here"
                ));
            }
        };
        for (member, port) in declared(&**adapter) {
            check(
                member,
                recorded.get(member).cloned().unwrap_or_default(),
                port,
            );
        }
        for feature in Feature::ALL {
            let member = feature.member();
            let original = recorded
                .get(member)
                .is_some_and(|value| *value != json!(false));
            check(member, original.into(), facts.has(*feature).into());
        }
        // Only an agent whose answer depends on its version has the member, and no version was seen.
        let keeps_model = recorded.get("resumeKeepsSessionModel") == Some(&json!(true));
        let port = adapter.resume_keeps_session_model();
        check("resumeKeepsSessionModel", keeps_model.into(), port.into());
        let turn_end = recorded["runtime"]["reportsTurnEnd"].clone();
        check("reportsTurnEnd", turn_end, facts.reports_turn_end.into());
        if let Some(AgentAccountSupport::KeyFile(keys)) = adapter.accounts() {
            check(
                "keyEnvVars",
                recorded["accounts"]["keyEnvVars"].clone(),
                json!(keys.key_env_vars),
            );
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

// runs-here: the work each method hands back is dropped before it begins, and the computer has no programs.
/// The two places a member's absence is told have to agree: [`AgentFacts::features`], and the method's `None`.
#[test]
fn an_agent_has_a_method_for_every_feature_it_declares() {
    let computer = Computer::new();
    let mut differences = Vec::new();
    for adapter in computer.agents.adapters() {
        for (feature, is_there) in methods(&**adapter) {
            if adapter.has(feature) != is_there {
                let (name, member) = (adapter.name(), feature.member());
                differences.push(format!("{name}.{member}: the method is there: {is_there}"));
            }
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Whether each method that may be missing is there. None of the work it hands back is begun.
pub fn methods(adapter: &dyn AgentAdapter) -> Vec<(Feature, bool)> {
    let conversation = || Conversation::new("5f0c8a52-1d8e-4f0b-9f0a-2b1c3d4e5f60", "C:/work/app");
    let gone = || GoneConversation {
        agent_session_id: conversation().agent_session_id,
        reported_paths: Vec::new(),
        cwd: conversation().cwd,
        place: None,
    };
    let run = RunTranscript::default;
    let (window, question) = (CallWindow::default, AnswerRequest::default);
    let page = || TranscriptPageReadRequest {
        direction: TranscriptPageDirection::Before,
        cursor: None,
        position: None,
        until_position: None,
        max_bytes: 1_024,
        source_token: None,
        probe: false,
    };
    let change = SettingsChangeSpec::default();
    vec![
        (Feature::Accounts, adapter.accounts().is_some()),
        (
            Feature::AnswersFromContext,
            adapter.answer_from_context(question()).is_some(),
        ),
        (
            Feature::ArtifactPublishing,
            adapter.artifact_publishing().is_some(),
        ),
        (
            Feature::DeclinesExternalImports,
            adapter
                .decline_external_instruction_imports("C:/work")
                .is_some(),
        ),
        (
            Feature::DescribesResumeTranscript,
            adapter
                .describe_resume_transcript("C:/a.jsonl", "C:/work", None)
                .is_some(),
        ),
        (
            Feature::FindsBackgroundSession,
            adapter.background_session_of(conversation()).is_some(),
        ),
        (
            Feature::InjectsSettings,
            adapter.injection_sequence(&change).is_some(),
        ),
        (
            Feature::LocatesResumeHistoryFile,
            adapter.locate_resume_history_file(conversation()).is_some(),
        ),
        (
            Feature::ParsesSubagentUsage,
            adapter.parse_subagent_usage(conversation()).is_some(),
        ),
        (
            Feature::ParsesTranscript,
            adapter.parse_transcript(conversation()).is_some(),
        ),
        (
            Feature::ParsesTranscriptWindow,
            adapter
                .parse_transcript_window(conversation(), WindowRequest::default())
                .is_some(),
        ),
        (Feature::ProbesAuth, adapter.probe_auth("C:/cli").is_some()),
        (
            Feature::ProvesConversationGone,
            adapter.prove_conversation_gone(gone()).is_some(),
        ),
        (
            Feature::ReadsQueuedUserMessages,
            adapter
                .read_queued_user_messages(conversation(), 0)
                .is_some(),
        ),
        (
            Feature::ReadsTranscriptPage,
            adapter
                .read_transcript_page(conversation(), page())
                .is_some(),
        ),
        (
            Feature::RemoteExecution,
            adapter.remote_execution().is_some(),
        ),
        (
            Feature::ResolvesResumableSessionId,
            adapter
                .resolve_resumable_session_id(conversation())
                .is_some(),
        ),
        (
            Feature::RunningHomeMayHoldConversation,
            adapter
                .running_home_may_hold_conversation("id", None)
                .is_some(),
        ),
        (Feature::Summarizes, adapter.summarize(question()).is_some()),
        (
            Feature::SweepsRemovedFolderTrust,
            adapter.sweep_removed_folder_trust().is_some(),
        ),
        (
            Feature::TakesProjectRelocation,
            adapter.on_project_relocated("C:/old", "C:/new").is_some(),
        ),
        (
            Feature::TakesWorktreeRemoval,
            adapter.on_worktree_removed("C:/work/tree", None).is_some(),
        ),
        (
            Feature::TranscriptToolCounts,
            adapter.transcript_tool_counts(run(), window()).is_some(),
        ),
        (
            Feature::TranscriptToolResultTokens,
            adapter
                .transcript_tool_result_tokens(run(), window())
                .is_some(),
        ),
        (
            Feature::TranscriptToolResultsWritten,
            adapter
                .transcript_tool_results_written(run(), "id")
                .is_some(),
        ),
        (
            Feature::TranscriptUsage,
            adapter.transcript_usage(run()).is_some(),
        ),
    ]
}

#[test]
fn every_agent_answers_as_the_original_does() {
    let computer = Computer::new();
    for case in load(env!("CARGO_MANIFEST_DIR"), "adapter-answers") {
        let name: String = case.argument(0);
        let adapter = computer.agents.get_or_throw(&name).expect("an agent");
        let facts = adapter.facts();
        let remote_files = facts.remote_files.map(|files| {
            let mut shown = json!({ "home": files.home, "project": files.project });
            if !files.private.is_empty() {
                shown["private"] = json!(files.private);
            }
            shown
        });
        let closes = [Platform::Windows, Platform::MacOs, Platform::Linux]
            .map(|platform| adapter.console_close_is_graceful(platform));
        // The original has no such method where all three are `false` here.
        let closes = closes.map(|is_graceful| closes.contains(&true).then_some(is_graceful));
        let verifiers = [
            SubmissionContextType::Paste,
            SubmissionContextType::CommandInjection,
        ]
        .map(|kind| adapter.submission_verifier(kind).is_some());
        case.assert_returns(&json!({
            "remoteFiles": remote_files,
            "exitSequence": facts.exit_sequence,
            "consoleCloseIsGraceful": closes,
            "canVerifySlashSubmission": facts.can_verify_slash_submission,
            "canEscalateOnVerificationFailure": facts.can_escalate_on_verification_failure,
            "requiresAgentSessionIdForVerification": facts.requires_agent_session_id_for_verification,
            "verifiers": verifiers,
        }));
    }
}

#[test]
fn the_registry_finds_an_agent_as_the_original_does() {
    let computer = Computer::new();
    let agents = &computer.agents;
    for case in load(env!("CARGO_MANIFEST_DIR"), "registry") {
        let question: String = case.argument(0);
        let name = || case.argument::<String>(1);
        case.assert_returns(&match question.as_str() {
            "list" => json!(agents.list()),
            "processes" => json!(agents.agent_process_names()),
            "has" => json!(agents.has(&name())),
            "session-type" => json!(
                agents
                    .get_by_session_type(&name())
                    .map(|agent| agent.name())
            ),
            other => panic!("no such question: {other}"),
        });
    }
}

#[test]
fn a_server_that_did_not_start_says_why() {
    let failure = McpServerStartFailure::default();
    assert_eq!(failure.get(), None);
    let refused = |address: &str, kind: ErrorKind| StartError::Listen {
        address: address.to_owned(),
        source: kind.into(),
    };
    failure.record(&refused("127.0.0.1", ErrorKind::PermissionDenied));
    failure.record(&refused("127.0.0.1", ErrorKind::AddrInUse));
    let in_use = "listen EADDRINUSE: address already in use 127.0.0.1";
    assert_eq!(failure.get().as_deref(), Some(in_use));
    failure.record(&refused("", ErrorKind::AddrInUse));
    let everywhere = "listen EADDRINUSE: address already in use ::";
    assert_eq!(failure.get().as_deref(), Some(everywhere));
    failure.record(&StartError::UnknownAddress("no.such.host".to_owned()));
    let unknown = "getaddrinfo ENOTFOUND no.such.host";
    assert_eq!(failure.get().as_deref(), Some(unknown));
}
