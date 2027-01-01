//! Every agent's real adapter, on a computer with an empty home folder, no variables and no programs. Nothing of
//! the person who runs the tests can be reached from here, and starting a program fails the test. One that is made with
//! `with_programs` has programs that a function plays.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use jiff::tz::TimeZone;
use kangentic_agent_aider::AiderServices;
use kangentic_agent_antigravity::spawn as antigravity_qwen;
use kangentic_agent_claude::claude::accounts::ClaudeAccounts;
use kangentic_agent_claude::claude::launch::browser_servers::ClaudeBrowserServers;
use kangentic_agent_claude::claude::launch::claude_json_lock::ClaudeJsonLock;
use kangentic_agent_claude::claude::launch::cli_run::ClaudeCli;
use kangentic_agent_claude::claude::launch::safe_mode::ClaudeCliVersions;
use kangentic_agent_claude::claude::transcript::transcript_locator::ClaudeTranscriptLocator;
use kangentic_agent_claude_sessions::claude::ClaudeServices;
use kangentic_agent_claude_sessions::claude::model_picker_probe::ProbeTimings;
use kangentic_agent_codex::{self as codex_aider, codex::CodexServices};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectionServices;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::cli::cli_target::{
    CliTargets, ReadEnvironment, WslShellSpec, WslTags,
};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::{Files as _, SystemFiles};
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ExitStatus, Processes, Signal, SignalError, SignalTarget,
    SpawnOptions as ProcessOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecOutput, HostExecRequest,
};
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
use kangentic_agent_core::transcripts::on_hosts::{
    AgentsWithTranscripts, HostTranscripts, host_transcripts,
};
use kangentic_agent_droid::DroidAdapter;
use kangentic_agent_launch::conversation::TranscriptTailCache;
use kangentic_agent_ollama::OllamaAdapter;
use kangentic_agent_opencode::spawn as opencode_goose;
use kangentic_agent_opencode::store::{StoreAccess, SystemDatabases, untimed};
use kangentic_agent_warp::WarpAdapter;
use kangentic_boards_shared::outside::SystemHttp;
use serde_json::{Value, json};
use tempfile::TempDir;

/// A program an adapter started, or would have.
pub struct Run {
    /// The program and its arguments.
    pub line: String,
    pub cwd: Option<String>,
    /// What it was given to read: its files, and what was typed into it.
    read: Mutex<String>,
    status: ExitStatus,
}

impl Run {
    pub fn read(&self) -> String {
        let read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        read.clone()
    }
}

impl ChildHandle for Run {
    fn pid(&self) -> Option<u32> {
        Some(4321)
    }

    fn exit_status(&self) -> ExitStatus {
        self.status.clone()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        read.push_str(&String::from_utf8_lossy(chunk));
    }

    fn end_stdin(&self) {}

    fn kill(&self, _signal: Signal) -> bool {
        true
    }
}

type Runs = Arc<Mutex<Vec<Arc<Run>>>>;

fn note(runs: &Runs, run: Arc<Run>) {
    let mut runs = runs.lock().unwrap_or_else(PoisonError::into_inner);
    runs.push(run);
}

/// Starts nothing. The function answers for each program, and without one a start fails the test.
struct Played {
    programs: Option<Arc<Programs>>,
    runs: Runs,
}

impl Processes for Played {
    fn spawn(&self, command: &str, args: &[String], options: &ProcessOptions) -> Child {
        let Some(programs) = &self.programs else {
            unreachable!("a test started {command}")
        };
        let line = format!("{command} {}", args.join(" "));
        let (code, printed) = match programs(&line) {
            Ok(output) => (0, output.stdout),
            Err(_) => (1, String::new()),
        };
        let files = args.iter().filter(|path| Path::new(path).is_absolute());
        let run = Arc::new(Run {
            line,
            cwd: options.cwd.clone(),
            read: Mutex::new(
                files
                    .filter_map(|path| std::fs::read_to_string(path).ok())
                    .collect(),
            ),
            status: ExitStatus {
                code: Some(code),
                signal: None,
            },
        });
        note(&self.runs, Arc::clone(&run));
        let (tell, events) = tokio::sync::mpsc::unbounded_channel();
        for event in [
            ChildEvent::Spawned,
            ChildEvent::Stdout(printed.into_bytes()),
            ChildEvent::Exit(run.status.clone()),
            ChildEvent::Close(run.status.clone()),
        ] {
            tell.send(event).expect("a listener");
        }
        Child {
            handle: run,
            events,
        }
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

/// What a program prints, from its command line. None is started.
pub type Programs = dyn Fn(&str) -> Result<ExecOutput, ExecError> + Send + Sync;

/// Adapters that others join to something else, and the computers they were made with.
#[allow(dead_code, reason = "the tests of the bridge have this file too")]
pub struct Made {
    pub claude: Arc<ClaudeAgent>,
    pub claude_machine: kangentic_agent_claude::Machine,
    pub codex: Arc<CodexAgent>,
    pub codex_machine: codex_aider::Machine,
    pub gemini: Arc<GeminiAgent>,
    pub opencode: Arc<OpenCodeAgent>,
    pub qwen: Arc<QwenAgent>,
    pub kimi: Arc<KimiAgent>,
    pub droid: Arc<DroidAgent>,
    pub grok: Arc<GrokAgent>,
    pub antigravity: Arc<AntigravityAgent>,
    pub kilo: Arc<KiloAgent>,
    pub on_hosts: Arc<HostTranscripts>,
}

pub struct Computer {
    pub agents: AgentRegistry,
    #[allow(dead_code, reason = "the tests of the bridge have this file too")]
    pub made: Made,
    /// Where the programs are asked for.
    #[allow(dead_code, reason = "the tests of the bridge have this file too")]
    pub off_main: Arc<OffMain>,
    runs: Runs,
    /// Holds the home folder and the temporary one, which are deleted with it.
    folder: TempDir,
}

impl Computer {
    pub fn new() -> Self {
        Self::on(Platform::current())
    }

    /// Its adapters write commands for this system.
    pub fn on(platform: Platform) -> Self {
        Self::made_with(platform, None)
    }

    pub fn with_programs(
        programs: impl Fn(&str) -> Result<ExecOutput, ExecError> + Send + Sync + 'static,
    ) -> Self {
        Self::made_with(Platform::current(), Some(Arc::new(programs)))
    }

    fn made_with(platform: Platform, programs: Option<Arc<Programs>>) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().join("home");
        let temp = folder.path().join("temp");
        for made in [&home, &temp] {
            std::fs::create_dir(made).expect("a folder");
        }
        let runs = Runs::default();
        let processes = Played {
            programs: programs.clone(),
            runs: Arc::clone(&runs),
        };
        let off_main = Arc::new(OffMain::new(Arc::new(processes), platform, None));
        if let Some(programs) = programs {
            let noted = Arc::clone(&runs);
            off_main.set_executor(Some(Arc::new(move |request, _| {
                let line = line_of(&request);
                let printed = programs(&line);
                let run = Run {
                    line,
                    cwd: request.options.cwd,
                    read: Mutex::default(),
                    status: ExitStatus::default(),
                };
                note(&noted, Arc::new(run));
                Box::pin(std::future::ready(printed))
            })));
        }
        let (home, temp) = (home.to_string_lossy(), temp.to_string_lossy());
        let (agents, made) = agents(&home, &temp, platform, Arc::clone(&off_main));
        Self {
            agents,
            made,
            off_main,
            runs,
            folder,
        }
    }

    /// The home folder of everything on it.
    pub fn home(&self) -> PathBuf {
        self.folder.path().join("home")
    }

    /// A folder beside the home, made when it is not there.
    pub fn beside_home(&self, name: &str) -> PathBuf {
        let folder = self.folder.path().join(name);
        std::fs::create_dir_all(&folder).expect("a folder");
        folder
    }

    /// The programs that were asked for since the last call.
    pub fn runs(&self) -> Vec<Arc<Run>> {
        std::mem::take(&mut *self.runs.lock().unwrap_or_else(PoisonError::into_inner))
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

/// A program and its arguments as one line.
fn line_of(request: &HostExecRequest) -> String {
    match &request.command {
        ExecCommand::File { file, args } => format!("{file} {}", args.join(" ")),
        ExecCommand::Line(line) => line.clone(),
    }
}

fn agents(
    home: &str,
    temp: &str,
    platform: Platform,
    off_main: Arc<OffMain>,
) -> (AgentRegistry, Made) {
    let (home, temp) = (home.to_owned(), temp.to_owned());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let environment: ReadEnvironment = Arc::new(Environment::default);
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

    let codex = CodexServices {
        machine: codex_machine.clone(),
        detection: detection.clone(),
        runs: runs.clone(),
        hook: hook.clone(),
        tails: tails.clone(),
    };
    let aider = Arc::new(AiderAgent::new(AiderServices {
        machine: codex_machine.clone(),
        detection: detection.clone(),
        runs: runs.clone(),
        hook,
        tails,
    }));
    let cursor = Arc::new(CursorAgent::new(services.clone()));
    let copilot = Arc::new(CopilotAgent::new(services.clone()));
    let goose = Arc::new(GooseAgent::new(stored.clone()));
    let mut made = Made {
        claude: Arc::new(ClaudeAgent::new(claude)),
        claude_machine: claude_machine.clone(),
        codex: Arc::new(CodexAgent::new(codex)),
        codex_machine: codex_machine.clone(),
        gemini: Arc::new(GeminiAgent::new(services.clone())),
        opencode: Arc::new(OpenCodeAgent::new(stored.clone())),
        qwen: Arc::new(QwenAgent::new(google.clone())),
        kimi: Arc::new(KimiAgent::new(services.clone())),
        droid: Arc::new(DroidAgent::new(droid)),
        grok: Arc::new(GrokAgent::new(services)),
        antigravity: Arc::new(AntigravityAgent::new(google)),
        kilo: Arc::new(KiloAgent::new(stored)),
        on_hosts: Arc::default(),
    };
    made.on_hosts = Arc::new(host_transcripts(&AgentsWithTranscripts {
        claude: &made.claude,
        codex: &made.codex,
        gemini: &made.gemini,
        aider: &aider,
        cursor: &cursor,
        copilot: &copilot,
        qwen: &made.qwen,
        droid: &made.droid,
        grok: &made.grok,
        antigravity: &made.antigravity,
        kimi: &made.kimi,
        opencode: &made.opencode,
        goose: &goose,
    }));
    let registry = BuiltInAgents {
        claude: made.claude.clone(),
        codex: made.codex.clone(),
        gemini: made.gemini.clone(),
        aider,
        cursor,
        warp: Arc::new(WarpAgent::new(WarpAdapter::new(
            claude_machine,
            detection.clone(),
        ))),
        copilot,
        opencode: made.opencode.clone(),
        qwen: made.qwen.clone(),
        kimi: made.kimi.clone(),
        droid: made.droid.clone(),
        ollama: Arc::new(OllamaAgent::new(OllamaAdapter::new(detection, runs, &home))),
        grok: made.grok.clone(),
        antigravity: made.antigravity.clone(),
        goose,
        kilo: made.kilo.clone(),
    };
    (registry.into(), made)
}
