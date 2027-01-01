//! The Codex adapter as a whole, and its accounts.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_codex::codex::accounts::{
    CodexAccounts, identify_codex_auth_file, without_sqlite_home,
};
use kangentic_agent_codex::codex::hook_manager::CODEX_WSL_HOOK_COPY_NAME;
use kangentic_agent_codex::codex::{CodexAdapter, CodexServices};
use kangentic_agent_codex::launch::{SettingsChangeSpec, SpawnCommandOptions};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, SshCliPlace};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::host_files::{HostCommandRequest, HostCommandResult};
use kangentic_agent_common::process::{ChildEvent, ExitStatus};
use kangentic_agent_common::utility_process::off_main_exec::{ExecFailureKind, ExecRunFailure};
use kangentic_agent_launch::accounts::{HardlinkHolds, IdentifyError, SharedHow};
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest, TranscriptTailCache,
};
use kangentic_shared_types::{
    AgentCapabilities, SessionIdLoginEvidence, SpawnFolderTrust, SpawnHookTrust, StoredCliTarget,
    TranscriptPageDirection, TranscriptPageUnavailableReason,
};
use serde_json::{Value, json};

use crate::codex_hook_trust::{listing_for, others_go_on, place_on};
use crate::fake_disk::FakeDisk;
use crate::outside::{
    AppServerRun, AppServers, Host, Runs, detection_of, failed, host_gone, host_hangs,
    host_printed, logged, pretend_programs, printed,
};
use crate::{Computer, each_case, target_named, target_with};

const HELP: &str =
    include_str!("../../../../../../../tests/fixtures/codex-help/codex-0.171.0-help.txt");
const CODEX: &str = r"C:\npm\codex.exe";
const PROJECT: &str = r"C:\Users\dev\project";
const WORKTREE: &str = r"C:\Users\dev\project\.kangentic\worktrees\7";
const OLD_HOOKS: &str = r"C:\Users\dev\project\.codex\hooks.json";
const CONFIG: &str = "C:/Users/dev/.codex/config.toml";
const ID: &str = "019d60ac-b67c-7a22-8bcb-af55c1295c98";
const MINUTE: i64 = 60_000;

/// What the Codex of a test answers. A test can change it while it runs.
#[derive(Debug)]
struct Says {
    /// `None` when `--help` fails.
    help: Option<String>,
    version: &'static str,
    /// Whether it lists its models, or answers with an error.
    lists_models: bool,
    /// Whether it answers anything over its server.
    answers: bool,
    trusts_hooks: bool,
}

/// Codex on a computer with Windows, so that a run is told by its whole line.
struct Codex {
    computer: Computer,
    adapter: CodexAdapter,
    services: CodexServices,
    says: Arc<Mutex<Says>>,
    servers: AppServers,
    runs: Runs,
}

fn codex() -> Codex {
    let computer = Computer::with(FakeDisk::default(), Platform::Windows);
    computer.disk.put(CODEX, "MZ codex 1");
    computer.disk.put("C:/app/hook.exe", "the hook program");
    let says = Arc::new(Mutex::new(Says {
        help: Some(HELP.to_owned()),
        version: "codex-cli 0.174.0",
        lists_models: true,
        answers: true,
        trusts_hooks: true,
    }));
    let asked = Arc::clone(&says);
    let (off_main, runs) = pretend_programs(Platform::Windows, move |line| {
        let says = asked.lock().unwrap();
        if line.contains("--version") {
            return printed(says.version);
        }
        says.help
            .as_deref()
            .map_or_else(|| failed("timeout"), printed)
    });
    let playing: Arc<Mutex<Option<AppServers>>> = Arc::default();
    let (asked, known) = (Arc::clone(&says), Arc::clone(&playing));
    let servers = AppServers::played_by(&off_main, move |method, _| {
        let says = asked.lock().unwrap();
        let model = |name: &str, efforts: &[&str]| {
            let efforts: Vec<Value> = efforts
                .iter()
                .map(|effort| json!({ "reasoningEffort": effort }))
                .collect();
            json!({ "model": name, "displayName": name.to_uppercase(), "supportedReasoningEfforts": efforts })
        };
        match method {
            _ if !says.answers => Vec::new(),
            "initialize" => vec![json!({ "result": {} })],
            "model/list" if says.lists_models => {
                let models = [
                    model("model-a", &["low", "medium"]),
                    model("model-b", &["high"]),
                ];
                vec![json!({ "result": { "data": models, "nextCursor": null } })]
            }
            "hooks/list" if says.trusts_hooks => {
                let servers = known.lock().unwrap().as_ref().unwrap().started();
                let with_hooks = servers
                    .iter()
                    .rev()
                    .find(|server| server.args.len() > 1)
                    .unwrap();
                vec![json!({ "result": listing_for(&with_hooks.args) })]
            }
            "hooks/list" => vec![json!({ "result": listing_for(&[]) })],
            "model/list" => vec![json!({ "error": {} })],
            _ => Vec::new(),
        }
    });
    *playing.lock().unwrap() = Some(servers.clone());
    let detection = detection_of(&computer, Arc::clone(&off_main));
    let cli_runs = CliRuns::new(
        off_main,
        Arc::clone(&detection.targets),
        Arc::clone(&computer.disk) as _,
        Platform::Windows,
    );
    let services = CodexServices {
        machine: computer.machine.clone(),
        detection,
        runs: Arc::new(cli_runs),
        hook: AgentHook::new("C:/app/hook.exe", Platform::Windows),
        tails: Arc::new(TranscriptTailCache::default()),
    };
    Codex {
        computer,
        adapter: CodexAdapter::new(services.clone()),
        services,
        says,
        servers,
        runs,
    }
}

impl Codex {
    fn says(&self, change: impl FnOnce(&mut Says)) {
        change(&mut self.says.lock().unwrap());
    }

    async fn detected(self) -> Self {
        let found = self
            .adapter
            .detect(Some(CODEX), DetectOptions::default())
            .await;
        assert!(found.found, "{found:?}");
        self
    }

    /// Codex found, and all it was asked answered.
    async fn ready() -> Self {
        let codex = codex().detected().await;
        codex.adapter.ensure_trust(WORKTREE, None).await;
        codex
    }

    /// The servers that were asked for their models, and those asked about hooks.
    fn asked(&self) -> (usize, usize) {
        let servers = self.servers.started();
        let models = servers
            .iter()
            .filter(|server| server.args.len() == 1)
            .count();
        (models, servers.len() - models)
    }

    fn helps(&self) -> usize {
        let lines = self.runs.asked(|file, _, _| json!(file));
        lines
            .iter()
            .filter(|line| line.as_str().unwrap().contains("--help"))
            .count()
    }

    async fn capabilities(&self) -> AgentCapabilities {
        self.adapter.discover_capabilities(CODEX, false).await
    }

    /// The one run that was started.
    async fn run(&self) -> Arc<AppServerRun> {
        while self.servers.started().is_empty() {
            tokio::task::yield_now().await;
        }
        Arc::clone(&self.servers.started()[0])
    }
}

/// A launch in the worktree, with more or other options.
fn launch(more: Value) -> SpawnCommandOptions {
    let mut options = json!({
        "agentPath": CODEX, "taskId": "task-1", "cwd": WORKTREE, "permissionMode": "default", "shell": "bash",
        "ptySessionId": "session-1",
    });
    for (name, value) in more.as_object().unwrap() {
        options[name] = value.clone();
    }
    serde_json::from_value(options).unwrap()
}

fn launch_at(target: Option<CliTarget>, session: &str) -> SpawnCommandOptions {
    SpawnCommandOptions {
        cli_target: target,
        ..launch(json!({ "ptySessionId": session }))
    }
}

/// The options of a session that gets hooks.
fn with_events(session: &str) -> Value {
    json!({
        "ptySessionId": session, "projectRoot": PROJECT,
        "eventsOutputPath": format!(r"{PROJECT}\.kangentic\sessions\{session}\events.jsonl"),
    })
}

fn stored(kind: &str) -> StoredCliTarget {
    let ssh = json!({
        "kind": "ssh", "hostId": "host-1", "home": "/home/dev", "shellName": "bash",
        "localHome": r"C:\Users\dev\hosts\host-1", "roots": [{ "local": PROJECT, "host": "/home/dev/shop" }],
    });
    let wsl = json!({
        "kind": "wsl", "distro": "Ubuntu",
        "facts": {
            "distro": "Ubuntu", "homeLinux": "/home/dev", "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev",
            "uncRoot": r"\\wsl.localhost\Ubuntu", "interactivePath": "/usr/bin", "env": {}, "networkingMode": "nat",
        },
    });
    serde_json::from_value(if kind == "ssh" { ssh } else { wsl }).unwrap()
}

#[test]
fn describes_itself_as_the_original_does() {
    each_case("codex-facts", |case| {
        let remote = CodexAdapter::remote_files();
        let tools: Vec<Value> = CodexAdapter::FILE_CHANGE_TOOLS
            .iter()
            .map(|(tool, field)| json!({ "tool": tool, "pathField": field }))
            .collect();
        case.assert_returns(&json!({
            "name": CodexAdapter::NAME,
            "displayName": CodexAdapter::DISPLAY_NAME,
            "sessionType": CodexAdapter::SESSION_TYPE,
            "processNames": CodexAdapter::PROCESS_NAMES,
            "hooksRunNode": CodexAdapter::HOOKS_RUN_NODE,
            "reportsRateLimits": CodexAdapter::REPORTS_RATE_LIMITS,
            "reportsCompaction": CodexAdapter::REPORTS_COMPACTION,
            "supportsCallerSessionId": CodexAdapter::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": CodexAdapter::RESUME_PROMPT_DELIVERY,
            "supportsWslCli": CodexAdapter::SUPPORTS_WSL_CLI,
            "remoteCliName": CodexAdapter::REMOTE_CLI_NAME,
            "capturesInteractiveSessionId": CodexAdapter::CAPTURES_INTERACTIVE_SESSION_ID,
            "kangenticMcp": CodexAdapter::KANGENTIC_MCP,
            "permissions": CodexAdapter::permissions(),
            "defaultPermission": CodexAdapter::DEFAULT_PERMISSION,
            "launchOptions": CodexAdapter::launch_options(),
            "scopesTranscriptReadsByTime": CodexAdapter::SCOPES_TRANSCRIPT_READS_BY_TIME,
            "fileChangeTools": tools,
            "backgroundCommands": {
                "source": CodexAdapter::BACKGROUND_COMMANDS_SOURCE,
                "launchHint": CodexAdapter::BACKGROUND_COMMANDS_LAUNCH_HINT,
            },
            "pastedImages": CodexAdapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            "subagentSpawnTool": CodexAdapter::SUBAGENT_SPAWN_TOOL_NAME,
            "answerCapabilities": CodexAdapter::answer_capabilities(),
            "exitSequence": CodexAdapter::exit_sequence(),
            "firstOutput": (["", "x", "\x1b[?25l", "a\x1b[?25h"].map(CodexAdapter::detects_first_output)),
            "remoteFiles": { "home": remote.home, "project": remote.project },
            "canVerifySlash": CodexAdapter::CAN_VERIFY_SLASH_SUBMISSION,
            "reportsTurnEnd": CodexAdapter::REPORTS_TURN_END,
            "longPaste": [CodexAdapter::LONG_PASTE_PATTERN, "", CodexAdapter::LONG_PASTE_OVER_CHARACTERS],
            "activity": CodexAdapter::ACTIVITY,
            "status": null,
            "withinSpawnWindow": CodexAdapter::FILESYSTEM_MATCH_WITHIN_SPAWN_WINDOW,
            "startsAtFirstPrompt": CodexAdapter::CONVERSATION_STARTS_AT_FIRST_PROMPT,
            "historyIsFullRewrite": CodexAdapter::HISTORY_IS_FULL_REWRITE,
            "historySuppresses": CodexAdapter::HISTORY_SUPPRESSES_PTY_FALLBACK,
            "streamSuppresses": CodexAdapter::STREAM_SUPPRESSES_PTY_FALLBACK,
        }));
        assert!(remote.private.is_empty() && remote.project[0].ends_with(CODEX_WSL_HOOK_COPY_NAME));
    });
    each_case("codex-event-line", |case| {
        case.assert_returns(&CodexAdapter::parse_event(&case.argument::<String>(0)));
    });
}

#[test]
fn finds_the_id_of_a_session() {
    each_case("codex-id-from-hook", |case| {
        case.assert_returns(&CodexAdapter::session_id_from_hook(
            &case.argument::<String>(0),
        ));
    });
    each_case("codex-id-from-output", |case| {
        case.assert_returns(&CodexAdapter::session_id_from_output(
            &case.argument::<String>(0),
        ));
    });
    let read = |context: &str| logged(|| CodexAdapter::session_id_from_hook(context)).1;
    assert_eq!(
        read(&json!({ "session_id": ID }).to_string()),
        ["[codex] Captured session ID from hook: 019d60ac-b67c-7a..."]
    );
    assert_eq!(
        read(r#"{"cwd":"/p","model":"x"}"#),
        ["[codex] SessionStart hookContext missing session_id. Keys: cwd, model"]
    );
    assert_eq!(
        read("no json"),
        ["[codex] Failed to parse SessionStart hookContext"]
    );
}

#[test]
fn searches_a_host_for_the_rollout_and_nothing_else() {
    let codex = codex();
    each_case("codex-remote-transcript", |case| {
        let (id, place): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&codex.adapter.remote_transcript_files(&id, &stored(&place)));
    });
}

#[tokio::test]
async fn names_the_model_a_command_was_started_with() {
    let unread = codex();
    each_case("codex-configured-model", |case| {
        let model = unread
            .adapter
            .configured_model_from_command(&case.argument::<String>(0));
        case.assert_returns(&model);
    });
    let codex = Codex::ready().await;
    let model = codex
        .adapter
        .configured_model_from_command("codex --model model-a");
    assert_eq!(model.unwrap().display_name, "MODEL-A");
}

/// `codex-grok-accounts.test.ts`
#[test]
fn reads_the_login_of_an_auth_file() {
    each_case("codex-auth-file", |case| {
        let identity = identify_codex_auth_file(&case.argument::<String>(0));
        let identity = identity.map(|identity| {
            assert!(identity.org_id.is_none());
            json!({
                "signedIn": identity.signed_in, "email": identity.email, "plan": identity.plan,
                "hasSubscription": identity.has_subscription,
            })
        });
        case.assert_returns(&identity);
    });
    each_case("codex-without-sqlite-home", |case| {
        case.assert_returns(&without_sqlite_home(&case.argument::<String>(0)));
    });
}

fn accounts_on(codex: &Codex) -> &CodexAccounts {
    codex.adapter.accounts()
}

#[test]
fn an_account_shares_conversations_and_keeps_its_login() {
    each_case("codex-account-facts", |case| {
        let computer = Computer::of(case);
        let runs = Arc::clone(&codex().services.runs);
        let support = CodexAccounts {
            machine: computer.machine.clone(),
            runs,
        }
        .support();
        let entries: Vec<Value> = support
            .shared_entries
            .iter()
            .map(|entry| {
                let (how, bearing, holds, changed) = match &entry.how {
                    SharedHow::LinkDir { conversation_bearing, only_on: None } => {
                        ("link-dir", Some(*conversation_bearing), None, false)
                    }
                    SharedHow::HardlinkFile { holds } => {
                        let other = (*holds == HardlinkHolds::Other).then_some("other");
                        ("hardlink-file", Some(false), other, false)
                    }
                    SharedHow::CopyFile(copy) => {
                        assert!(!copy.required && !copy.report_replaced);
                        ("copy-file", None, None, copy.transform.is_some())
                    }
                    _ => panic!("{} is shared in another way", entry.name),
                };
                json!({
                    "name": entry.name, "how": how, "conversationBearing": bearing, "holds": holds, "changed": changed,
                })
            })
            .collect();
        let is_refusal = support.is_conversation_refusal.as_ref().unwrap();
        let details = [
            "Encrypted content organization_id did not match",
            "ENCRYPTED CONTENT",
            "organization_id did not match",
            "rate limit",
            "",
        ];
        case.assert_returns(&json!({
            "defaultHome": (support.default_home)(),
            "accountEnv": (support.account_env)("/accounts/2", "/home/dev/.codex"),
            "homeEnvVars": support.home_env_vars,
            "loginArgs": support.login_args,
            "conversationsStayOnAccount": support.conversations_stay_on_account,
            "unproven": support.unproven,
            "overriding": support.base.overriding_credential_env_vars,
            "entries": entries,
            "refusals": (details.map(|detail| is_refusal(detail))),
        }));
    });
}

/// How `codex login status` ends.
#[derive(Debug, Clone, Copy)]
enum Ends {
    Exit(i64),
    Signal,
    NotStarted,
}

/// What a read of the login gives when `login status` ends like this.
async fn identified(
    codex: &Codex,
    home: Option<&str>,
    ends: Ends,
) -> Result<bool, (ExecRunFailure, bool)> {
    let end = async {
        let run = codex.run().await;
        match ends {
            Ends::Exit(code) => run.exits(code),
            Ends::Signal => run.tell(ChildEvent::Exit(ExitStatus {
                code: None,
                signal: Some("SIGKILL".to_owned()),
            })),
            Ends::NotStarted => run.tell(ChildEvent::Failed(host_gone())),
        }
    };
    let (identity, ()) = tokio::join!(accounts_on(codex).identify(CODEX, home), end);
    identity
        .map(|identity| identity.signed_in)
        .map_err(|error| match error {
            IdentifyError::NoAnswer(error) => (error.run_failure.unwrap(), error.cause.is_some()),
            IdentifyError::Other(error) => unreachable!("{error}"),
        })
}

/// `codex-account-login-status.test.ts`
#[tokio::test]
async fn asks_codex_for_a_login_that_is_in_no_file() {
    let accounts = codex();
    assert_eq!(
        identified(&accounts, Some(r"C:\accounts\2"), Ends::Exit(0)).await,
        Ok(true)
    );
    let run = accounts.run().await;
    assert_eq!(run.command, CODEX);
    assert_eq!(run.args, ["login", "status"]);
    assert_eq!(run.options.cwd.as_deref(), Some(r"C:\Temp"));
    for name in ["CODEX_HOME", "CODEX_SQLITE_HOME"] {
        assert_eq!(
            run.options.env.get(name).map(String::as_str),
            Some(r"C:\accounts\2")
        );
    }
    let accounts = codex();
    assert_eq!(identified(&accounts, None, Ends::Exit(1)).await, Ok(false));
    assert!(!accounts.run().await.options.env.contains_key("CODEX_HOME"));
    // An empty home is none, and a file that holds no login does not say that nobody is signed in.
    let accounts = codex();
    accounts
        .computer
        .disk
        .put(r"C:\Users\dev\.codex\auth.json", "{}");
    for home in [None, Some("")] {
        accounts.servers.clear();
        assert_eq!(identified(&accounts, home, Ends::Exit(0)).await, Ok(true));
        assert!(!accounts.run().await.options.env.contains_key("CODEX_HOME"));
    }

    let failure = |kind, exit_code| ExecRunFailure { kind, exit_code };
    for (ends, expected) in [
        (
            Ends::Exit(2),
            (failure(ExecFailureKind::ExitCode, Some(2)), false),
        ),
        (
            Ends::Signal,
            (failure(ExecFailureKind::Signal, None), false),
        ),
        (
            Ends::NotStarted,
            (failure(ExecFailureKind::SpawnError, None), true),
        ),
    ] {
        assert_eq!(
            identified(&codex(), None, ends).await,
            Err(expected),
            "{ends:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn stops_a_login_status_that_does_not_end() {
    let codex = codex();
    let started = tokio::time::Instant::now();
    let error = accounts_on(&codex).identify(CODEX, None).await.unwrap_err();
    assert_eq!(started.elapsed(), Duration::from_secs(20));
    let IdentifyError::NoAnswer(error) = error else {
        panic!("{error}")
    };
    assert_eq!(error.run_failure.unwrap().kind, ExecFailureKind::Timeout);
    assert!(codex.run().await.is_stopped());
}

#[tokio::test]
async fn tells_whether_the_home_of_a_session_holds_a_login() {
    const ACCOUNT: &str = r"C:\accounts\2";
    let login = r#"{"OPENAI_API_KEY":"sk-x"}"#;
    let evidence = async |own: bool, account: bool, home: Option<&str>, exit: i64| {
        let codex = codex();
        for (folder, has_login) in [(r"C:\Users\dev\.codex", own), (ACCOUNT, account)] {
            if has_login {
                codex
                    .computer
                    .disk
                    .put(&format!(r"{folder}\auth.json"), login);
            }
        }
        let is_asked = Arc::new(AtomicBool::new(false));
        let end = async {
            codex.run().await.exits(exit);
            is_asked.store(true, Ordering::SeqCst);
            std::future::pending::<()>().await;
        };
        let answer = tokio::select! {
            answer = accounts_on(&codex).login_evidence(Some(CODEX), None, home) => answer,
            () = end => unreachable!(),
        };
        (answer, is_asked.load(Ordering::SeqCst))
    };
    use SessionIdLoginEvidence::{SignedIn, SignedOut, Unknown};
    assert_eq!(evidence(true, false, None, 9).await, (SignedIn, false));
    assert_eq!(evidence(false, true, None, 1).await, (SignedOut, true));
    assert_eq!(evidence(false, false, None, 0).await, (SignedIn, true));
    assert_eq!(evidence(false, false, None, 2).await, (Unknown, true));
    assert_eq!(
        evidence(false, true, Some(ACCOUNT), 9).await,
        (SignedIn, false)
    );
    assert_eq!(
        evidence(true, false, Some(ACCOUNT), 1).await,
        (SignedOut, true)
    );

    // Nothing is asked without a path, or of a Codex that is not on this computer.
    let codex = codex();
    let accounts = accounts_on(&codex);
    for path in [None, Some("")] {
        assert_eq!(accounts.login_evidence(path, None, None).await, Unknown);
    }
    for kind in ["wsl", "ssh"] {
        let target = stored(kind);
        assert_eq!(
            accounts
                .login_evidence(Some(CODEX), Some(&target), None)
                .await,
            Unknown
        );
    }
    assert!(codex.servers.started().is_empty());
}

#[tokio::test(start_paused = true)]
async fn asks_a_codex_it_finds_what_the_first_start_needs() {
    let codex = codex().detected().await;
    codex.adapter.ensure_trust(WORKTREE, None).await;
    assert_eq!((codex.asked(), codex.helps()), ((1, 1), 2));
    let command = codex
        .adapter
        .build_command(&launch(with_events("session-1")));
    assert!(
        command.contains("hooks.SessionStart=") && command.contains("hooks.state="),
        "{command}"
    );
    assert!(command.contains("approvals_reviewer"), "{command}");

    // A second look asks nothing again.
    let codex = codex.detected().await;
    assert_eq!((codex.asked(), codex.helps()), ((1, 1), 2));
    // A forced one forgets the help.
    codex.adapter.invalidate_detection_cache();
    let command = codex.adapter.build_command(&launch(json!({})));
    assert!(!command.contains("approvals_reviewer"), "{command}");
}

#[tokio::test(start_paused = true)]
async fn asks_nothing_of_a_codex_it_did_not_find_now() {
    let first = codex();
    first
        .services
        .detection
        .store
        .enable(r"C:\config\probes.json");
    let first = first.detected().await;
    first.adapter.ensure_trust(WORKTREE, None).await;
    let asked = (first.asked(), first.helps());
    // The next launch of the app remembers it.
    let second = CodexAdapter::new(first.services.clone());
    let list = DetectOptions {
        allow_remembered: true,
        ..DetectOptions::default()
    };
    let found = second.detect(Some(CODEX), list).await;
    assert!(found.found && found.remembered, "{found:?}");
    assert_eq!((first.asked(), first.helps()), asked);

    let missing = codex();
    let found = missing
        .adapter
        .detect(Some(r"C:\gone\codex.exe"), DetectOptions::default())
        .await;
    assert!(!found.found);
    others_go_on().await;
    assert_eq!((missing.asked(), missing.helps()), ((0, 0), 0));
}

/// The Codex of a distro is asked there.
#[tokio::test(start_paused = true)]
async fn asks_a_codex_in_a_distro_there() {
    let path = r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\codex";
    let codex = codex();
    codex.computer.disk.put(path, "x");
    let found = codex
        .adapter
        .detect(Some(path), DetectOptions::default())
        .await;
    assert!(found.found && found.cli_target.is_some(), "{found:?}");
    let place = target_named("wsl", "codex").unwrap().place().clone();
    codex.adapter.ensure_trust(WORKTREE, Some(&place)).await;
    let servers = codex.servers.started();
    assert_eq!(servers.len(), 2);
    for server in servers {
        let line = format!("{} {}", server.command, server.args.join(" "));
        assert!(
            line.contains("wsl") && line.contains("app-server"),
            "{line}"
        );
    }
}

/// Runs a start and says how long it waited, in milliseconds.
async fn waited(start: impl Future<Output = ()>) -> u128 {
    let started = tokio::time::Instant::now();
    start.await;
    started.elapsed().as_millis()
}

#[tokio::test(start_paused = true)]
async fn waits_eight_seconds_at_most_for_what_codex_says() {
    let silent = codex();
    silent.says(|says| says.answers = false);
    let silent = silent.detected().await;
    assert_eq!(
        waited(silent.adapter.ensure_trust(WORKTREE, None)).await,
        8000
    );
    let command = silent
        .adapter
        .build_command(&launch(with_events("session-1")));
    assert!(!command.contains("hooks."), "{command}");
    assert_eq!(
        silent.adapter.take_spawn_hook_trust("session-1"),
        Some(SpawnHookTrust::Unread)
    );
    let answered = codex().detected().await;
    assert!(waited(answered.adapter.ensure_trust(WORKTREE, None)).await < 8000);
}

/// `codex-adapter.test.ts`, "what a built command's hooks came to".
#[tokio::test(start_paused = true)]
async fn tells_once_what_came_of_the_hooks_of_a_start() {
    let codex = Codex::ready().await;
    let take = |session: &str| codex.adapter.take_spawn_hook_trust(session);
    codex.adapter.build_command(&launch(with_events("hooked")));
    codex
        .adapter
        .build_command(&launch(json!({ "ptySessionId": "plain" })));
    codex
        .adapter
        .build_command(&launch(json!({ "ptySessionId": "" })));
    assert_eq!(take("hooked"), Some(SpawnHookTrust::Confirmed));
    assert_eq!(take("hooked"), None);
    assert_eq!(take("plain"), Some(SpawnHookTrust::NoHooks));
    assert_eq!(take(""), None);

    // Codex trusts them, and their program cannot be put into the folder.
    codex.computer.disk.remove("C:/app/hook.exe");
    let mut elsewhere = with_events("no-program");
    elsewhere["cwd"] = json!(r"C:\Users\dev\project\.kangentic\worktrees\8");
    codex.adapter.build_command(&launch(elsewhere));
    assert_eq!(take("no-program"), Some(SpawnHookTrust::SetupFailed));

    // A command that is never started leaves nothing.
    codex
        .adapter
        .build_command(&launch(with_events("released")));
    codex.adapter.remove_hooks(WORKTREE, Some("released"));
    assert_eq!(take("released"), None);
    assert_eq!(codex.adapter.take_spawn_folder_trust("released"), None);

    let refusing = self::codex();
    refusing.says(|says| says.trusts_hooks = false);
    let refusing = refusing.detected().await;
    refusing.adapter.ensure_trust(WORKTREE, None).await;
    refusing
        .adapter
        .build_command(&launch(with_events("refused")));
    assert_eq!(
        refusing.adapter.take_spawn_hook_trust("refused"),
        Some(SpawnHookTrust::NotConfirmed)
    );
}

/// `codex-spawn-folder-trust.test.ts`
#[tokio::test]
async fn tells_once_what_came_of_the_trust_in_a_folder() {
    let codex = codex();
    let adapter = &codex.adapter;
    let built = |options: &SpawnCommandOptions| {
        adapter.build_command(options);
        let session = options.pty_session_id.as_deref().unwrap();
        let trust = adapter.take_spawn_folder_trust(session);
        assert_eq!(adapter.take_spawn_folder_trust(session), None);
        trust.unwrap()
    };
    let here = launch(json!({}));
    assert_eq!(built(&here), SpawnFolderTrust::Unknown);
    adapter.ensure_trust(&format!(r"{WORKTREE}\"), None).await;
    assert_eq!(built(&here), SpawnFolderTrust::Written);
    let spelled =
        launch(json!({ "cwd": "C:/Users/dev/project/.kangentic/worktrees/../WORKTREES/7" }));
    assert_eq!(built(&spelled), SpawnFolderTrust::Written);
    assert_eq!(
        built(&launch(json!({ "cwd": PROJECT }))),
        SpawnFolderTrust::Unknown
    );
    adapter.ensure_trust(WORKTREE, None).await;
    assert_eq!(built(&here), SpawnFolderTrust::AlreadyTrusted);

    // Each distro and each host has its own.
    let distro = |name: &str| {
        let target = target_named("wsl", "codex").unwrap();
        let mut place = target.place().clone();
        if let CliPlace::Wsl(wsl) = &mut place {
            wsl.distro = name.to_owned();
        }
        CliTarget::new(place, target.linux_cli_path())
    };
    let host = |id: &str| {
        let target = target_with("ssh", "codex", Platform::Windows, &Default::default()).unwrap();
        let mut place = target.place().clone();
        if let CliPlace::Ssh(ssh) = &mut place {
            ssh.host_id = id.to_owned();
        }
        CliTarget::new(place, target.linux_cli_path())
    };
    let (ubuntu, first_host) = (distro("Ubuntu"), host("host-a"));
    assert_eq!(
        built(&launch_at(Some(ubuntu.clone()), "s")),
        SpawnFolderTrust::Unknown
    );
    adapter.ensure_trust(WORKTREE, Some(ubuntu.place())).await;
    adapter
        .ensure_trust(WORKTREE, Some(first_host.place()))
        .await;
    for (target, trust) in [
        (distro("UBUNTU"), SpawnFolderTrust::Written),
        (distro("Debian"), SpawnFolderTrust::Unknown),
        (first_host.clone(), SpawnFolderTrust::Written),
        (host("host-b"), SpawnFolderTrust::Unknown),
    ] {
        assert_eq!(built(&launch_at(Some(target), "s")), trust);
    }

    // A new worktree at the path of a removed one starts with nothing.
    adapter.on_worktree_removed(WORKTREE, None).await;
    for target in [None, Some(ubuntu), Some(first_host)] {
        assert_eq!(built(&launch_at(target, "s")), SpawnFolderTrust::Unknown);
    }
    let config = &codex.computer.disk.files()[CONFIG];
    assert!(!config.contains("worktrees"), "{config}");
}

#[tokio::test]
async fn moves_and_sweeps_the_trust_of_folders() {
    let codex = codex();
    codex.adapter.ensure_trust(PROJECT, None).await;
    codex.adapter.ensure_trust(WORKTREE, None).await;
    codex.computer.disk.put(&format!(r"{PROJECT}\a.txt"), "a");
    assert_eq!(codex.adapter.sweep_removed_folder_trust().await, 1);
    codex
        .adapter
        .on_project_relocated(PROJECT, r"C:\Users\dev\moved")
        .await;
    let config = &codex.computer.disk.files()[CONFIG];
    assert!(
        config.contains(r"C:\Users\dev\moved") && !config.contains("project'"),
        "{config}"
    );
}

/// `codex-adapter.test.ts`, "buildCommand - reasoning effort".
#[tokio::test]
async fn passes_an_effort_codex_lists() {
    let codex = Codex::ready().await;
    let built = |more: Value| logged(|| codex.adapter.build_command(&launch(more)));
    let left_out = |why: &str| format!("[codex] effort \"high\" left out: {why}");
    for more in [
        json!({ "effort": " high " }),
        json!({ "effort": "high", "model": "model-b" }),
        json!({ "effort": "high", "sessionId": ID, "resume": true }),
        json!({ "effort": "high", "nonInteractive": true }),
    ] {
        let (command, log) = built(more);
        assert!(command.contains("model_reasoning_effort=high"), "{command}");
        assert!(log.is_empty(), "{log:?}");
    }
    let (command, log) = built(json!({ "effort": "high", "model": "model-a" }));
    assert!(!command.contains("model_reasoning_effort"), "{command}");
    assert_eq!(log, [left_out("Codex does not list it for this model")]);
    assert!(built(json!({ "effort": "  " })).1.is_empty());

    let unread = self::codex();
    let (command, log) = logged(|| {
        unread
            .adapter
            .build_command(&launch(json!({ "effort": "high" })))
    });
    assert!(!command.contains("model_reasoning_effort"), "{command}");
    assert_eq!(log, [left_out("no model list read for this Codex")]);
}

/// `codex-adapter.test.ts`, "concurrent-session hook holds".
#[tokio::test]
async fn takes_old_hooks_out_when_the_last_session_ends() {
    let old = json!([{ "event": "PreToolUse", "command": "node \"/seed/.kangentic/event-bridge.js\" \"/e.jsonl\" tool_start" }]);
    let codex = codex();
    let has_hooks = || {
        codex
            .computer
            .disk
            .files()
            .contains_key("C:/Users/dev/project/.codex/hooks.json")
    };
    let start = |session: &str| {
        codex.adapter.build_command(&launch(with_events(session)));
    };
    start("first");
    start("second");
    codex.computer.disk.put(OLD_HOOKS, old.to_string());
    codex.adapter.remove_hooks(WORKTREE, Some("first"));
    codex.adapter.remove_hooks(WORKTREE, Some("first"));
    assert!(has_hooks());
    codex.adapter.remove_hooks(WORKTREE, Some("second"));
    assert!(!has_hooks());

    // The removal of a project names no session.
    start("third");
    codex.computer.disk.put(OLD_HOOKS, old.to_string());
    codex.adapter.remove_hooks(PROJECT, None);
    assert!(!has_hooks());
}

/// `codex-adapter.test.ts`, "getInjectionSequence".
#[tokio::test]
async fn types_a_change_of_model_into_a_codex_that_takes_it() {
    let change = SettingsChangeSpec {
        model: Some("model-b".to_owned()),
        model_changed: true,
        effort: Some("high".to_owned()),
        effort_changed: false,
    };
    let typed = "/model model-b --reasoning=high";
    for (version, lists_models, expected) in [
        ("codex-cli 0.174.0", true, vec![typed]),
        ("codex-cli 0.163.0", true, vec![]),
        ("codex-cli 0.174.0", false, vec![]),
    ] {
        let codex = codex();
        assert_eq!(
            codex.adapter.injection_sequence(&change),
            Vec::<String>::new()
        );
        codex.says(|says| {
            says.version = version;
            says.lists_models = lists_models;
        });
        let codex = codex.detected().await;
        codex.adapter.ensure_trust(WORKTREE, None).await;
        assert_eq!(
            codex.adapter.injection_sequence(&change),
            expected,
            "{version}"
        );
    }
}

fn modes(capabilities: &AgentCapabilities) -> Option<Value> {
    let permissions = capabilities.permissions.as_ref()?;
    Some(permissions.iter().map(|entry| json!(entry.mode)).collect())
}

/// `codex-capabilities-cache.test.ts`. How often the list is asked for shows whether an answer was kept: a new one
/// scans the rollouts, and the model of a new rollout is in it.
#[tokio::test]
async fn keeps_an_answer_with_the_list_for_twelve_hours() {
    let codex = codex();
    let first = codex.capabilities().await;
    assert_eq!(
        first.effort_levels,
        Some(["low", "medium", "high"].map(str::to_owned).into())
    );
    assert_eq!(first.supports_model_override, Some(true));
    let with_auto = json!([
        "plan",
        "dontAsk",
        "default",
        "auto",
        "acceptEdits",
        "bypassPermissions"
    ]);
    assert_eq!(modes(&first), Some(with_auto));

    let rollout = json!({ "type": "turn_context", "payload": { "model": "later" } });
    let path = r"C:\Users\dev\.codex\sessions\2026\01\01\rollout-a.jsonl";
    codex.computer.disk.put(path, rollout.to_string());
    let has_later = |capabilities: &AgentCapabilities| {
        capabilities
            .models
            .as_ref()
            .unwrap()
            .iter()
            .any(|model| model == "later")
    };
    codex.computer.clock.move_by(12 * 60 * MINUTE - 1);
    let kept = codex.capabilities().await;
    assert_eq!((has_later(&kept), codex.asked()), (false, (1, 0)));
    codex.computer.clock.move_by(1);
    assert!(has_later(&codex.capabilities().await));
}

#[tokio::test]
async fn asks_again_when_it_is_told_to() {
    let codex = codex();
    codex.capabilities().await;
    // The list of models is not a minute old.
    codex.computer.clock.move_by(MINUTE - 1);
    codex.adapter.discover_capabilities(CODEX, true).await;
    assert_eq!(codex.asked(), (1, 0));
    codex.computer.clock.move_by(1);
    codex.capabilities().await;
    assert_eq!(codex.asked(), (1, 0));
    codex.adapter.discover_capabilities(CODEX, true).await;
    assert_eq!((codex.asked(), codex.helps()), ((2, 0), 2));
    codex.adapter.invalidate_detection_cache();
    codex.capabilities().await;
    assert_eq!(codex.helps(), 4);
}

#[tokio::test]
async fn keeps_an_answer_without_the_list_or_the_help_for_five_minutes() {
    for without_help in [false, true] {
        let codex = codex();
        codex.says(|says| {
            says.lists_models = without_help;
            says.help = says.help.take().filter(|_| !without_help);
        });
        let first = codex.capabilities().await;
        assert_eq!(first.supports_model_override, Some(!without_help));
        assert_eq!(modes(&first).is_some(), !without_help);
        codex.says(|says| {
            says.lists_models = true;
            says.help = Some(HELP.to_owned());
        });
        codex.computer.clock.move_by(5 * MINUTE - 1);
        assert_eq!(codex.capabilities().await, first);
        codex.computer.clock.move_by(1);
        let second = codex.capabilities().await;
        assert_eq!(second.supports_model_override, Some(true));
        assert!(modes(&second).is_some());
        assert_eq!(second.effort_levels.unwrap().len(), 3);
    }
}

#[tokio::test(start_paused = true)]
async fn does_not_keep_an_answer_from_before_the_list_came() {
    let codex = codex();
    codex.says(|says| says.answers = false);
    let first = codex.capabilities().await;
    assert_eq!(first.effort_levels, Some(Vec::new()));
    codex.says(|says| says.answers = true);
    let run = codex.run().await;
    run.tell(ChildEvent::Stdout(b"{\"id\":1,\"result\":{}}\n".to_vec()));
    others_go_on().await;
    assert_eq!(codex.capabilities().await.effort_levels.unwrap().len(), 3);
}

/// Reading the list may take 20 seconds. The agent list does not wait that long.
#[tokio::test(start_paused = true)]
async fn offers_a_silent_codex_after_eight_seconds() {
    let silent = codex();
    silent.says(|says| says.answers = false);
    let offered = async {
        silent.capabilities().await;
    };
    assert_eq!(waited(offered).await, 8000);
}

/// An older Codex has no "Approve for me", so the adapter's own list of permissions counts.
#[tokio::test]
async fn offers_no_mode_the_help_does_not_list() {
    let codex = codex();
    codex.says(|says| {
        says.help = Some("  -m, --model <MODEL>\n          Model the agent should use\n".to_owned())
    });
    let found = codex.capabilities().await;
    assert_eq!(
        (modes(&found), found.supports_model_override),
        (None, Some(true))
    );
}

#[tokio::test]
async fn forgets_what_it_read_of_a_codex_that_was_replaced() {
    let codex = codex().detected().await;
    codex.capabilities().await;
    let auto = launch(json!({ "permissionMode": "auto" }));
    assert!(
        codex
            .adapter
            .build_command(&auto)
            .contains("--approve-for-me")
    );
    codex
        .computer
        .disk
        .put(CODEX, "MZ codex 2, which has no such flag");
    codex.says(|says| says.help = Some("Options:\n".to_owned()));
    let codex = codex.detected().await;
    let found = codex.capabilities().await;
    assert_eq!(
        (modes(&found), found.supports_model_override),
        (None, Some(false))
    );
    assert!(
        !codex
            .adapter
            .build_command(&auto)
            .contains("--approve-for-me")
    );
}

/// What a host with a Codex prints.
fn codex_of_a_host(request: &HostCommandRequest) -> HostCommandResult {
    match (request.file.as_str(), request.args[0].as_str()) {
        ("sh", _) => host_printed("/tmp/kangentic-codex-hooks-a1B2c3"),
        ("rm", _) => host_printed(""),
        (_, "--version") => host_printed("codex-cli 0.174.0"),
        (_, "app-server") => {
            let answers = [
                json!({ "id": 1, "result": {} }),
                json!({ "id": 2, "result": listing_for(&request.args) }),
            ];
            host_printed(&answers.map(|answer| format!("{answer}\n")).concat())
        }
        _ => host_printed(HELP),
    }
}

/// The place of a host, with the copy of its home on this computer.
fn place_here_of(host: &Host) -> CliPlace {
    let CliPlace::Ssh(windows) =
        target_with("ssh", "codex", Platform::Windows, &Default::default())
            .unwrap()
            .place()
            .clone()
    else {
        unreachable!()
    };
    CliPlace::Ssh(SshCliPlace {
        local_home: windows.local_home,
        ..place_on(host)
    })
}

/// Its own time limit is 15 seconds, and a start does not wait for it that long.
#[tokio::test(start_paused = true)]
async fn waits_eight_seconds_at_most_for_the_help_of_a_host() {
    let host = Host::that_answers(|request| {
        if request.args.iter().any(|argument| argument == "--help") {
            return Err(host_hangs());
        }
        Ok(codex_of_a_host(request))
    });
    let codex = codex();
    let place = place_here_of(&host);
    let start = codex.adapter.ensure_trust(WORKTREE, Some(&place));
    let bounded = async {
        // So that a start without a limit fails here and does not hang.
        tokio::time::timeout(Duration::from_secs(60), start)
            .await
            .ok();
    };
    assert_eq!(waited(bounded).await, 8000);
    let command = codex.adapter.build_command(&SpawnCommandOptions {
        cli_target: Some(CliTarget::new(place, "codex")),
        ..launch(with_events("session-1"))
    });
    assert!(
        command.contains("codex-wsl-hook.sh") && !command.contains("approvals_reviewer"),
        "{command}"
    );
}

/// A host's Codex is asked over the host's own connection.
#[tokio::test(start_paused = true)]
async fn asks_the_codex_of_a_host_at_the_start_of_a_session() {
    let host = Host::that_answers(|request| Ok(codex_of_a_host(request)));
    let codex = codex();
    let place = place_here_of(&host);
    codex.adapter.ensure_trust(WORKTREE, Some(&place)).await;
    assert_eq!((codex.asked(), codex.helps()), ((0, 0), 0));
    let options = SpawnCommandOptions {
        cli_target: Some(CliTarget::new(place.clone(), "codex")),
        ..launch(with_events("session-1"))
    };
    let command = codex.adapter.build_command(&options);
    assert!(
        command.contains("codex-wsl-hook.sh") && command.contains("approvals_reviewer"),
        "{command}"
    );
    assert_eq!(
        codex.adapter.take_spawn_hook_trust("session-1"),
        Some(SpawnHookTrust::Confirmed)
    );
    // What the host said does not answer for this computer.
    assert!(
        !codex
            .adapter
            .build_command(&launch(with_events("here")))
            .contains("hooks.")
    );
    let asked = host.asked().len();
    codex.adapter.ensure_trust(WORKTREE, Some(&place)).await;
    assert_eq!(host.asked().len(), asked + 1, "only its version");

    // A host that is gone leaves the start as it is.
    let gone = Host::that_answers(|_| Err(host_gone()));
    let codex = self::codex();
    codex
        .adapter
        .ensure_trust(WORKTREE, Some(&place_here_of(&gone)))
        .await;
    assert_eq!(gone.asked().len(), 1);
    codex.adapter.build_command(&options);
    assert_eq!(
        codex.adapter.take_spawn_hook_trust("session-1"),
        Some(SpawnHookTrust::Unread)
    );
}

/// `codex-adapter.test.ts`, "rollout found by session id".
#[test]
fn reads_the_rollout_the_id_names() {
    let codex = codex();
    let adapter = &codex.adapter;
    let call = json!({
        "timestamp": "2026-01-01T00:00:01.000Z", "type": "response_item",
        "payload": { "type": "function_call", "name": "exec_command", "arguments": "{}", "call_id": "c1" },
    });
    let message = json!({
        "timestamp": "2026-01-01T00:00:00.000Z", "type": "event_msg",
        "payload": { "type": "user_message", "message": "hello" },
    });
    let rollout =
        format!(r"C:\Users\dev\.codex\sessions\2025\12\20\rollout-2025-12-20T00-00-00-{ID}.jsonl");
    codex
        .computer
        .disk
        .put(&rollout, format!("{message}\n{call}\n"));
    let located = adapter.locate_session_history_file(ID, None);
    assert_eq!(located.as_deref(), Some(rollout.as_str()));
    let parsed = adapter.parse_transcript(ID, None);
    assert_eq!(parsed.source_path.as_deref(), Some(rollout.as_str()));
    assert!(!parsed.entries.is_empty());
    let window = CallWindow::default();
    assert!(
        adapter
            .transcript_tool_counts(Some(ID), window, None)
            .is_some()
    );
    let request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::Around,
        cursor: None,
        position: Some(1_000_000_000),
        until_position: None,
        max_bytes: 100_000,
        source_token: None,
        probe: false,
    };
    assert!(!matches!(
        adapter.read_transcript_page(ID, &request, None),
        TranscriptPageRead::Unavailable(_)
    ));

    let other = "0199aaaa-bbbb-7ccc-8ddd-eeeeffff0000";
    for id in [None, Some(""), Some(other)] {
        assert_eq!(adapter.transcript_usage(id, None), None);
        assert_eq!(adapter.transcript_tool_counts(id, window, None), None);
        assert_eq!(
            adapter.transcript_tool_result_tokens(id, window, None),
            None
        );
    }
    let missing = adapter.parse_transcript(other, None);
    assert!(missing.entries.is_empty() && missing.source_path.is_none());
    assert!(matches!(
        adapter.read_transcript_page(other, &request, None),
        TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::FileMissing)
    ));
}

/// `codex-adapter.test.ts`, "transcript stats - rollout found by session id".
#[test]
fn counts_what_the_rollout_the_id_names_holds() {
    let codex = codex();
    let line = |time: &str, kind: &str, payload: Value| {
        let line = json!({ "timestamp": format!("2026-10-20T{time}.000Z"), "type": kind, "payload": payload });
        format!("{line}\n")
    };
    let call = |id: &str, name: &str, time: &str| {
        let payload =
            json!({ "type": "function_call", "name": name, "arguments": "{}", "call_id": id });
        line(time, "response_item", payload)
    };
    let result = |id: &str, text: String, time: &str| {
        let payload = json!({ "type": "function_call_output", "call_id": id, "output": text });
        line(time, "response_item", payload)
    };
    let used = json!({
        "thread_id": ID, "session_id": ID, "response_id": "resp-1",
        "usage": { "input_tokens": 900, "output_tokens": 9 },
    });
    let rollout = [
        line("10:00:00", "session_meta", json!({ "id": ID })),
        call("call-1", "exec_command", "10:00:10"),
        result("call-1", "x".repeat(40), "10:00:11"),
        call("call-2", "apply_patch", "10:20:00"),
        call("call-3", "exec_command", "11:00:10"),
        result("call-3", "y".repeat(8), "11:00:11"),
        line("10:01:00", "token_usage_record", used),
    ];
    codex.computer.disk.put(
        &format!(r"C:\Users\dev\.codex\sessions\2026\10\20\rollout-2026-10-20T10-00-00-{ID}.jsonl"),
        rollout.concat(),
    );
    let adapter = &codex.adapter;
    let all = CallWindow::default();
    // From 10:00 to 10:30.
    let half_hour = CallWindow {
        since_ms: Some(1_792_490_400_000.0),
        until_ms: Some(1_792_492_200_000.0),
    };
    let counts = |window| {
        serde_json::to_value(adapter.transcript_tool_counts(Some(ID), window, None)).unwrap()
    };
    let once = |name: &str| json!({ "toolName": name, "callCount": 1, "totalDurationMs": 0, "interruptedCount": 0 });
    assert_eq!(
        counts(half_hour),
        json!({ "toolCallCount": 2, "toolBreakdown": [once("apply_patch"), once("Bash")] })
    );
    assert_eq!(counts(all)["toolCallCount"], json!(3));
    let usage = serde_json::to_value(adapter.transcript_usage(Some(ID), None)).unwrap();
    assert_eq!(usage, json!({ "inputTokens": 900, "outputTokens": 9 }));
    let tokens = |window| {
        Value::from(
            adapter
                .transcript_tool_result_tokens(Some(ID), window, None)
                .unwrap(),
        )
    };
    assert_eq!(tokens(all), json!({ "Bash": 12 }));
    let until = CallWindow {
        since_ms: None,
        ..half_hour
    };
    assert_eq!(tokens(until), json!({ "Bash": 10 }));
}

/// `answer-run-delivery.test.ts`: in the read-only sandbox, without the flag for approvals or a saved session.
#[tokio::test]
async fn answers_and_names_without_changing_anything() {
    let codex = codex();
    let printed = "Two tasks changed the renderer.";
    let answers = async {
        let run = codex.run().await;
        while run.messages().is_empty() {
            tokio::task::yield_now().await;
        }
        run.tell(ChildEvent::Stdout(printed.into()));
        run.exits(0);
    };
    let ask = codex.adapter.answer_from_context(
        "THE PROMPT",
        CODEX,
        r"C:\scratch",
        Some("some-model"),
        Some("low"),
    );
    let (answer, ()) = tokio::join!(ask, answers);
    assert_eq!(answer.unwrap(), printed);
    let run = codex.run().await;
    assert_eq!(
        run.args.join(" "),
        "exec --skip-git-repo-check --sandbox read-only --ephemeral --model some-model -c model_reasoning_effort=low"
    );
    assert_eq!(run.options.cwd.as_deref(), Some(r"C:\scratch"));
    assert_eq!(run.messages(), [json!("THE PROMPT")]);

    let codex = self::codex();
    let answers = async {
        let run = codex.run().await;
        while run.messages().is_empty() {
            tokio::task::yield_now().await;
        }
        run.tell(ChildEvent::Stdout("Fix the login".into()));
        run.exits(0);
    };
    let name = codex
        .adapter
        .summarize("log in fails", CODEX, r"C:\scratch", None, None);
    let (title, ()) = tokio::join!(name, answers);
    assert_eq!(title.unwrap(), "Fix the login");
    let run = codex.run().await;
    assert_eq!(
        run.args.join(" "),
        "exec --skip-git-repo-check --sandbox read-only --ephemeral"
    );
    let prompt = run.messages()[0].as_str().unwrap().to_owned();
    assert!(
        prompt.contains("log in fails") && prompt != "log in fails",
        "{prompt}"
    );
}

/// The reads that only hand on: each gives what its own reader gives.
#[test]
fn reads_the_agents_of_a_session_and_fills_a_template() {
    use crate::codex_conversations::{FIRST_AGENT, FIRST_LINES, SESSION_ID, SESSION_LINES};

    let codex = codex();
    let put = |time: &str, id: &str, text: &str| {
        let path = format!(
            r"C:\Users\dev\.codex\sessions\2026\12\07\rollout-2026-12-07T{time}-{id}.jsonl"
        );
        codex
            .computer
            .disk
            .put_at(&path, text, 1_796_644_800_000, 1);
    };
    put("02-56-51", SESSION_ID, SESSION_LINES);
    put("02-56-53", FIRST_AGENT, FIRST_LINES);
    let signature = codex.adapter.stat_subagent_transcripts(SESSION_ID, None);
    assert_eq!(
        signature.map(|signature| signature.file_count.get()),
        Some(1.0)
    );
    let usage = codex.adapter.parse_subagent_usage(SESSION_ID, None);
    assert!(usage.directory_present);
    assert_eq!(usage.turns.len(), 3);

    let variables = [("title".to_owned(), "Login".to_owned())]
        .into_iter()
        .collect();
    assert_eq!(
        CodexAdapter::interpolate_template("Fix {{title}}", &variables),
        "Fix Login"
    );
}

/// The rollouts of a host are not here. To say that a command was not sent would start a working session again.
#[test]
fn takes_a_command_for_sent_to_a_codex_of_a_host() {
    let codex = codex();
    let mut context = json!({
        "type": "command-injection", "text": "review it", "agentSessionId": ID, "cwd": "/home/dev/shop",
        "sentAt": 0, "mode": "submitted", "cliTarget": stored("ssh"),
    });
    let asked = |context: &Value| {
        let context = serde_json::from_value(context.clone()).unwrap();
        codex.adapter.is_command_submitted(&context)
    };
    assert!(asked(&context));
    context.as_object_mut().unwrap().remove("cliTarget");
    assert!(!asked(&context));
}

/// `identify` of the account support reads the home it is given.
#[tokio::test]
async fn says_who_is_signed_in_to_the_home_of_an_account() {
    let codex = codex();
    codex.computer.disk.put(
        r"C:\accounts\2\auth.json",
        r#"{"OPENAI_API_KEY":"sk-made-up"}"#,
    );
    let support = accounts_on(&codex).support();
    let identity = (support.identify)(CODEX, Some(r"C:\accounts\2")).await;
    assert!(identity.is_ok_and(|identity| identity.signed_in));
}

/// Output that ends with no end of the program is no answer. The wait runs out.
#[tokio::test(start_paused = true)]
async fn takes_a_login_status_that_went_quiet_for_no_answer() {
    let codex = codex();
    let end = async {
        codex.run().await.hangs_up();
    };
    let (identity, ()) = tokio::join!(accounts_on(&codex).identify(CODEX, None), end);
    let Err(IdentifyError::NoAnswer(error)) = identity else {
        unreachable!("an answer")
    };
    assert_eq!(
        error.run_failure.map(|failure| failure.kind),
        Some(ExecFailureKind::Timeout)
    );
}
