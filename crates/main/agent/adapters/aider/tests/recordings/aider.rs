use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_agent_aider::chat_history_markdown::*;
use kangentic_agent_aider::command_injection_verifier::extract_last_aider_user_prompt;
use kangentic_agent_aider::history_paths::aider_history_path;
use kangentic_agent_aider::launch::{HistoryParse, SettingsChangeSpec, SpawnCommandOptions};
use kangentic_agent_aider::transcript_parser::*;
use kangentic_agent_aider::{
    AiderAdapter, AiderServices, aider_answer_usage, capability_discovery::help_lists_model_flag,
    extract_aider_answer,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOutput};
use kangentic_agent_launch::conversation::{MAX_PARSE_SOURCE_BYTES, TranscriptTailCache};
use kangentic_shared_types::{AgentCapabilities, StoredCliTarget, SubmissionContext};
use serde_json::{Map, Value, json};

use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::outside::{
    Runs, detection_of, detection_with, failed, logged, pretend_programs, printed,
};
use crate::{Computer, each_case, target_named};

const ID: &str = "3f1c2b7e-1d2a-4c55-9a7e-0b5e1c9d8f00";
const CWD: &str = "/home/dev/project";
const HISTORY: &str =
    "/home/dev/project/.aider.chat.history.3f1c2b7e-1d2a-4c55-9a7e-0b5e1c9d8f00.md";

/// Aider on a computer whose programs `answer` answers. Its hook program is `hook`.
fn aider_with(
    computer: &Computer,
    hook: &str,
    answer: impl Fn(&str) -> Result<ExecOutput, ExecError> + Send + Sync + 'static,
) -> (AiderAdapter, Runs) {
    let platform = computer.machine.platform;
    let (off_main, runs) = pretend_programs(platform, answer);
    let detection = detection_of(computer, Arc::clone(&off_main));
    let cli_runs = CliRuns::new(
        off_main,
        Arc::clone(&detection.targets),
        Arc::clone(&computer.disk) as _,
        platform,
    );
    let services = AiderServices {
        machine: computer.machine.clone(),
        detection,
        runs: Arc::new(cli_runs),
        hook: AgentHook::new(hook, platform),
        tails: Arc::new(TranscriptTailCache::default()),
    };
    (AiderAdapter::new(services), runs)
}

fn aider_on(computer: &Computer) -> AiderAdapter {
    aider_with(computer, "HOOK", |_| failed("not-started")).0
}

#[test]
fn reads_the_lines_aider_writes_about_itself() {
    each_case("aider-lines", |case| {
        let line: String = case.argument(0);
        case.assert_returns(&json!({
            "header": aider_session_start(&line),
            "quoted": strip_blockquote(&line),
            "model": parse_model_announcement(&line),
            "tokens": parse_tokens_report(&line),
            "cost": parse_cost_report(&line),
            "bareCost": is_bare_cost_line(&line),
            "split": is_split_tokens_report(&line),
        }));
    });
    each_case("aider-history-summary", |case| {
        case.assert_returns(&summarize_aider_history(&case.argument::<String>(0)));
    });
    each_case("aider-model-display-name", |case| {
        case.assert_returns(&aider_model_display_name(&case.argument::<String>(0)));
    });
}

/// The recording holds what was found with the parts of `usage` in one order.
fn recorded_history(parse: &HistoryParse) -> Value {
    let usage = parse.usage.as_ref().map(|usage| {
        let mut parts = serde_json::to_value(usage).unwrap();
        let parts = parts.as_object_mut().unwrap();
        let ordered = ["cost", "model", "contextWindow"]
            .into_iter()
            .filter_map(|name| Some((name.to_owned(), parts.shift_remove(name)?)));
        let ordered: Map<String, Value> = ordered.collect();
        assert!(parts.is_empty(), "{parts:?}");
        ordered
    });
    json!({ "usage": usage, "events": parse.events, "activity": parse.activity })
}

#[test]
fn reads_tokens_and_cost_of_a_running_session() {
    each_case("aider-history-parse", |case| {
        let parse = AiderAdapter::parse_session_history(&case.argument::<String>(0));
        case.assert_returns(&recorded_history(&parse));
    });
}

#[test]
fn names_the_history_file() {
    let recordings = [
        ("aider-history-path-win32", Platform::Windows),
        ("aider-history-path-linux", Platform::Linux),
    ];
    for (fixture, platform) in recordings {
        each_case(fixture, |case| {
            let (cwd, id): (String, Option<String>) = (case.argument(0), case.argument(1));
            case.assert_returns(&aider_history_path(&cwd, id.as_deref(), platform));
        });
    }
    each_case("aider-locate-history", |case| {
        let (id, cwd): (String, String) = (case.argument(0), case.argument(1));
        let adapter = aider_on(&Computer::of(case));
        case.assert_returns(&adapter.locate_session_history_file(&id, &cwd));
    });
    each_case("aider-remote-files", |case| {
        let target = if case.argument::<String>(0) == "ssh" {
            json!({ "kind": "ssh", "hostId": "host-1", "home": "/home/dev", "shellName": "bash", "localHome": "", "roots": [], "linuxCliPath": "aider" })
        } else {
            json!({ "kind": "wsl", "distro": "Ubuntu", "linuxCliPath": "aider" })
        };
        let target: StoredCliTarget = serde_json::from_value(target).unwrap();
        let adapter = aider_on(&Computer::with(FakeDisk::default(), Platform::Windows));
        case.assert_returns(&adapter.remote_transcript_files(ID, r"C:\p", &target));
    });
}

#[test]
fn reads_a_conversation() {
    each_case("aider-history-markdown", |case| {
        let (text, id, first): (String, String, u64) =
            (case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&parse_aider_history_markdown(&text, &id, first));
    });
    each_case("aider-transcript", |case| {
        let machine = Computer::of(case).machine;
        let window_bytes = case
            .argument::<Option<u64>>(1)
            .unwrap_or(MAX_PARSE_SOURCE_BYTES);
        case.assert_returns(&json!({
            "transcript": parse_aider_transcript(&machine, ID, CWD, window_bytes),
            "usage": aider_transcript_usage(&machine, ID, CWD, window_bytes),
        }));
    });
}

#[test]
fn a_session_with_no_id_or_folder_has_no_usage() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    computer
        .disk
        .put(HISTORY, "> Tokens: 5 sent, 6 received.\n");
    let adapter = aider_on(&computer);
    assert!(adapter.transcript_usage(Some(ID), Some(CWD)).is_some());
    assert_eq!(adapter.transcript_usage(None, Some(CWD)), None);
    assert_eq!(adapter.transcript_usage(Some(ID), Some("")), None);
    assert_eq!(
        adapter.parse_transcript(ID, CWD).source_path.as_deref(),
        Some(HISTORY)
    );
}

#[test]
fn sees_that_a_command_was_taken() {
    each_case("aider-last-user-prompt", |case| {
        case.assert_returns(&extract_last_aider_user_prompt(
            &case.argument::<Vec<String>>(0),
        ));
    });
    each_case("aider-command-submitted", |case| {
        let computer = Computer::of(case);
        if let Some(text) = case.argument::<Option<String>>(0) {
            let written_at = RECORDED_AT_MS + case.argument::<i64>(1) * 1000;
            computer.disk.put_at(HISTORY, text, written_at, 1);
        }
        let context: SubmissionContext = case.argument(2);
        case.assert_returns(&aider_on(&computer).is_command_submitted(&context));
    });
}

/// Aider writes its history a moment after it took the command, and the check asks more than once.
#[test]
fn sees_a_command_that_reached_the_history_late() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let aider = aider_on(&computer);
    let sent: SubmissionContext = serde_json::from_value(json!({
        "type": "command-injection",
        "text": "/model openrouter/x",
        "cwd": CWD,
        "agentSessionId": ID,
        "sentAt": RECORDED_AT_MS,
        "mode": "submitted",
    }))
    .unwrap();
    assert!(!aider.is_command_submitted(&sent));
    let mut history = "#### an older prompt  \n".to_owned();
    computer.disk.put_at(HISTORY, &history, RECORDED_AT_MS, 1);
    assert!(!aider.is_command_submitted(&sent));
    history += "\n#### /model openrouter/x  \n";
    let later = RECORDED_AT_MS + 400;
    computer.disk.put_at(HISTORY, &history, later, 1);
    assert!(aider.is_command_submitted(&sent));
}

#[test]
fn says_what_aider_can_do() {
    each_case("aider-facts", |case| {
        let accounts = AiderAdapter::accounts();
        case.assert_returns(&json!({
            "name": AiderAdapter::NAME,
            "displayName": AiderAdapter::DISPLAY_NAME,
            "sessionType": AiderAdapter::SESSION_TYPE,
            "processNames": AiderAdapter::PROCESS_NAMES,
            "hooksRunNode": AiderAdapter::HOOKS_RUN_NODE,
            "supportsCallerSessionId": AiderAdapter::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": AiderAdapter::RESUME_PROMPT_DELIVERY,
            "permissions": AiderAdapter::permissions(),
            "defaultPermission": AiderAdapter::DEFAULT_PERMISSION,
            "supportsWslCli": AiderAdapter::SUPPORTS_WSL_CLI,
            "remoteCliName": AiderAdapter::REMOTE_CLI_NAME,
            "reportsTurnEnd": AiderAdapter::REPORTS_TURN_END,
            "historyIsFullRewrite": AiderAdapter::HISTORY_IS_FULL_REWRITE,
            "transcriptHasTimestamps": AiderAdapter::TRANSCRIPT_HAS_TIMESTAMPS,
            "canEscalate": AiderAdapter::CAN_ESCALATE_ON_VERIFICATION_FAILURE,
            "requiresId": AiderAdapter::REQUIRES_AGENT_SESSION_ID_FOR_VERIFICATION,
            "answerCapabilities": AiderAdapter::answer_capabilities(),
            "exitSequence": AiderAdapter::exit_sequence(),
            "firstOutput": [AiderAdapter::detects_first_output(""), AiderAdapter::detects_first_output(" ")],
            "keyEnvVars": accounts.key_env_vars,
            "envFileVar": accounts.env_file_var,
            "overriding": accounts.base.overriding_credential_env_vars,
        }));
        assert!(
            accounts.base.is_usage_limit_failure.is_none()
                && accounts.base.is_plan_refusal.is_none()
        );
    });
    each_case("aider-idle", |case| {
        case.assert_returns(&AiderAdapter::detects_idle(&case.argument::<String>(0)));
    });
    each_case("aider-configured-model", |case| {
        let model = AiderAdapter::configured_model_from_command(&case.argument::<String>(0));
        case.assert_returns(&model);
    });
    each_case("aider-injection", |case| {
        let change: SettingsChangeSpec = case.argument(0);
        case.assert_returns(&AiderAdapter::injection_sequence(&change));
    });
    each_case("aider-answer", |case| {
        let stdout: String = case.argument(0);
        case.assert_returns(
            &json!({ "answer": extract_aider_answer(&stdout), "usage": aider_answer_usage(&stdout) }),
        );
    });
}

fn launch_of(case: &kangentic_port_fixtures::Case) -> SpawnCommandOptions {
    SpawnCommandOptions {
        cli_target: target_named(&case.argument::<String>(1), "aider"),
        ..case.argument(0)
    }
}

#[test]
fn builds_the_command_of_a_session() {
    let recordings = [
        ("aider-command-win32", Platform::Windows),
        ("aider-command-linux", Platform::Linux),
    ];
    for (fixture, platform) in recordings {
        each_case(fixture, |case| {
            let computer = Computer::with(FakeDisk::of(case), platform);
            case.assert_returns(&aider_on(&computer).build_command(&launch_of(case)));
            case.assert_files(&computer.disk.files());
        });
    }
}

fn session_at(events: &str) -> SpawnCommandOptions {
    let options = json!({
        "agentPath": "aider",
        "taskId": "task-1",
        "cwd": r"C:\p",
        "permissionMode": "default",
        "shell": "pwsh",
        "eventsOutputPath": events,
    });
    serde_json::from_value(options).unwrap()
}

/// The hook program follows the rule of the path beside it.
#[test]
fn a_hook_program_no_quoting_carries_leaves_the_flags_out() {
    let command_with = |hook: &str, platform| {
        let computer = Computer::with(FakeDisk::default(), platform);
        let (adapter, _) = aider_with(&computer, hook, |_| failed("not-started"));
        let command = adapter.build_command(&session_at("/p/events.jsonl"));
        let flags = " --notifications --notifications-command ";
        command
            .split_once(flags)
            .map(|(_, command)| command.to_owned())
    };
    let bare = command_with(r"C:\app\hook.exe", Platform::Windows);
    assert_eq!(
        bare.as_deref(),
        Some("\"C:/app/hook.exe event-bridge /p/events.jsonl idle\"")
    );
    assert_eq!(command_with(r"C:\My App\hook.exe", Platform::Windows), None);
    let spaced = command_with("/opt/My App/hook", Platform::Linux);
    assert_eq!(
        spaced.as_deref(),
        Some("\"'/opt/My App/hook' event-bridge /p/events.jsonl idle\"")
    );
}

#[test]
fn a_session_starts_without_its_hook_when_the_disk_fails() {
    let computer = Computer::with(FakeDisk::default(), Platform::Windows);
    let events = r"C:\Users\dev\project\s\events.jsonl";
    let signal = r"C:\Users\dev\project\s\wsl-hooks\signal";
    computer
        .disk
        .fail("write", signal, ErrorKind::PermissionDenied);
    let options = SpawnCommandOptions {
        cli_target: target_named("wsl", "aider"),
        ..session_at(events)
    };
    let adapter = aider_on(&computer);
    let (command, log) = logged(|| adapter.build_command(&options));
    assert!(!command.contains("--notifications"), "{command}");
    assert_eq!(log.len(), 1);
    assert!(
        log[0].starts_with("[aider] Could not prepare the WSL hook transport"),
        "{log:?}"
    );
}

const HELP: &str = include_str!("../../../../../../../tests/fixtures/aider-help-0.86.2.txt");

fn capabilities(takes_a_model: bool) -> AgentCapabilities {
    AgentCapabilities {
        supports_model_override: Some(takes_a_model),
        effort_levels: Some(Vec::new()),
        ..AgentCapabilities::default()
    }
}

#[test]
fn finds_the_model_flag_in_the_help() {
    each_case("aider-help-lists-model", |case| {
        case.assert_returns(&help_lists_model_flag(&case.argument::<String>(0)));
    });
}

/// `aider-capability-discovery.test.ts`
#[tokio::test]
async fn reads_the_help_of_an_aider_once() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let (adapter, runs) = aider_with(&computer, "HOOK", |_| printed(HELP));
    let (first, second) = tokio::join!(
        adapter.discover_capabilities("/usr/bin/aider", false),
        adapter.discover_capabilities("/usr/bin/aider", true),
    );
    assert_eq!((first, second), (capabilities(true), capabilities(true)));
    assert_eq!(
        adapter.discover_capabilities("/usr/bin/aider", false).await,
        capabilities(true)
    );
    assert_eq!(runs.count(), 1);
    adapter.discover_capabilities("/usr/bin/aider", true).await;
    adapter.discover_capabilities("/opt/aider", false).await;
    let asked = runs.asked(|file, args, request| {
        let options = &request.options;
        json!([
            file,
            args,
            options.timeout.unwrap().as_millis() as u64,
            options.max_buffer,
            options.windows_hide
        ])
    });
    let run = |path: &str| json!([path, ["--help"], 15_000, 1_048_576, false]);
    assert_eq!(
        asked,
        [
            run("/usr/bin/aider"),
            run("/usr/bin/aider"),
            run("/opt/aider")
        ]
    );
}

#[tokio::test]
async fn a_help_that_failed_is_read_again() {
    let computer = Computer::with(FakeDisk::default(), Platform::Windows);
    let works = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&works);
    let (adapter, runs) = aider_with(&computer, "HOOK", move |_| {
        if seen.load(Ordering::SeqCst) {
            printed(HELP)
        } else {
            failed("timeout")
        }
    });
    let path = r"C:\My Tools\aider.exe";
    assert_eq!(
        adapter.discover_capabilities(path, false).await,
        capabilities(false)
    );
    works.store(true, Ordering::SeqCst);
    assert_eq!(
        adapter.discover_capabilities(path, false).await,
        capabilities(true)
    );
    let line = json!("\"C:\\My Tools\\aider.exe\" --help");
    assert_eq!(runs.asked(|file, _, _| json!(file)), [line.clone(), line]);
}

/// `aider-wsl.test.ts`: an Aider in a distro is asked there.
#[tokio::test]
async fn asks_an_aider_in_a_distro_there() {
    let computer = Computer::with(FakeDisk::default(), Platform::Windows);
    let (adapter, runs) = aider_with(&computer, "HOOK", |_| printed(HELP));
    let path = r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\aider";
    assert_eq!(
        adapter.discover_capabilities(path, false).await,
        capabilities(true)
    );
    let asked = runs.asked(|file, args, _| json!([file, args]));
    assert_eq!(asked.len(), 1);
    let asked = asked[0].to_string();
    assert!(
        asked.contains("wsl")
            && asked.contains("/home/dev/.local/bin/aider")
            && asked.contains("--help"),
        "{asked}"
    );
}

/// `aider-adapter.test.ts`: the version has no `aider` before it.
#[tokio::test]
async fn finds_aider_and_its_version() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    computer.disk.put("/usr/local/bin/aider", "");
    let (adapter, _) = aider_with(&computer, "HOOK", |_| printed("Aider 0.86.2\n"));
    let found = adapter.detect(None, DetectOptions::default()).await;
    assert!(found.found);
    assert_eq!(found.version.as_deref(), Some("0.86.2"));
    adapter.invalidate_detection_cache();
}

/// A CLI in a distro that cannot be read is not asked what it can do.
#[tokio::test]
async fn says_that_an_aider_of_an_unreadable_distro_takes_no_model() {
    let computer = Computer::with(FakeDisk::default(), Platform::Windows);
    let (off_main, runs) = pretend_programs(Platform::Windows, |_| printed(HELP));
    let detection = detection_with(&computer, Arc::clone(&off_main), false);
    let cli_runs = CliRuns::new(
        off_main,
        Arc::clone(&detection.targets),
        Arc::clone(&computer.disk) as _,
        Platform::Windows,
    );
    let adapter = AiderAdapter::new(AiderServices {
        machine: computer.machine.clone(),
        detection,
        runs: Arc::new(cli_runs),
        hook: AgentHook::new("HOOK", Platform::Windows),
        tails: Arc::new(TranscriptTailCache::default()),
    });
    let path = r"\\wsl.localhost\Ubuntu\usr\bin\aider";
    let read = adapter.discover_capabilities(path, false).await;
    assert_eq!(read, capabilities(false));
    assert_eq!(runs.count(), 0);
}

#[test]
fn fills_a_template_of_aider_with_what_it_names() {
    let variables = [("title".to_owned(), "Login".to_owned())]
        .into_iter()
        .collect();
    assert_eq!(
        AiderAdapter::interpolate_template("Fix {{title}}", &variables),
        "Fix Login"
    );
}
