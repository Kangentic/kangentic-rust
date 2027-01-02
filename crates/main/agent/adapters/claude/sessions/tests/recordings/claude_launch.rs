//! What Claude is started with, and whether it took a command.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_claude_sessions::adapter::{ExitStep, SettingsChangeSpec, SpawnCommandOptions};
use kangentic_agent_claude_sessions::claude::adapter::{ClaudeAdapter, CommandInjection};
use kangentic_agent_claude_sessions::claude::detector::parse_claude_version;
use kangentic_agent_claude_sessions::claude::slash_command_verifier::{
    SlashCommandVerifier, VerifyWait,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, WslCliPlace, place_from_stored,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::conversation::TranscriptTailCache;
use kangentic_port_fixtures::Case;
use kangentic_pty_lifecycle::terminal_submit::InjectionVerifyMode;
use kangentic_shared_types::PermissionMode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::claude_bench::{ClaudeBench, HOOK, SCAN_FILE, logged};
use crate::computer::Computer;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::load;

/// The CLI of a recording that is not on this computer.
pub fn target_of(target: &Value) -> Option<CliTarget> {
    let linux_cli_path = target.get("linuxCliPath")?.as_str()?.to_owned();
    let place = if target["kind"] == "ssh" {
        place_from_stored(&serde_json::from_value(target.clone()).unwrap())?
    } else {
        CliPlace::Wsl(WslCliPlace {
            distro: target["distro"].as_str()?.to_owned(),
            facts: serde_json::from_value(target["facts"].clone()).unwrap(),
            linux_cli_path: None,
        })
    };
    Some(CliTarget::new(place, linux_cli_path))
}

/// `Launch` of `fixtures/record/claude-launch.ts`.
#[derive(Deserialize)]
struct Launch {
    options: SpawnCommandOptions,
    #[serde(default)]
    target: Value,
    #[serde(default)]
    env: Environment,
}

fn launch_of(case: &Case, platform: Platform) -> (ClaudeBench, SpawnCommandOptions) {
    let launch: Launch = case.argument(0);
    let options = SpawnCommandOptions {
        cli_target: target_of(&launch.target),
        ..launch.options
    };
    (ClaudeBench::of(case, platform, launch.env), options)
}

/// The files, as the recording has them.
fn files_of(bench: &ClaudeBench) -> BTreeMap<String, String> {
    let mut files = bench.bench.disk.files();
    for text in files.values_mut() {
        // In quotes where a POSIX shell runs it.
        *text = text
            .replace(&format!("\\\"{HOOK}\\\" "), "")
            .replace(&format!("{HOOK} "), "");
    }
    files
}

/// The recording names the script of a hook, without the program that runs it.
fn assert_starts(fixture: &str, platform: Platform) {
    for case in load(fixture) {
        let (bench, options) = launch_of(&case, platform);
        match bench.adapter().build_command(&options) {
            Ok(command) => case.assert_returns(&command),
            // The original stumbles over a settings file, and says so in the words of JavaScript.
            Err(error) => {
                case.assert_returns(&json!({ "failed": "TypeError" }));
                assert!(error.to_string().ends_with("is not a list"), "{error}");
            }
        }
        case.assert_files(&files_of(&bench));
    }
}

/// A start that failed leaves its `mcp.json` to the next one, as in the original.
#[test]
fn starts_after_a_start_that_failed() {
    for case in load("claude-launch-after-failure") {
        let (bench, first) = launch_of(&case, Platform::Linux);
        let adapter = bench.adapter();
        assert!(adapter.build_command(&first).is_err());
        let mut answers = vec![json!({ "failed": "TypeError" })];
        for index in 1.. {
            if case.raw_argument(index).is_none() {
                break;
            }
            let launch: Launch = case.argument(index);
            answers.push(json!(adapter.build_command(&launch.options).unwrap()));
        }
        case.assert_returns(&answers);
        case.assert_files(&files_of(&bench));
    }
}

/// The aliases a search found reach the command and what is typed, where another writing of one becomes the alias.
#[tokio::test(start_paused = true)]
async fn names_a_model_as_the_search_found_it() {
    let bench = ClaudeBench::linux();
    let list = json!({ "cliPath": "claude", "fetchedAtMs": RECORDED_AT_MS, "scan": {
        "models": ["claude-opus-5-5"],
        "aliases": [{ "id": "opus", "resolvesTo": "claude-opus-5-5" }],
    } });
    let adapter = bench.adapter();
    let options = SpawnCommandOptions {
        model: Some("Opus".to_owned()),
        ..SpawnCommandOptions::new("claude", "/p", PermissionMode::Default)
    };
    let change = SettingsChangeSpec {
        model: Some("Opus".to_owned()),
        model_changed: true,
        ..SettingsChangeSpec::default()
    };
    let named = |adapter: &ClaudeAdapter| {
        let command = adapter.build_command(&options).unwrap();
        (
            command.contains("--model opus"),
            adapter.injection_sequence(&change).concat(),
        )
    };
    assert_eq!(named(&adapter), (false, "/model Opus".to_owned()));
    bench.bench.disk.put(SCAN_FILE, list.to_string());
    assert_eq!(named(&bench.adapter()), (true, "/model opus".to_owned()));
}

#[test]
fn starts_on_linux() {
    assert_starts("claude-launch-linux", Platform::Linux);
}

#[test]
fn starts_on_windows() {
    assert_starts("claude-launch-windows", Platform::Windows);
}

#[test]
fn writes_the_files_of_a_session() {
    assert_starts("claude-settings-linux", Platform::Linux);
    assert_starts("claude-settings-windows", Platform::Windows);
    assert_starts("newer/claude-settings-linux", Platform::Linux);
    assert_starts("newer/claude-settings-windows", Platform::Windows);
}

#[test]
fn starts_in_a_distro_and_on_a_host() {
    assert_starts("claude-launch-elsewhere", Platform::Windows);
    assert_starts("newer/claude-launch-elsewhere", Platform::Windows);
}

#[test]
fn chooses_the_variables_of_a_start() {
    for (fixture, platform) in [
        ("claude-variables-linux", Platform::Linux),
        ("claude-variables-windows", Platform::Windows),
    ] {
        for case in load(fixture) {
            let (bench, options) = launch_of(&case, platform);
            let adapter = bench.adapter();
            case.assert_returns(&json!([
                adapter.build_env(&options),
                adapter.first_prompt_may_be_typed(&options),
            ]));
        }
    }
}

/// What Claude reads of its settings files and its variables decides the screen it draws, and so whether the app may
/// type before the whole screen is there.
#[test]
fn reads_the_screen_mode_where_claude_reads_it() {
    for (fixture, platform) in [
        ("newer/claude-renderer-linux", Platform::Linux),
        ("newer/claude-renderer-windows", Platform::Windows),
    ] {
        for case in load(fixture) {
            let (bench, options) = launch_of(&case, platform);
            let adapter = bench.adapter();
            case.assert_returns(&json!([
                adapter.build_env(&options),
                adapter.first_prompt_may_be_typed(&options),
                adapter.renderer_choice_source(&options),
            ]));
        }
    }
}

#[test]
fn reads_settings_saved_with_a_byte_order_mark() {
    assert_starts("newer/claude-marked-settings", Platform::Linux);
}

/// The cases of `command-builder.test.ts` that need a disk with faults.
#[test]
fn a_folder_that_cannot_be_made_stops_the_start() {
    let bench = ClaudeBench::linux();
    let disk = &bench.bench.disk;
    disk.fail(
        "write",
        "/p/sessions/1",
        std::io::ErrorKind::PermissionDenied,
    );
    let options = SpawnCommandOptions {
        status_output_path: Some("/p/sessions/1/status.json".to_owned()),
        ..SpawnCommandOptions::new("claude", "/p", PermissionMode::Default)
    };
    let error = bench.adapter().build_command(&options).unwrap_err();
    let error = error.to_string();
    assert!(
        error.starts_with("Cannot create session directory at /p/sessions/1: "),
        "{error}"
    );
    // Nothing of the session was written.
    assert!(disk.files().is_empty());
}

#[test]
fn reads_a_version() {
    for case in load("claude-versions") {
        case.assert_returns(&parse_claude_version(&case.argument::<String>(0)));
    }
}

#[test]
fn declares_what_the_original_does() {
    type Adapter = ClaudeAdapter;
    let first_output = ["", "x\x1b[?25l", "\x1b[?25h"].map(Adapter::detect_first_output);
    let exit = Adapter::EXIT_SEQUENCE.map(|step| match step {
        ExitStep::Keys(keys) => json!(keys),
        ExitStep::Wait(wait) => json!({ "delayMs": u64::try_from(wait.as_millis()).unwrap() }),
    });
    let closes = [Platform::Windows, Platform::MacOs, Platform::Linux].map(|platform| {
        let bench = ClaudeBench::new(platform, Environment::default());
        bench.adapter().console_close_is_graceful()
    });
    let quiet_limit = u64::try_from(Adapter::HUNG_TURN_QUIET_LIMIT.as_millis()).unwrap();
    for case in load("claude-facts") {
        case.assert_returns(&json!({
            "name": Adapter::NAME,
            "displayName": Adapter::DISPLAY_NAME,
            "hooksRunNode": Adapter::HOOKS_RUN_NODE,
            "reportsCompaction": Adapter::REPORTS_COMPACTION,
            "runsCallsInOrder": Adapter::RUNS_CALLS_IN_ORDER,
            "sessionType": Adapter::SESSION_TYPE,
            "processNames": Adapter::PROCESS_NAMES,
            "supportsCallerSessionId": Adapter::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": Adapter::RESUME_PROMPT_DELIVERY,
            "supportsWslCli": Adapter::SUPPORTS_WSL_CLI,
            "remoteCliName": Adapter::REMOTE_CLI_NAME,
            "kangenticMcp": Adapter::KANGENTIC_MCP,
            "supportsReadOnlyLaunch": Adapter::SUPPORTS_READ_ONLY_LAUNCH,
            "supportsPlanAutoApproval": Adapter::SUPPORTS_PLAN_AUTO_APPROVAL,
            "deliversSessionStartContext": Adapter::DELIVERS_SESSION_START_CONTEXT,
            "restoresPermissionModeOnResume": Adapter::RESTORES_PERMISSION_MODE_ON_RESUME,
            "statedPermissionModeWinsOnResume": Adapter::STATED_PERMISSION_MODE_WINS_ON_RESUME,
            "backgroundCommands": {
                "source": Adapter::BACKGROUND_COMMANDS_SOURCE,
                "launchHint": Adapter::BACKGROUND_COMMANDS_LAUNCH_HINT,
            },
            "supportsReadableDirectories": Adapter::SUPPORTS_READABLE_DIRECTORIES,
            "takesSystemPrompt": Adapter::TAKES_SYSTEM_PROMPT,
            "designModel": Adapter::DESIGN_MODEL,
            "designEffort": Adapter::DESIGN_EFFORT,
            "reportsRateLimits": Adapter::REPORTS_RATE_LIMITS,
            "scopesTranscriptReadsByTime": Adapter::SCOPES_TRANSCRIPT_READS_BY_TIME,
            "pastedImageNativeExtensions": Adapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            "pastedImageReferenceTemplate": Adapter::PASTED_IMAGE_REFERENCE_TEMPLATE,
            "permissions": Adapter::permissions(),
            "defaultPermission": Adapter::DEFAULT_PERMISSION,
            "promptEndKeys": Adapter::PROMPT_END_KEYS,
            "reportsAgentStart": Adapter::REPORTS_AGENT_START,
            "hungTurn": { "quietLimitMs": quiet_limit, "interruptKeys": Adapter::HUNG_TURN_INTERRUPT_KEYS },
            "subagentSpawnToolName": Adapter::SUBAGENT_SPAWN_TOOL,
            "answerCapabilities": Adapter::answer_capabilities(),
            "reportsTurnEnd": Adapter::REPORTS_TURN_END,
            "pasteQueuesMidTurn": Adapter::PASTE_QUEUES_MID_TURN,
            "activity": Adapter::ACTIVITY,
            "statusFileIsFullRewrite": Adapter::STATUS_FILE_IS_FULL_REWRITE,
            "sessionHistoryIsFullRewrite": Adapter::SESSION_HISTORY_IS_FULL_REWRITE,
            "exitSequence": exit,
            "consoleCloseIsGraceful": closes,
            "firstOutput": first_output,
            // Only a command can be checked: `verify_command`.
            "verifiesPastes": false,
        }));
    }
}

#[test]
fn types_a_change_of_settings() {
    let adapter = ClaudeBench::linux().adapter();
    for case in load("claude-injections") {
        case.assert_returns(&adapter.injection_sequence(&case.argument::<SettingsChangeSpec>(0)));
    }
}

#[test]
fn names_the_conversation_to_copy_from_a_host() {
    let adapter = ClaudeBench::new(Platform::Windows, Environment::default()).adapter();
    let id = "2451ea6b-0035-47a3-bf0c-d2371074312c";
    for case in load("claude-host-transcripts") {
        let files = adapter.remote_transcript_files(id, r"C:\Users\dev\site", &case.argument(0));
        case.assert_returns(&files);
    }
}

fn mode_of(case: &Case) -> InjectionVerifyMode {
    match case.raw_argument(2).and_then(Value::as_str) {
        Some("submitted") => InjectionVerifyMode::Submitted,
        Some("none") => InjectionVerifyMode::None,
        _ => InjectionVerifyMode::CommandMatch,
    }
}

const FILE: &str = "/s/c.jsonl";

fn verifier_of(computer: &Computer) -> Arc<SlashCommandVerifier> {
    let tails = Arc::new(TranscriptTailCache::default());
    Arc::new(SlashCommandVerifier::new(computer.machine.clone(), tails))
}

#[test]
fn knows_whether_a_command_arrived() {
    for case in load("claude-command-checks") {
        let computer = Computer::linux(FakeDisk::of(&case));
        if let Some(conversation) = case.argument::<Option<String>>(0) {
            computer.disk.put(FILE, conversation);
        }
        let command: String = case.argument(1);
        let found = verifier_of(&computer).verify(FILE, &command, RECORDED_AT_MS, mode_of(&case));
        case.assert_returns(&found);
    }
}

fn command_entry(name: &str, timestamp: &str) -> String {
    let content = format!("<command-name>{name}</command-name>");
    let entry = json!({ "type": "system", "subtype": "local_command", "content": content, "timestamp": timestamp });
    entry.to_string() + "\n"
}

/// The cases of `claude-slash-command-verifier.test.ts` that wait.
#[tokio::test(start_paused = true)]
async fn waits_for_a_command_to_arrive() {
    let computer = Computer::linux(FakeDisk::default());
    let verifier = verifier_of(&computer);
    let wait = VerifyWait {
        timeout: Duration::from_millis(500),
        poll_interval: Duration::from_millis(20),
    };
    let look = |mode| verifier.verify_within(FILE, "/clear", RECORDED_AT_MS, mode, wait);
    let started = tokio::time::Instant::now();
    assert!(!look(InjectionVerifyMode::CommandMatch).await);
    assert!(started.elapsed() >= wait.timeout);
    // What is not a command match is looked for once.
    let started = tokio::time::Instant::now();
    assert!(!look(InjectionVerifyMode::Submitted).await);
    assert!(started.elapsed() < wait.poll_interval);
    // What is no command is not looked for, also when there is no conversation yet.
    let mode = InjectionVerifyMode::CommandMatch;
    assert!(
        verifier
            .verify_within(FILE, "hello", RECORDED_AT_MS, mode, wait)
            .await
    );
    assert!(started.elapsed() < wait.poll_interval);
    let arrives = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        computer
            .disk
            .put(FILE, command_entry("/clear", "2026-01-01T00:00:00.010Z"));
    };
    let (found, ()) = tokio::join!(look(InjectionVerifyMode::CommandMatch), arrives);
    assert!(found);
}

/// The app looks every 25 ms, so a line for each look would fill the log.
#[test]
fn says_now_and_then_that_a_command_did_not_arrive() {
    let computer = Computer::linux(FakeDisk::default());
    computer
        .disk
        .put(FILE, command_entry("/other", "2025-12-31T23:59:59.000Z"));
    let verifier = verifier_of(&computer);
    let look = |after_ms: i64| {
        computer.clock.set(RECORDED_AT_MS + after_ms);
        assert!(!verifier.verify(
            FILE,
            "/clear",
            RECORDED_AT_MS,
            InjectionVerifyMode::CommandMatch
        ));
        logged()
    };
    let expected = "[slash-verifier] \"/clear\" not yet in c.jsonl: \
        stop=watermark (system/local_command @ 2025-12-31T23:59:59.000Z), \
        watermark=2025-12-31T23:59:59.950Z, newest=2025-12-31T23:59:59.000Z, scanned=1";
    assert_eq!(look(0), [expected]);
    assert!(look(499).is_empty());
    for turn in 1..10 {
        assert_eq!(look(turn * 500).len(), 1, "{turn}");
    }
    // After ten lines there is one in five seconds.
    assert!(look(5000).is_empty());
    assert!(look(9499).is_empty());
    assert_eq!(look(9500).len(), 1);
}

/// The case of `claude-adapter-resumed-reads.test.ts`.
#[test]
fn looks_for_a_command_in_the_file_the_session_reported() {
    let bench = ClaudeBench::linux();
    let disk = &bench.bench.disk;
    let reported = "/home/dev/.claude/projects/-p/c-1.jsonl";
    disk.put(
        "/home/dev/.claude/projects/-p--kangentic-worktrees-fix/c-1.jsonl",
        "",
    );
    disk.put(
        reported,
        command_entry("/clear", "2026-01-01T00:00:00.010Z"),
    );
    let adapter = bench.adapter();
    let injection = CommandInjection {
        text: "/clear".to_owned(),
        agent_session_id: Some("c-1".to_owned()),
        cwd: Some("/p/.kangentic/worktrees/fix".to_owned()),
        transcript_path: Some(reported.to_owned()),
        sent_at_ms: Some(RECORDED_AT_MS),
        ..CommandInjection::default()
    };
    assert!(adapter.verify_command(&injection));
    for (agent_session_id, cwd) in [
        (None, injection.cwd.clone()),
        (injection.agent_session_id.clone(), None),
    ] {
        let unknown = CommandInjection {
            agent_session_id,
            cwd,
            ..injection.clone()
        };
        assert!(!adapter.verify_command(&unknown));
    }
}

/// The log line names the kind of an entry that has no subtype by its kind alone.
#[test]
fn names_an_entry_without_a_subtype_by_its_kind() {
    let computer = Computer::linux(FakeDisk::default());
    let line = r#"{"type":"user","timestamp":"2025-12-31T23:59:59.000Z"}"#;
    computer.disk.put(FILE, format!("{line}\n"));
    let found = verifier_of(&computer).verify(
        FILE,
        "/clear",
        RECORDED_AT_MS,
        InjectionVerifyMode::CommandMatch,
    );
    assert!(!found);
    let lines = logged();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("stop=watermark (user @ 2025-12-31T23:59:59.000Z)")),
        "{lines:?}"
    );
}
