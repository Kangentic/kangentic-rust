//! The agents the app knows: their names, what each can do, and how to read what they wrote.
//!
//! The adapters are the real ones, on a computer that holds nothing. Their home folder is an empty one inside the
//! data folder, they see no variable of this computer, and they find no program. So no settings, sign-in or
//! conversation of the owner's agents is read. The only program they could start is Git (`programs.rs`).
//!
//! In the test container they have its home folder, its variables and its programs (`starting.rs`).

use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_claude::claude::accounts::ClaudeAccounts;
use kangentic_agent_claude::claude::browser_servers::ClaudeBrowserServers;
use kangentic_agent_claude::claude::claude_json_lock::ClaudeJsonLock;
use kangentic_agent_claude::claude::cli_run::ClaudeCli;
use kangentic_agent_claude::claude::safe_mode::ClaudeCliVersions;
use kangentic_agent_claude::claude::transcript_locator::ClaudeTranscriptLocator;
use kangentic_agent_claude::droid::DroidAdapter;
use kangentic_agent_claude::warp::WarpAdapter;
use kangentic_agent_claude_sessions::claude::model_picker_probe::ProbeTimings;
use kangentic_agent_claude_sessions::claude::{ClaudeAdapter, ClaudeServices};
use kangentic_agent_claude_sessions::ollama::OllamaAdapter;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::agent_detector::DetectionServices;
use kangentic_agent_common::agent::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::agent::cli_print::CliRuns;
use kangentic_agent_common::agent::cli_target::{CliTargets, WslShellSpec, WslTags};
use kangentic_agent_common::agent::hook_utils::AgentHook;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::files::{Files as _, SystemFiles};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_exec::ExecError;
use kangentic_agent_common::utility_process::off_main_pty::{OffMainPtySpawner, PtyError};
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
use kangentic_agent_core::agent_list::{AgentList, AgentListParts, BootSettle};
use kangentic_agent_core::registry::{AgentRegistry, BuiltInAgents};
use kangentic_agent_launch::conversation::{MAX_PARSE_SOURCE_BYTES, TranscriptTailCache};
use kangentic_agents_antigravity_qwen::spawn as antigravity_qwen;
use kangentic_agents_codex_aider::{self as codex_aider, aider::AiderServices, codex::CodexServices};
use kangentic_agents_copilot_kimi_cursor as copilot_kimi_cursor;
use kangentic_agents_opencode_goose::spawn as opencode_goose;
use kangentic_agents_opencode_goose::store::{StoreAccess, SystemDatabases, untimed};
use kangentic_boards_github_linear::outside::SystemHttp;
use kangentic_git_core::push_command::HOOK_DETAIL_CAP;
use kangentic_tool_server::caller_url::url_names_task_session_caller;

use super::starting::{SeenByAgents, Starting};

/// `SESSION_ID_CAPTURE_CEILING_MS`, which the terminals have as a number with a fraction.
const SESSION_ID_CAPTURE_CEILING_MS: i64 = 5 * 60_000;

/// The agents, and what runs and reads for them.
#[derive(Clone)]
pub struct AgentSide {
    pub registry: Arc<AgentRegistry>,
    /// What each agent can do. None is found here.
    pub list: AgentList,
    pub targets: Arc<CliTargets>,
    pub distros: Arc<WslDistros>,
    pub runs: Arc<CliRuns>,
    pub answers: Arc<AnswerDirectories>,
    /// Looks for the agents' programs, and finds none here.
    pub detection: Arc<DetectionServices>,
    /// What reads the output of the one agent that can run.
    pub claude: ClaudeSide,
}

/// The adapter that the registry has, and the computer it was made with.
#[derive(Clone)]
pub struct ClaudeSide {
    pub adapter: Arc<ClaudeAdapter>,
    pub machine: kangentic_agent_claude::Machine,
}

/// WSL is another computer as far as the core is concerned, and it asks none.
pub struct NoWsl;

impl WslTags for NoWsl {
    fn list_in_wsl_env(&self, environment: Environment, _: &[String], _: Option<&str>) -> Environment {
        environment
    }

    fn parse_wsl_shell_spec(&self, _shell: &str) -> Option<WslShellSpec> {
        None
    }

    fn parse_default_distro(&self, _output: &str) -> Option<String> {
        None
    }
}

/// Nobody counts the agents that start with the core yet. `join-all` has `BootSettle` of `app-core` for it.
struct NothingStarts;

impl BootSettle for NothingStarts {
    fn is_settled(&self) -> bool {
        true
    }

    fn when_settled(&self) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async {})
    }
}

pub fn no_terminal() -> OffMainPtySpawner {
    Arc::new(|_, _, _| Box::pin(async { Err(PtyError::Failed("the core opens no terminal".to_owned())) }))
}

/// What the agents take for the user's home, an empty folder of the core's own.
pub fn home_folder(data_folder: &Path) -> String {
    data_folder.join("home").display().to_string()
}

impl AgentSide {
    pub fn new(starting: &Starting, data_folder: &Path) -> io::Result<Self> {
        let platform = Platform::current();
        let (off_main, temp) = (Arc::clone(&starting.off_main), starting.temp_directory.clone());
        let SeenByAgents {
            home,
            environment,
            look_up,
        } = starting.agents.clone();
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let distros = Arc::new(WslDistros::new(
            Arc::new(|_, _| Box::pin(async { Err(no_distro()) })),
            clock.clone(),
        ));
        let targets = CliTargets::new(off_main.clone(), distros.clone(), Arc::new(NoWsl), platform);
        let targets = Arc::new(targets.with_environment(environment.clone()));
        let mut detection = DetectionServices::new(
            Arc::new(SystemFiles),
            off_main.clone(),
            distros.clone(),
            targets.clone(),
            clock.clone(),
            platform,
        );
        detection.environment = environment.clone();
        detection.look_up = look_up;
        let detection = Arc::new(detection);
        let runs = Arc::new(CliRuns::new(
            off_main.clone(),
            targets.clone(),
            Arc::new(SystemFiles),
            platform,
        ));
        let answers = Arc::new(AnswerDirectories::new(
            Arc::new(SystemFiles),
            clock.clone(),
            platform,
            None,
            &temp,
        ));
        let tails = Arc::new(TranscriptTailCache::default());
        let program = std::env::current_exe()?.with_file_name(if cfg!(windows) {
            "agent-hook.exe"
        } else {
            "agent-hook"
        });
        let hook = AgentHook::new(&program.to_string_lossy(), platform);
        let zone = TimeZone::system();

        let claude_machine = kangentic_agent_claude::Machine {
            disk: Arc::new(SystemFiles),
            clock: clock.clone(),
            platform,
            zone: zone.clone(),
            home: home.clone(),
            temp_directory: temp.clone(),
            environment: environment.clone(),
        };
        let codex_machine = codex_aider::Machine {
            disk: Arc::new(SystemFiles),
            clock: clock.clone(),
            platform,
            zone: zone.clone(),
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
                time_zone: zone,
            },
            detection: detection.clone(),
            runs: runs.clone(),
            answers: answers.clone(),
            start_run_relay: Arc::new(|_, _| Box::new(())),
            hook: hook.clone(),
            limits: copilot_kimi_cursor::Limits {
                hook_detail_cap: HOOK_DETAIL_CAP,
                session_id_capture_ceiling_ms: SESSION_ID_CAPTURE_CEILING_MS,
                parse_window_bytes: MAX_PARSE_SOURCE_BYTES,
            },
            names_task_session,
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
            answers: answers.clone(),
            http: Arc::new(SystemHttp::new().map_err(io::Error::other)?),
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
            open_pty: no_terminal(),
            birth_time: antigravity_qwen::system_birth_time(),
            platform,
            environment: environment.clone(),
            home: home.clone(),
            temp_directory: temp.clone(),
            names_task_session: Arc::new(names_task_session),
            identify_rejected_home_settings: Arc::new(|_, _| None),
        };
        let config_path = data_folder.join("config.json").display().to_string();
        let droid = DroidAdapter::new(
            claude_machine.clone(),
            detection.clone(),
            runs.clone(),
            hook.clone(),
            config_path.clone(),
        );
        let cli = ClaudeCli::new(off_main, targets.clone(), platform, environment);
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
            names_task_session,
            start_run_relay: Arc::new(|_, _| Box::new(())),
            open_pty_here: no_terminal(),
            probe_timings: ProbeTimings::default(),
            machine: claude_machine.clone(),
        };
        let claude = Arc::new(ClaudeAgent::new(claude));
        let claude_side = ClaudeSide {
            adapter: Arc::clone(claude.adapter()),
            machine: claude_machine.clone(),
        };

        let for_the_list = detection.clone();
        let registry = BuiltInAgents {
            claude,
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
            ollama: Arc::new(OllamaAgent::new(OllamaAdapter::new(
                detection,
                runs.clone(),
                &home,
            ))),
            grok: Arc::new(GrokAgent::new(services)),
            antigravity: Arc::new(AntigravityAgent::new(google)),
            goose: Arc::new(GooseAgent::new(stored.clone())),
            kilo: Arc::new(KiloAgent::new(stored)),
        };
        let registry: Arc<AgentRegistry> = Arc::new(registry.into());
        let boot = Arc::new(NothingStarts);
        let list = AgentList::new(AgentListParts::new(Arc::clone(&registry), &for_the_list, boot));
        Ok(Self {
            registry,
            list,
            targets,
            distros,
            runs,
            answers,
            detection: for_the_list,
            claude: claude_side,
        })
    }
}

fn names_task_session(url: &str) -> bool {
    url_names_task_session_caller(Some(url))
}

fn no_distro() -> ExecError {
    ExecError::Other("the core asks no WSL distribution".to_owned())
}
