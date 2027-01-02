//! Claude's real adapter behind the bridge, on a computer with an empty home folder, no variables and no programs. What
//! the adapter itself answers is tested against the original in its own crate. Here it is that each question reaches it.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_bridge::claude::ClaudeRuntime;
use kangentic_agent_bridge::runtime::AgentRuntime;
use kangentic_agent_bridge::{BridgedAgents, agents_of_host};
use kangentic_agent_claude::claude::accounts::ClaudeAccounts;
use kangentic_agent_claude::claude::launch::browser_servers::ClaudeBrowserServers;
use kangentic_agent_claude::claude::launch::claude_json_lock::ClaudeJsonLock;
use kangentic_agent_claude::claude::launch::cli_run::ClaudeCli;
use kangentic_agent_claude::claude::launch::safe_mode::ClaudeCliVersions;
use kangentic_agent_claude::claude::transcript::transcript_locator::ClaudeTranscriptLocator;
use kangentic_agent_claude_sessions::claude::ClaudeServices;
use kangentic_agent_claude_sessions::claude::model_picker_probe::ProbeTimings;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentInfo, DetectOptions, DetectionServices,
};
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTargets, ReadEnvironment, WslShellSpec, WslTags,
};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::{Files as _, SystemFiles};
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions as ProcessOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_core::adapter::claude::ClaudeAgent;
use kangentic_agent_core::adapter::warp::WarpAgent;
use kangentic_agent_core::adapter::{self as adapter, AgentAdapter, AgentFacts, Asked};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_gemini::Machine as HostMachine;
use kangentic_agent_launch::conversation::TranscriptTailCache;
use kangentic_agent_warp::WarpAdapter;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_ipc_handlers::command_terminals::TerminalAgent as _;
use kangentic_ipc_task_lifecycle::app::{Agents, ServiceAgent as _};
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::readers::session_history_reader::{HistoryLookup, HistoryRead};
use kangentic_pty_sessions::agent::{BackgroundMove, Conversation, SessionAgent};
use kangentic_shared_types::{
    AgentCapabilities, Number, PermissionMode, RemoteResumeSeed, StoredCliTarget,
};
use kangentic_transition_engine::agent::{Agent as _, ResumePromptDelivery};
use kangentic_transition_engine::transition_engine::{LaunchAgent as _, SpawnCommandOptions};
use serde_json::{Value, json};
use tempfile::TempDir;

struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _args: &[String], _options: &ProcessOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

struct NoTags;

impl WslTags for NoTags {
    fn list_in_wsl_env(
        &self,
        environment: Environment,
        _: &[String],
        _: Option<&str>,
    ) -> Environment {
        environment
    }

    fn parse_wsl_shell_spec(&self, _shell: &str) -> Option<WslShellSpec> {
        None
    }

    fn parse_default_distro(&self, _output: &str) -> Option<String> {
        None
    }
}

struct Computer {
    agents: BridgedAgents,
    folder: TempDir,
}

impl Computer {
    /// It has Claude, and Warp with no `runtime`.
    fn new() -> Self {
        Self::with(|claude| Arc::new(claude))
    }

    /// With another agent around Claude's.
    fn with(wrapped: impl FnOnce(ClaudeAgent) -> Arc<dyn AgentAdapter>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let made = |name: &str| {
            let path = folder.path().join(name);
            std::fs::create_dir(&path).unwrap();
            path.display().to_string()
        };
        let (home, temp) = (made("home"), made("temp"));
        let platform = Platform::current();
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let environment: ReadEnvironment = Arc::new(Environment::default);
        let off_main = Arc::new(OffMain::new(Arc::new(NoProcesses), platform, None));
        let distros = Arc::new(WslDistros::new(
            Arc::new(|_, _| unreachable!("a test asked a distro")),
            clock.clone(),
        ));
        let targets = CliTargets::new(
            off_main.clone(),
            distros.clone(),
            Arc::new(NoTags),
            platform,
        );
        let targets = Arc::new(targets.with_environment(environment.clone()));
        let files = Arc::new(SystemFiles);
        let mut detection = DetectionServices::new(
            files.clone(),
            off_main.clone(),
            distros,
            targets.clone(),
            clock.clone(),
            platform,
        );
        detection.environment = environment.clone();
        detection.look_up = Arc::new(|_| Box::pin(async { Vec::new() }));
        let detection = Arc::new(detection);
        let runs = CliRuns::new(off_main.clone(), targets.clone(), files.clone(), platform);
        let machine = kangentic_agent_claude::Machine {
            disk: files.clone(),
            clock,
            platform,
            zone: TimeZone::UTC,
            home: home.clone(),
            temp_directory: temp,
            environment: environment.clone(),
        };
        let cli = Arc::new(ClaudeCli::new(off_main, targets, platform, environment));
        let versions = Arc::new(ClaudeCliVersions::default());
        let lock = ClaudeJsonLock::new(machine.clone());
        let accounts = ClaudeAccounts::new(
            machine.clone(),
            cli.clone(),
            versions.clone(),
            lock.clone(),
            Arc::new(|path: &str| SystemFiles.read_text(path)),
            Arc::new(|from: &str, to: &str| SystemFiles.rename(from, to)),
        );
        let claude = ClaudeAgent::new(ClaudeServices {
            detection: detection.clone(),
            runs: Arc::new(runs),
            cli,
            versions,
            lock,
            accounts: Arc::new(accounts),
            browser_servers: Arc::new(ClaudeBrowserServers::new(machine.clone())),
            locator: ClaudeTranscriptLocator::new(machine.clone()),
            tails: Arc::new(TranscriptTailCache::default()),
            private_files: files,
            hook: AgentHook::new("C:/app/agent-hook.exe", platform),
            config_path: platform.join(&[&home, "config.json"]),
            last_scan_path: None,
            names_task_session: |_| false,
            start_run_relay: Arc::new(|_, _| Box::new(())),
            open_pty_here: Arc::new(|_, _, _| unreachable!("a test opened a terminal")),
            probe_timings: ProbeTimings::default(),
            machine: machine.clone(),
        });
        let runtime: Rc<dyn AgentRuntime> = Rc::new(ClaudeRuntime::new(
            Arc::clone(claude.adapter()),
            machine.clone(),
        ));
        let mut registry = AgentRegistry::default();
        registry.register(wrapped(claude));
        registry.register(Arc::new(WarpAgent::new(WarpAdapter::new(
            machine, detection,
        ))));
        let agents = BridgedAgents::new(&registry, |name| {
            (name == "claude").then(|| Rc::clone(&runtime))
        });
        Self { agents, folder }
    }

    fn made(&self, name: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn options(&self, session: &str) -> SpawnCommandOptions {
        let session_folder = self
            .made("project")
            .join(".kangentic/sessions")
            .join(session);
        std::fs::create_dir_all(&session_folder).unwrap();
        let text = |path: PathBuf| path.display().to_string();
        SpawnCommandOptions {
            agent_path: "/bin/claude".to_owned(),
            task_id: "task-1".to_owned(),
            prompt: Some("Fix the login".to_owned()),
            cwd: text(self.made("project")),
            permission_mode: PermissionMode::Plan.into(),
            project_root: None,
            session_id: Some(session.to_owned()),
            resume: false,
            non_interactive: false,
            status_output_path: text(session_folder.join("status.json")),
            events_output_path: text(session_folder.join("events.jsonl")),
            shell: "bash".to_owned(),
            mcp_server_enabled: None,
            browser_automation_enabled: None,
            mcp_server_url: None,
            mcp_server_token: None,
            model: Some("opus".to_owned()),
            effort: None,
            execution_target: None,
            launch_options: None,
            task_process_tag: "tag-1".to_owned(),
            pty_session_id: "pty-1".to_owned(),
            bypass_available: false,
            keep_session_permission_mode: false,
            cli_target: None,
            account: None,
            session_start_context: None,
        }
    }

    fn settings_of(&self, session: &str) -> String {
        let folder = self
            .made("project")
            .join(".kangentic/sessions")
            .join(session);
        std::fs::read_to_string(folder.join("settings.json")).unwrap()
    }
}

#[test]
fn an_agent_whose_output_nothing_reads_cannot_be_started() {
    let agents = Computer::new().agents;
    assert_eq!(agents.names(), ["claude"]);
    assert!(agents.find("warp").is_none());
    let home = Computer::new().folder.path().display().to_string();
    let of_host = agents_of_host(HostMachine::system(home));
    let claude = of_host("claude").unwrap();
    assert!(claude.detects_first_output("\x1b[?25l") && !claude.detects_first_output("$ "));
    assert!(claude.history_view().is_some());
}

#[test]
fn a_start_hands_its_options_to_the_adapter() {
    let computer = Computer::new();
    let claude = computer.agents.find("claude").unwrap();
    assert_eq!(
        claude.resume_prompt_delivery(),
        ResumePromptDelivery::CommandLine
    );
    assert!(claude.supports_caller_session_id() && claude.resumes_by_id());
    assert!(claude.has_tools_on_first_turn());

    let command = claude.build_command(&computer.options("one")).unwrap();
    for part in [
        "/bin/claude",
        "--session-id",
        "one",
        "--model",
        "opus",
        "plan",
        "Fix the login",
    ] {
        assert!(command.contains(part), "{part} is not in {command}");
    }
    let mut resume = computer.options("two");
    (resume.resume, resume.prompt) = (true, None);
    let command = claude.build_command(&resume).unwrap();
    assert!(
        command.contains("--resume") && !command.contains("--session-id"),
        "{command}"
    );

    // Only a Command Terminal's hooks keep what the user typed.
    claude
        .build_terminal_command(&computer.options("three"))
        .unwrap();
    let (task, terminal) = (computer.settings_of("one"), computer.settings_of("three"));
    assert_ne!(task.replace("one", "three"), terminal);
    let options = computer.options("four");
    let mut settings = Vec::new();
    for _ in 0..2 {
        claude.build_command(&options).unwrap();
        settings.push(computer.settings_of("four"));
    }
    claude.build_terminal_command(&options).unwrap();
    assert_eq!(settings[0], settings[1]);
    assert_ne!(settings[1], computer.settings_of("four"));
}

#[test]
fn the_session_manager_gets_the_agent_of_the_start() {
    let computer = Computer::new();
    let claude = computer.agents.find("claude").unwrap();
    let session: Rc<dyn SessionAgent> = computer.agents.as_session_agent()(claude.parser());
    assert_eq!(session.name().as_deref(), Some("claude"));
    assert!(session.paste_queues_mid_turn() && session.reports_agent_start());
    assert!(!session.pause_loses_conversation());
    assert_eq!(session.prompt_end_keys(), "\x05");
    assert!(session.usage_reader().is_none());

    let status = session.status_file().unwrap();
    let event = status.parse_event(r#"{"ts":1,"type":"idle"}"#).unwrap();
    assert_eq!(json!(event)["type"], "idle");
    assert!(status.parse_event("{").unwrap().is_none());
}

/// Claude as an agent whose session needs more on a host than the usual files.
struct NeedsMore(ClaudeAgent);

impl AgentAdapter for NeedsMore {
    fn facts(&self) -> &AgentFacts {
        self.0.facts()
    }

    fn detect(&self, override_path: Option<&str>, options: DetectOptions) -> Asked<Arc<AgentInfo>> {
        self.0.detect(override_path, options)
    }

    fn invalidate_detection_cache(&self) {
        self.0.invalidate_detection_cache();
    }

    fn discover_capabilities(&self, cli_path: &str, refresh: bool) -> Asked<AgentCapabilities> {
        self.0.discover_capabilities(cli_path, refresh)
    }

    fn ensure_trust(&self, directory: &str, place: Option<&CliPlace>) -> Asked<()> {
        self.0.ensure_trust(directory, place)
    }

    fn build_command(&self, options: &adapter::SpawnCommandOptions) -> Result<String, Caught> {
        self.0.build_command(options)
    }

    fn detect_first_output(&self, data: &str) -> bool {
        self.0.detect_first_output(data)
    }

    fn locate_session_history_file(&self, of: adapter::Conversation) -> Asked<Option<String>> {
        self.0.locate_session_history_file(of)
    }

    fn remote_session_files(&self) -> &'static [&'static str] {
        &["more/settings.json"]
    }

    fn remote_resume_seed(
        &self,
        agent_session_id: &str,
        cli_target: &StoredCliTarget,
        session_directory: &str,
    ) -> Option<RemoteResumeSeed> {
        let StoredCliTarget::StoredSshCliTarget(host) = cli_target else {
            return None;
        };
        Some(RemoteResumeSeed {
            source: format!("{}/{agent_session_id}", host.host_id),
            target: session_directory.to_owned(),
        })
    }
}

/// Without this an agent on a host has no hooks and no tools, and a resumed one starts empty.
#[test]
fn the_session_manager_hears_what_the_agent_needs_on_a_host() {
    let session_of = |computer: &Computer| -> Rc<dyn SessionAgent> {
        let claude = computer.agents.find("claude").unwrap();
        computer.agents.as_session_agent()(claude.parser())
    };
    let host = json!({
        "kind": "ssh", "hostId": "lab", "home": "/home/dev", "shellName": "bash", "localHome": "", "roots": [],
    });
    let host: StoredCliTarget = serde_json::from_value(host).unwrap();

    let usual = session_of(&Computer::new());
    assert!(usual.remote_session_files().is_empty());
    assert_eq!(usual.remote_resume_seed("one", &host, "/session"), None);

    let more = session_of(&Computer::with(|claude| Arc::new(NeedsMore(claude))));
    assert_eq!(more.remote_session_files(), ["more/settings.json"]);
    let seed = more.remote_resume_seed("one", &host, "/session").unwrap();
    assert_eq!((&*seed.source, &*seed.target), ("lab/one", "/session"));
}

/// The folder of a conversation, as Claude names it.
fn conversation_folder(home: &Path, cwd: &str) -> PathBuf {
    let slug: String = cwd
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() {
                letter
            } else {
                '-'
            }
        })
        .collect();
    home.join(".claude").join("projects").join(slug)
}

#[tokio::test]
async fn a_conversation_that_shows_no_status_line_still_tells_its_usage() {
    let computer = Computer::new();
    let cwd = computer.made("project").display().to_string();
    let folder = conversation_folder(&computer.made("home"), &cwd);
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("one.jsonl");
    let answer = json!({
        "type": "assistant",
        "message": { "model": "a-model", "usage": { "input_tokens": 7, "output_tokens": 2 } },
    });
    std::fs::write(&file, format!("{answer}\n")).unwrap();

    let claude = computer.agents.find("claude").unwrap();
    let history = claude.parser().session_history().unwrap();
    let lookup = HistoryLookup {
        agent_session_id: "one".to_owned(),
        cwd,
        cli_target: None,
    };
    let found = history.locate(lookup).await.unwrap().unwrap();
    assert_eq!(Path::new(&found), file);
    let text = std::fs::read_to_string(&found).unwrap();
    let mut parse = history.parser(true);
    let usage = parse(&text, HistoryRead::Full).unwrap().usage.unwrap();
    assert_eq!(usage.model.unwrap().id, "a-model");
    let window = usage.context_window.unwrap();
    assert_eq!(window.used_tokens.unwrap().get(), 7.0);
    assert!(window.context_window_size.is_none() && usage.cost.is_none());
}

/// A parser that no agent of the registry has.
struct Stranger;

impl AgentParser for Stranger {
    fn name(&self) -> Option<String> {
        Some("stranger".to_owned())
    }
}

#[test]
fn a_parser_of_no_agent_keeps_its_name_and_reads_nothing_more() {
    let session = Computer::new().agents.as_session_agent()(Rc::new(Stranger));
    assert_eq!(session.name().as_deref(), Some("stranger"));
    assert!(!session.paste_queues_mid_turn() && !session.reports_agent_start());
}

/// Claude names its conversations by the id of the start, so nothing in a hook may change it. Only it moves one to the
/// background and says so.
#[test]
fn the_telemetry_is_told_how_claude_names_a_conversation() {
    let claude = Computer::new().agents.find("claude").unwrap();
    let told = claude.parser().session_parser().unwrap();
    assert_eq!(told.session_id_from_hook(r#"{"session_id":"other"}"#), None);
    assert!(told.confirms_background_moves() && told.reads_session_start_hooks());
}

/// A conversation in the home of another account, where only the path that Claude named leads.
fn named_elsewhere(computer: &Computer, lines: &[Value]) -> String {
    let folder = computer
        .made("account")
        .join("projects")
        .join("another-folder");
    std::fs::create_dir_all(&folder).unwrap();
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let file = folder.join("old.jsonl");
    std::fs::write(&file, text).unwrap();
    file.display().to_string()
}

fn conversation(path: &str) -> Conversation<'_> {
    Conversation {
        cwd: "/work/app",
        agent_session_id: "old",
        cli_target: None,
        transcript_path: Some(path),
    }
}

/// A copy of a conversation has the same start and no word of a move. A session that follows a copy loses its own.
#[tokio::test]
async fn a_conversation_moved_only_when_its_own_file_says_so() {
    let computer = Computer::new();
    let line = json!({ "type": "continued-in", "continuedInSessionId": "new" });
    let path = named_elsewhere(&computer, &[line]);
    let claude = computer.agents.find("claude").unwrap();
    let is_moved = |from: &str, to: &str, path: Option<&str>| {
        let moved = claude
            .session_side()
            .confirm_background_move(BackgroundMove {
                cwd: "/work/app".to_owned(),
                from_agent_session_id: from.to_owned(),
                to_agent_session_id: to.to_owned(),
                cli_target: None,
                transcript_path: path.map(str::to_owned),
            });
        moved.unwrap()
    };
    assert!(is_moved("old", "new", Some(&path)).await);
    assert!(!is_moved("old", "copy", Some(&path)).await);
    assert!(!is_moved("new", "old", Some(&path)).await);
    assert!(!is_moved("old", "new", None).await);
}

#[test]
fn a_shell_in_the_background_is_found_by_its_folder_and_its_id() {
    let computer = Computer::new();
    let tasks = computer
        .made("temp")
        .join("claude")
        .join("-work-app")
        .join("a-conversation")
        .join("tasks");
    std::fs::create_dir_all(&tasks).unwrap();
    let file = tasks.join("shell-1.output");
    std::fs::write(&file, "ready").unwrap();
    let claude = computer.agents.find("claude").unwrap();
    let look = |cwd: &str, shell: &str| {
        let session = claude.session_side();
        session.background_shell_output_file(cwd, shell, None, None)
    };
    assert_eq!(look("/work/app", "shell-1"), Some(file));
    assert_eq!(look("/work/app", "shell-2"), None);
    assert_eq!(look("/work/other", "shell-1"), None);
    // A newer Claude says where the file is.
    let told = computer.made("elsewhere").join("tasks");
    let told = told.join("shell-1.output").display().to_string();
    let session = claude.session_side();
    let found = session.background_shell_output_file("/work/app", "shell-1", None, Some(&told));
    assert_eq!(found, Some(PathBuf::from(told)));
}

#[test]
fn a_shell_has_ended_when_the_conversation_says_so() {
    let computer = Computer::new();
    let told = |shell: &str, status: &str| {
        let words = format!(
            "<task-notification><task-id>{shell}</task-id><status>{status}</status>\
             </task-notification>"
        );
        json!({ "type": "user", "message": { "content": words } })
    };
    let lines = [
        told("shell-1", "completed"),
        told("shell-2", "running"),
        told("shell-3", "killed"),
    ];
    let path = named_elsewhere(&computer, &lines);
    let claude = computer.agents.find("claude").unwrap();
    let asked = ["shell-1", "shell-2"].map(str::to_owned);
    let ended = claude
        .session_side()
        .terminated_shells(conversation(&path), &asked);
    // The third was not asked about.
    assert_eq!(ended, ["shell-1"]);
}

/// Claude runs no hook when the user refuses a tool, so its card would wait for an answer for ever.
#[test]
fn a_refused_tool_is_found_in_the_conversation() {
    let computer = Computer::new();
    let result = |tool: &str, is_error: bool| {
        json!({
            "type": "user",
            "timestamp": "1970-01-01T00:00:05.000Z",
            "message": { "content": [
                { "type": "tool_result", "tool_use_id": tool, "is_error": is_error },
            ] },
        })
    };
    let lines = [
        result("tool-1", true),
        result("tool-2", false),
        result("tool-3", true),
    ];
    let path = named_elsewhere(&computer, &lines);
    let claude = computer.agents.find("claude").unwrap();
    let refused = |since_ms: f64| {
        let asked = ["tool-1", "tool-2"];
        let session = claude.session_side();
        session.rejected_prompt_tools(conversation(&path), &asked, Number::new(since_ms))
    };
    assert_eq!(refused(5_000.0), ["tool-1"]);
    // An answer from before the question belongs to another one.
    assert_eq!(refused(5_001.0), [""; 0]);
}
