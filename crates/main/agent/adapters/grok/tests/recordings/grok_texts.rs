//! What Grok prints and what its files say, from their text alone: `record/grok-texts.ts`.

use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_grok::*;
use kangentic_agent_grok::{ActivityDetection, Machine, SettingsChangeSpec};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::Number;
use serde_json::{Value, json};

use crate::computer::{Computer, HOOK_PROGRAM, LINUX, WINDOWS, place_of, stored_place_of};
use crate::fake_disk::FakeDisk;
use crate::inputs::{identity_json, machine_with, without_programs};
use crate::{assert_constant, each_case, value_argument};

const ID: &str = "01a00b63-e666-71b3-8a30-a1829680cfdc";

fn machine() -> Machine {
    Computer::new(LINUX, FakeDisk::default()).machine
}

#[test]
fn reads_what_the_cli_prints() {
    each_case("grok-version", |case| {
        case.assert_returns(&parse_grok_version(&case.argument::<String>(0)));
    });
    each_case("grok-init", |case| {
        case.assert_returns(&grok_init_session_id(&case.argument::<String>(0)));
    });
    each_case("grok-setup-failure", |case| {
        case.assert_returns(&GrokAdapter::identify_user_setup_failure(
            &case.argument::<String>(0),
        ));
    });
    each_case("grok-first-output", |case| {
        case.assert_returns(&GrokAdapter::detect_first_output(
            &case.argument::<String>(0),
        ));
    });
    each_case("grok-event-line", |case| {
        case.assert_returns(&GrokAdapter::parse_event(&case.argument::<String>(0)));
    });
    each_case("grok-cleanup", |case| {
        case.assert_returns(&clean_grok_transcript(&case.argument::<String>(0)));
    });
}

/// `accounts` as the app would make them.
pub fn accounts_on(computer: &Computer, temporary_directory: &str) -> GrokAccounts {
    GrokAccounts {
        machine: computer.machine.clone(),
        runs: computer.services().runs,
        temporary_directory: temporary_directory.to_owned(),
    }
}

#[test]
fn reads_an_account() {
    each_case("grok-auth-file", |case| {
        let text: Option<String> = case.argument(0);
        case.assert_returns(&identity_json(&identify_grok_auth_file(text.as_deref())));
    });
    each_case("grok-billing", |case| {
        let result = value_argument(case, 0).unwrap_or_default();
        case.assert_returns(&parse_grok_billing(&machine(), &result));
    });
    each_case("grok-billing-new-york", |case| {
        let mut machine = machine();
        machine.time_zone = TimeZone::get("America/New_York").unwrap();
        case.assert_returns(&parse_grok_billing(&machine, &case.argument(0)));
    });
    for (fixture, platform) in [
        ("grok-account-facts-linux", LINUX),
        ("grok-account-facts-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let mut computer = Computer::new(platform, FakeDisk::default());
            computer.machine = machine_with(platform, "GROK_HOME", case);
            let support = accounts_on(&computer, "/tmp").support();
            assert!(support.shared_entries.is_empty() && !support.login_is_interactive);
            let is_limit = support.base.is_usage_limit_failure.unwrap();
            let failures = [
                "",
                "rate_limit",
                "Error: INVALID_REQUEST",
                "You are out of credits.",
                "usage limit reached",
                "credit limit",
                "spending cap",
                "spending-limit",
                "usage-exhausted",
                "spending limit",
                "network error",
            ];
            case.assert_returns(&json!({
                "kind": "folder",
                "defaultHome": (support.default_home)(),
                "accountEnv": (support.account_env)("/accounts/2", "/home/dev/.grok"),
                "homeEnvVars": support.home_env_vars,
                "loginArgs": support.login_args,
                "sharedEntries": [],
                "unproven": support.unproven,
                "overridingCredentialEnvVars": support.base.overriding_credential_env_vars,
                "limits": failures.map(|detail| (detail, is_limit(detail))),
            }));
        });
    }
}

fn models_of(case: &Case) -> Arc<GrokModels> {
    Arc::new(GrokModels::new(Computer::of(LINUX, case).machine))
}

#[test]
fn reads_the_status_line_of_the_screen() {
    each_case("grok-tui", |case| {
        let adapter = GrokAdapter::new(Computer::of(LINUX, case).services());
        let chunks: Vec<String> = case.argument(1);
        let [mut first, mut second] = [(); 2].map(|()| adapter.create_stream_parser());
        let read = |parser: &mut GrokTuiParser, chunk: &str| {
            parser
                .parse_telemetry(chunk)
                .map(|usage| json!({ "usage": usage }))
        };
        let apart: Vec<_> = chunks.iter().map(|chunk| read(&mut first, chunk)).collect();
        let last = read(&mut second, chunks.last().map_or("", String::as_str));
        case.assert_returns(&json!({
            "apart": apart,
            "last": last,
            "whole": adapter.usage_from_output(&chunks.concat()),
        }));
    });
}

/// The original's cost may hold one value of two. Here that half is beside the reading, for the app to lay over the
/// cost it has.
#[test]
fn reads_what_a_session_used() {
    each_case("grok-history", |case| {
        let read = models_of(case).parse_session_history(&case.argument::<String>(1));
        let mut shown = json!(read.reading);
        if let Some(cost) = read.partial_cost {
            assert!(cost.total_cost_usd.is_some() != cost.total_duration_ms.is_some());
            let usage = shown["usage"].as_object_mut().unwrap();
            assert!(!usage.contains_key("cost"));
            usage.shift_insert(0, "cost".to_owned(), json!(cost));
        }
        case.assert_returns(&shown);
    });
}

#[test]
fn names_a_model() {
    each_case("grok-model-names", |case| {
        let (models, name) = (models_of(case), case.argument::<String>(1));
        let adapter = GrokAdapter::new(Computer::of(LINUX, case).services());
        case.assert_returns(&(
            models.context_window(&name).map(Number::new),
            models.display_name(&name),
            models.cached_display_name(&name),
            adapter.model_display_name(&name),
            models.id_from_display_name(&name),
        ));
    });
    each_case("grok-command-model", |case| {
        let adapter = GrokAdapter::new(Computer::of(LINUX, case).services());
        case.assert_returns(&adapter.configured_model_from_command(&case.argument::<String>(1)));
    });
    each_case("grok-injection", |case| {
        let [model, effort]: [Option<String>; 2] = [1, 3].map(|index| case.argument(index));
        let change = SettingsChangeSpec {
            model_changed: case.argument(0),
            model: model.as_deref(),
            effort_changed: case.argument::<Option<bool>>(2).unwrap_or(false),
            effort: effort.as_deref(),
        };
        case.assert_returns(&GrokAdapter::injection_sequence(change));
    });
}

#[test]
fn reads_a_message_of_the_user() {
    each_case("grok-user-turn", |case| {
        let turn = extract_grok_user_turn(&case.argument::<String>(0));
        let shown = turn.map(|turn| json!({ "timestampMs": turn.timestamp_ms, "text": turn.text }));
        case.assert_returns(&shown);
    });
    each_case("grok-text-content", |case| {
        let text = extract_text_content(value_argument(case, 0).as_ref());
        let unwrapped = text.as_deref().map(unwrap_user_query);
        case.assert_returns(&(&text, unwrapped));
    });
}

/// Whether the recording asked for the folder in the form that is compared. Another one depends on where it ran.
fn is_whole(cwd: &str, platform: Platform) -> bool {
    let after_drive = cwd.get(1..).and_then(|rest| rest.strip_prefix(':'));
    match after_drive.filter(|_| platform.is_windows()) {
        Some(rest) => rest.starts_with(['/', '\\']),
        None => !platform.is_windows() && cwd.starts_with('/'),
    }
}

#[test]
fn finds_the_files_of_a_session() {
    for (fixture, platform) in [("grok-paths-linux", LINUX), ("grok-paths-win32", WINDOWS)] {
        each_case(fixture, |case| {
            let machine = &machine_with(platform, "GROK_HOME", case);
            let (place, cwd) = (place_of(case, 1), &case.argument::<String>(2));
            let place = place.as_ref();
            let is_compared = place.is_some() || is_whole(cwd, platform);
            case.assert_returns(&[
                Some(grok_home_directory(machine, place)),
                Some(grok_sessions_directory_name(machine, cwd, place)),
                Some(grok_session_directory(machine, cwd, ID, place)),
                Some(grok_updates_path(machine, cwd, ID, place)),
                Some(grok_chat_history_path(machine, cwd, ID, place)),
                Some(grok_agent_host_transcript_path(machine, cwd, ID, place)),
                Some(grok_agent_host_usage_path(machine, ID, place)),
                is_compared.then(|| normalize_for_compare(cwd, place, platform)),
            ]);
        });
    }
    each_case("grok-remote-files", |case| {
        let adapter = GrokAdapter::new(Computer::new(WINDOWS, FakeDisk::default()).services());
        let (cwd, place) = (
            case.argument::<String>(0),
            stored_place_of(case, 1).unwrap(),
        );
        case.assert_returns(&adapter.remote_transcript_files(ID, &cwd, &place));
    });
}

#[test]
fn calls_the_app_from_its_hooks() {
    let hook = AgentHook::new(HOOK_PROGRAM, LINUX);
    let hooks = build_grok_hooks(&GrokHookCall::Program(&hook)).unwrap();
    let text = without_programs(&json!(hooks).to_string(), LINUX);
    let hooks: Value = serde_json::from_str(&text).unwrap();
    assert_constant("grok-hooks-build", &hooks);
}

/// PowerShell may run them on Windows, and it would put the value of a variable in the place of `$x`.
#[test]
fn keeps_a_dollar_sign_in_the_path_of_the_app_on_windows() {
    let hook = AgentHook::new("C:/$x/agent-hook.exe", WINDOWS);
    let hooks = json!(build_grok_hooks(&GrokHookCall::Program(&hook)).unwrap());
    let stop = hooks["Stop"][0]["hooks"][0]["command"].as_str().unwrap();
    let program = r#"C:"/"'$'"x/agent-hook.exe" event-bridge "#;
    assert!(stop.starts_with(program), "{stop}");
}

#[test]
fn says_what_grok_can_do() {
    let remote_files = GrokAdapter::REMOTE_FILES;
    assert!(remote_files.private.is_empty());
    assert_eq!(GrokAdapter::ACTIVITY, ActivityDetection::HooksAndPty);
    assert_constant(
        "grok-facts",
        &json!({
            "name": GrokAdapter::NAME,
            "displayName": GrokAdapter::DISPLAY_NAME,
            "reportsCompaction": GrokAdapter::REPORTS_COMPACTION,
            "sessionType": GrokAdapter::SESSION_TYPE,
            "processNames": GrokAdapter::PROCESS_NAMES,
            "supportsCallerSessionId": GrokAdapter::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": if GrokAdapter::TYPES_RESUME_PROMPT { "typed" } else { "command-line" },
            "kangenticMcp": if GrokAdapter::HAS_MCP_PER_SESSION { "per-session" } else { "none" },
            "backgroundCommands": GrokAdapter::BACKGROUND_COMMANDS,
            "supportsWslCli": GrokAdapter::SUPPORTS_WSL_CLI,
            "remoteCliName": GrokAdapter::REMOTE_CLI_NAME,
            "transcriptHasTimestamps": GrokAdapter::TRANSCRIPT_HAS_TIMESTAMPS,
            "subagentSpawnToolName": GrokAdapter::SUBAGENT_SPAWN_TOOL_NAME,
            "permissions": GrokAdapter::permissions(),
            "defaultPermission": GrokAdapter::DEFAULT_PERMISSION,
            "answerCapabilities": GrokAdapter::answer_capabilities(),
            "remoteFiles": { "home": remote_files.home, "project": remote_files.project },
            "statusIsFullRewrite": GrokAdapter::STATUS_FILE_IS_FULL_REWRITE,
            "historyIsFullRewrite": GrokAdapter::SESSION_HISTORY_IS_FULL_REWRITE,
            "suppressesPtyFallback": GrokAdapter::SUPPRESSES_PTY_FALLBACK,
            "reportsTurnEnd": GrokAdapter::REPORTS_TURN_END,
            "activity": "hooks_and_pty",
            "status": null,
            "pasteVerifier": null,
            "canVerifySlash": GrokAdapter::CAN_VERIFY_SLASH_SUBMISSION,
            "canEscalate": GrokAdapter::CAN_ESCALATE_ON_VERIFICATION_FAILURE,
            "exitSequence": GrokAdapter::EXIT_SEQUENCE,
            "backgroundCommandSpec": grok_background_command_spec(),
        }),
    );
}

#[test]
fn fills_a_template_of_grok_with_what_it_names() {
    let variables = [("title".to_owned(), "Login".to_owned())]
        .into_iter()
        .collect();
    assert_eq!(
        GrokAdapter::interpolate_template("Fix {{title}}", &variables),
        "Fix Login"
    );
}
