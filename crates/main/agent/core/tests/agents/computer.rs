//! Every agent's real adapter, on a computer with an empty home folder, no variables and no programs. Nothing of
//! the person who runs the tests can be reached from here, and starting a program fails the test.

use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_aider::AiderServices;
use kangentic_agent_antigravity::spawn as antigravity_qwen;
use kangentic_agent_claude::claude::accounts::ClaudeAccounts;
use kangentic_agent_claude::claude::browser_servers::ClaudeBrowserServers;
use kangentic_agent_claude::claude::claude_json_lock::ClaudeJsonLock;
use kangentic_agent_claude::claude::cli_run::ClaudeCli;
use kangentic_agent_claude::claude::safe_mode::ClaudeCliVersions;
use kangentic_agent_claude::claude::transcript_locator::ClaudeTranscriptLocator;
use kangentic_agent_claude_sessions::claude::ClaudeServices;
use kangentic_agent_claude_sessions::claude::model_picker_probe::ProbeTimings;
use kangentic_agent_codex::{self as codex_aider, codex::CodexServices};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::agent_detector::DetectionServices;
use kangentic_agent_common::agent::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::agent::cli_print::CliRuns;
use kangentic_agent_common::agent::cli_target::{
    CliTargets, ReadEnvironment, WslShellSpec, WslTags,
};
use kangentic_agent_common::agent::hook_utils::AgentHook;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::{Files as _, SystemFiles};
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions as ProcessOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_copilot as copilot_kimi_cursor;
use kangentic_agent_core::adapter::aider::AiderAgent;
use kangentic_agent_core::adapter::antigravity::AntigravityAgent;
use kangentic_agent_core::adapter::claude::ClaudeAgent;
use kangentic_agent_core::adapter::codex::CodexAgent;
use kangentic_agent_core::adapter::copilot::CopilotAgent;
use kangentic_agent_core::adapter::cursor::CursorAgent;
use kangentic_agent_core::adapter::droid::DroidAgent;
use kangentic_agent_core::adapter::gemini::GeminiAgent;
use kangentic_agent_core::adapter::goose::GooseAgent;
use kangentic_agent_core::adapter::grok::GrokAgent;
use kangentic_agent_core::adapter::kilo::KiloAgent;
use kangentic_agent_core::adapter::kimi::KimiAgent;
use kangentic_agent_core::adapter::ollama::OllamaAgent;
use kangentic_agent_core::adapter::opencode::OpenCodeAgent;
use kangentic_agent_core::adapter::qwen::QwenAgent;
use kangentic_agent_core::adapter::warp::WarpAgent;
use kangentic_agent_core::registry::{AgentRegistry, BuiltInAgents};
use kangentic_agent_droid::DroidAdapter;
use kangentic_agent_launch::conversation::TranscriptTailCache;
use kangentic_agent_ollama::OllamaAdapter;
use kangentic_agent_opencode::spawn as opencode_goose;
use kangentic_agent_opencode::store::{StoreAccess, SystemDatabases, untimed};
use kangentic_agent_warp::WarpAdapter;
use kangentic_boards_shared::outside::SystemHttp;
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

pub struct Computer {
    pub agents: AgentRegistry,
    /// Holds the home folder and the temporary one, which are deleted with it.
    folder: TempDir,
}

impl Computer {
    pub fn new() -> Self {
        Self::on(Platform::current())
    }

    /// Its adapters write commands for this system.
    pub fn on(platform: Platform) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().join("home");
        let temp = folder.path().join("temp");
        for made in [&home, &temp] {
            std::fs::create_dir(made).expect("a folder");
        }
        let agents = agents(&home.to_string_lossy(), &temp.to_string_lossy(), platform);
        Self { agents, folder }
    }

    /// The value with `/home/dev` in place of the home folder.
    pub fn without_home(&self, value: &Value) -> Value {
        let home = json!(self.folder.path().join("home")).to_string();
        let text = value
            .to_string()
            .replace(home.trim_matches('"'), "/home/dev");
        serde_json::from_str(&text).expect("the same value")
    }
}

fn agents(home: &str, temp: &str, platform: Platform) -> AgentRegistry {
    let (home, temp) = (home.to_owned(), temp.to_owned());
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
    let mut detection = DetectionServices::new(
        Arc::new(SystemFiles),
        off_main.clone(),
        distros,
        targets.clone(),
        clock.clone(),
        platform,
    );
    detection.environment = environment.clone();
    detection.look_up = Arc::new(|_| Box::pin(async { Vec::new() }));
    let detection = Arc::new(detection);
    let runs = CliRuns::new(
        off_main.clone(),
        targets.clone(),
        Arc::new(SystemFiles),
        platform,
    );
    let runs = Arc::new(runs);
    let answers =
        AnswerDirectories::new(Arc::new(SystemFiles), clock.clone(), platform, None, &temp);
    let answers = Arc::new(answers);
    let tails = Arc::new(TranscriptTailCache::default());
    let hook = AgentHook::new("C:/app/agent-hook.exe", platform);

    let claude_machine = kangentic_agent_claude::Machine {
        disk: Arc::new(SystemFiles),
        clock: clock.clone(),
        platform,
        zone: TimeZone::UTC,
        home: home.clone(),
        temp_directory: temp.clone(),
        environment: environment.clone(),
    };
    let codex_machine = codex_aider::Machine {
        disk: Arc::new(SystemFiles),
        clock: clock.clone(),
        platform,
        zone: TimeZone::UTC,
        home: home.clone(),
        temp: temp.clone(),
        environment: environment.clone(),
    };
    let services = copilot_kimi_cursor::AgentServices {
        machine: copilot_kimi_cursor::Machine {
            disk: Arc::new(SystemFiles),
            file_times: Arc::new(SystemFiles),
            clock,
            platform,
            environment: environment.clone(),
            home: home.clone(),
            time_zone: TimeZone::UTC,
        },
        detection: detection.clone(),
        runs: runs.clone(),
        answers: answers.clone(),
        start_run_relay: Arc::new(|_, _| Box::new(())),
        hook: hook.clone(),
        limits: copilot_kimi_cursor::Limits {
            hook_detail_cap: 2_000,
            session_id_capture_ceiling_ms: 300_000,
            parse_window_bytes: 16 * 1024 * 1024,
        },
        names_task_session: |_| false,
    };
    let stored = opencode_goose::AdapterServices {
        disk: Arc::new(SystemFiles),
        store: StoreAccess {
            files: Arc::new(SystemFiles),
            databases: Arc::new(SystemDatabases),
            time_sync_work: untimed(),
        },
        detection: detection.clone(),
        targets: targets.clone(),
        runs: runs.clone(),
        answers,
        http: Arc::new(SystemHttp::new().expect("a client")),
        hook: hook.clone(),
        start_hook_inbox: Arc::new(|_, _| Box::new(())),
        plugins: opencode_goose::PluginFolders::default(),
        platform,
        environment: environment.clone(),
        home: home.clone(),
    };
    let google = antigravity_qwen::AdapterServices {
        disk: Arc::new(SystemFiles),
        detection: detection.clone(),
        targets: targets.clone(),
        runs: runs.clone(),
        hook: hook.clone(),
        open_pty: Arc::new(|_, _, _| unreachable!("a test opened a terminal")),
        birth_time: Arc::new(|_| None),
        platform,
        environment: environment.clone(),
        home: home.clone(),
        temp_directory: temp.clone(),
        names_task_session: Arc::new(|_| false),
        identify_rejected_home_settings: Arc::new(|_, _| None),
    };
    let config_path = platform.join(&[&home, "config.json"]);
    let droid = DroidAdapter::new(
        claude_machine.clone(),
        detection.clone(),
        runs.clone(),
        hook.clone(),
        config_path.clone(),
    );

    let cli = ClaudeCli::new(off_main, targets, platform, environment);
    let (cli, versions) = (Arc::new(cli), Arc::new(ClaudeCliVersions::default()));
    let lock = ClaudeJsonLock::new(claude_machine.clone());
    let accounts = ClaudeAccounts::new(
        claude_machine.clone(),
        cli.clone(),
        versions.clone(),
        lock.clone(),
        Arc::new(|path: &str| SystemFiles.read_text(path)),
        Arc::new(|from: &str, to: &str| SystemFiles.rename(from, to)),
    );
    let claude = ClaudeServices {
        detection: detection.clone(),
        runs: runs.clone(),
        cli,
        versions,
        lock,
        accounts: Arc::new(accounts),
        browser_servers: Arc::new(ClaudeBrowserServers::new(claude_machine.clone())),
        locator: ClaudeTranscriptLocator::new(claude_machine.clone()),
        tails: tails.clone(),
        private_files: Arc::new(SystemFiles),
        hook: hook.clone(),
        config_path,
        last_scan_path: None,
        names_task_session: |_| false,
        start_run_relay: Arc::new(|_, _| Box::new(())),
        open_pty_here: Arc::new(|_, _, _| unreachable!("a test opened a terminal")),
        probe_timings: ProbeTimings::default(),
        machine: claude_machine.clone(),
    };

    BuiltInAgents {
        claude: Arc::new(ClaudeAgent::new(claude)),
        codex: Arc::new(CodexAgent::new(CodexServices {
            machine: codex_machine.clone(),
            detection: detection.clone(),
            runs: runs.clone(),
            hook: hook.clone(),
            tails: tails.clone(),
        })),
        gemini: Arc::new(GeminiAgent::new(services.clone())),
        aider: Arc::new(AiderAgent::new(AiderServices {
            machine: codex_machine,
            detection: detection.clone(),
            runs: runs.clone(),
            hook,
            tails,
        })),
        cursor: Arc::new(CursorAgent::new(services.clone())),
        warp: Arc::new(WarpAgent::new(WarpAdapter::new(
            claude_machine,
            detection.clone(),
        ))),
        copilot: Arc::new(CopilotAgent::new(services.clone())),
        opencode: Arc::new(OpenCodeAgent::new(stored.clone())),
        qwen: Arc::new(QwenAgent::new(google.clone())),
        kimi: Arc::new(KimiAgent::new(services.clone())),
        droid: Arc::new(DroidAgent::new(droid)),
        ollama: Arc::new(OllamaAgent::new(OllamaAdapter::new(detection, runs, &home))),
        grok: Arc::new(GrokAgent::new(services)),
        antigravity: Arc::new(AntigravityAgent::new(google)),
        goose: Arc::new(GooseAgent::new(stored.clone())),
        kilo: Arc::new(KiloAgent::new(stored)),
    }
    .into()
}
