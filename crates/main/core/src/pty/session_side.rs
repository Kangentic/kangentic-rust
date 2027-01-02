//! The sessions: the host with the terminals, the session manager over it, and the engine that says what each agent does.
//!
//! All that starts an agent or ends a process hangs off [`SessionSide::new`], which takes the proof of `may_start.rs`.
//! Without it the core has no session manager at all, and `kangentic-agent-no-agents` answers.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_engine::{Engine, EngineOptions};
use kangentic_activity_tracking::background_shell::{OutputFiles, SystemOutputFiles};
use kangentic_activity_tracking::{
    CommandReader, DebugSnapshots, SHELL_WATCHER_VARIABLE, watches_background_shells,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_identity::CliIdentities;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{Processes, SystemProcesses};
use kangentic_agent_common::shared::child_env::{Environment, process_environment, variable};
use kangentic_agent_common::shared::child_tree_stop::ChildTrees;
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityCrashRun;
use kangentic_agent_core::hook::Bridges;
use kangentic_agent_launch::hooks::HookNode;
use kangentic_analytics::analytics::handled_report::{ChokepointDetails, ChokepointReporter};
use kangentic_config::config::atomic_write_json;
use kangentic_config::disk::LocalDisk;
use kangentic_core_link::{Detached, Ending, start_watched};
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::memory::process_metrics::node_arch;
use kangentic_git_core::process::push_command::{HOOK_DETAIL_CAP, parse_pushed_branch};
use kangentic_pr::registry::PullRequestRegistry;
use kangentic_pty_host::client::PtyHostClient;
use kangentic_pty_host::host_link::handover::WaitingHost;
use kangentic_pty_host::host_link::{LauncherParts, LinkLauncher};
use kangentic_pty_host::host_transport::{TransportParts, UtilityHostTransport};
use kangentic_pty_host::protocol::HostInit;
use kangentic_pty_host::report::{PTY_HOST_STALL_AT_QUIT_FILE_NAME, PtyHostReports, ReportParts};
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::readers::wsl_hook_inbox::WslHooks;
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::{
    MCP_RELAY_TIMEOUT, McpRelay, SystemRelayHttp,
};
use kangentic_pty_lifecycle::spawn::shell_resolver::ShellResolver;
use kangentic_pty_lifecycle::wsl::RunRelays;
use kangentic_pty_sessions::manager::{
    ManagerParts, OffMainDistroReaper, RESTING_GRID_DELAY, SessionManager, TaskFoldersOnDisk,
    WslPrograms,
};
use kangentic_pty_sessions::reports::history_view::HistoryViewReports;
use kangentic_pty_sessions::reports::launch::{
    LaunchParts, LaunchReporter, caught_remote, describe_timeout,
};
use kangentic_pty_sessions::reports::network::{LookupError, Network, NetworkCheck};
use kangentic_pty_sessions::reports::session_manager_reporter;
use kangentic_pty_sessions::reports::task_reap::TaskReapReporter;
use kangentic_pty_sessions::typing::automated_keys::AutomatedKeys;
use kangentic_remote_hosts::files::host_file_sync::HostFileSyncs;
use kangentic_run_guard::RunGuard;
use kangentic_startup::quit::ShutdownFlag;
use kangentic_startup::quit::sessions::SessionShutdown;
use tokio::runtime::Handle;

use super::handover::{Earlier, ToTakeOver};
use crate::agent::may_start::MayStart;
use crate::agent::tools::ServerLater;
use crate::dev::IS_DEV;
use crate::developer::TracesOfSessions;
use crate::git::NoUsage;
use crate::outside::{LogUntilQuit, SilentTelemetry};
use crate::place::DATA_DIR;
use crate::reports;
use crate::startup::update_proof::{hooks_stay, host_is_made_first, host_program};
use kangentic_pty_session_access::typing::Later;

/// What the sessions take of the rest of the core.
pub struct SessionOutside {
    pub guard: RunGuard,
    /// `os.homedir()`, as the agents see it.
    pub home: String,
    pub traces: TracesOfSessions,
    /// The runtime with threads of its own. The talk with the host goes on there while this thread is busy.
    pub link: Handle,
    pub main: MainThread,
    pub off_main: Arc<OffMain>,
    /// Made after the sessions, with Git.
    pub pull_requests: Later<Arc<PullRequestRegistry>>,
    /// `PATHS.configDir`
    pub config_dir: PathBuf,
    /// Made after the sessions as well.
    pub server: ServerLater,
    /// The files that a start has changed on a host.
    pub host_files: HostFileSyncs,
    pub quitting: Arc<ShutdownFlag>,
    pub crashes: Arc<UtilityCrashRun>,
    /// Opened here, because the runs in a distro are answered by what the sessions there are.
    pub relays: RunRelays,
    pub debug_snapshots: Rc<dyn DebugSnapshots>,
}

/// The session manager and what it stands on.
pub struct SessionSide {
    /// Starts the process with the terminals once the board is there, or with the first message to it.
    pub host: Arc<UtilityHostTransport>,
    pub manager: Rc<SessionManager>,
    pub hook_node: Arc<HookNode>,
    pub main: MainThread,
    /// Starts the host, and has it start the programs of the other parts. A service does it.
    pub begin: Rc<dyn Fn()>,
    /// The one of the app, which what types has too.
    pub keys: Rc<AutomatedKeys>,
    pub reporter: Arc<ChokepointReporter>,
    /// What is said of the host itself.
    pub host_reports: Arc<PtyHostReports>,
    /// Says why an agent did not start, also where no terminal was asked for.
    pub launches: Rc<LaunchReporter>,
    /// What the files of a start wait for.
    pub holds: Rc<CommandHolds>,
    /// Reports of what an ended agent left running.
    pub reaps: Rc<TaskReapReporter>,
    /// The agents of the earlier version. The manager knows them, and does not show them yet.
    pub earlier: RefCell<Option<ToTakeOver>>,
}

/// What an agent's command says about pull requests and branches.
struct GitCommands(Later<Arc<PullRequestRegistry>>);

impl CommandReader for GitCommands {
    fn opens_pull_request(&self, command: &str) -> bool {
        let registry = self.0.get();
        registry.is_some_and(|registry| registry.matches_pr_command(command))
    }

    fn pushed_branch(&self, command: &str, possibly_truncated: bool) -> Option<String> {
        parse_pushed_branch(command, Some(possibly_truncated))
    }

    fn hook_detail_cap(&self) -> usize {
        HOOK_DETAIL_CAP
    }
}

struct SystemNetwork;

impl Network for SystemNetwork {
    /// Nothing here is sure of it, as Electron can be. The lookup decides then.
    fn is_offline(&self) -> bool {
        false
    }

    fn look_up(&self, host: &str) -> LocalBoxFuture<'static, Result<(), LookupError>> {
        let looking = tokio::task::spawn_local(tokio::net::lookup_host((host.to_owned(), 443)));
        Box::pin(async move {
            match looking.await {
                Ok(Ok(_)) => Ok(()),
                // The system's own number for it does not come through, only that the name was not found.
                Ok(Err(_)) => Err(LookupError(Some("ENOTFOUND".to_owned()))),
                Err(_) => Err(LookupError(None)),
            }
        })
    }
}

/// None when the user turned the watcher of the background shells off.
fn shell_output_files(environment: &Environment) -> Option<Rc<dyn OutputFiles>> {
    let watcher = variable(environment, SHELL_WATCHER_VARIABLE, Platform::current());
    watches_background_shells(watcher).then(|| Rc::new(SystemOutputFiles) as Rc<dyn OutputFiles>)
}

/// Starts the host: this program again, with another word. It ends once the core lets go of it. It gets the variables
/// that the core has by now, for the programs that it starts itself.
fn start_host(program: &Path, data_dir: &Path) -> io::Result<(Detached, Ending)> {
    let mut command = Command::new(program);
    command
        .arg("terminals")
        .current_dir(data_dir)
        .env_clear()
        .envs(process_environment())
        .env(DATA_DIR, data_dir);
    start_watched(&mut command)
}

/// How long a host may take to end after its link is lost, before nobody asks for its code any more.
const HOST_ENDS_WITHIN: Duration = Duration::from_millis(500);

impl SessionSide {
    /// Has to be called on the desk's thread, inside its `LocalSet`. `earlier` are agents that work in a host already, which
    /// is the host of this version then.
    pub fn new(
        may_start: MayStart,
        outside: SessionOutside,
        earlier: Option<Earlier>,
    ) -> io::Result<Self> {
        let SessionOutside {
            guard,
            home,
            traces,
            link,
            main,
            off_main,
            pull_requests,
            config_dir,
            server,
            host_files,
            quitting,
            crashes,
            relays,
            debug_snapshots,
        } = outside;
        let timers = Rc::clone(&main.timers);
        let log = Arc::new(LogUntilQuit(Arc::clone(&quitting)));
        let reporter = Arc::new(session_manager_reporter(log.clone()));
        let of_pings = Arc::clone(&reporter);
        let platform = Platform::current();
        let files = Arc::new(SystemFiles);
        let processes: Arc<dyn Processes> = Arc::new(SystemProcesses);
        let program = std::env::current_exe()?;

        let host_reports = Arc::new(PtyHostReports::new(ReportParts {
            reports: log.clone(),
            run_state_tags: Box::new(reports::run_state_tags),
            note_app_nap_process_failure: Box::new(reports::note_app_nap_failure),
            redact_event_text: Box::new(reports::redacted),
            atomic_write_json: Box::new(|path, value| {
                atomic_write_json(&LocalDisk, path, value).map_err(io::Error::other)
            }),
            files: files.clone(),
        }));
        let is_alive = Arc::clone(&processes);
        let gate = may_start.gate(&guard);
        let data_dir = guard.data_dir().to_owned();
        let main_executable = Some(program.display().to_string());
        let newest_host = Arc::new(Mutex::new(None));
        let started = Arc::clone(&newest_host);
        let (waiting, note) = earlier.map(|Earlier { host, note }| (host, note)).unzip();
        let last = waiting
            .as_ref()
            .map(WaitingHost::last_numbers)
            .unwrap_or_default();
        // Windows ends every program that runs from the app's folder before it replaces it. A host that waited was none.
        let host_stays = Arc::new(AtomicBool::new(waiting.is_some()));
        let is_made_first = waiting.is_none() && host_is_made_first();
        let stays = Arc::clone(&host_stays);
        let launcher = LinkLauncher::new(LauncherParts {
            guard,
            runtime: link.clone(),
            start: Box::new(move || {
                let copy = host_program();
                stays.store(cfg!(not(windows)) || copy.is_some(), Ordering::Relaxed);
                let (host, ending) = start_host(copy.as_deref().unwrap_or(&program), &data_dir)?;
                let mut newest = started.lock().unwrap_or_else(PoisonError::into_inner);
                *newest = Some((host.pid, ending));
                Ok(host.pid)
            }),
            is_alive: Arc::new(move |pid| is_process_alive(&*is_alive, pid)),
            exit_code: Arc::new(move |pid| {
                let mut newest = newest_host.lock().unwrap_or_else(PoisonError::into_inner);
                let ending = newest.take_if(|(its, _)| *its == pid);
                drop(newest);
                ending.and_then(|(_, mut ending)| ending.code_within(HOST_ENDS_WITHIN))
            }),
        })
        .going_on_with(waiting);
        let transport = UtilityHostTransport::new(
            TransportParts {
                launcher: Arc::new(launcher),
                init: HostInit {
                    projects_dir: config_dir.join("projects").display().to_string(),
                    main_executable,
                },
                clock: Arc::new(SystemClock),
                reports: Arc::clone(&host_reports),
                monitor: Arc::clone(LagMonitor::global()),
                descriptors: reports::descriptors(),
                trees: ChildTrees::new(Arc::clone(&processes), platform),
                telemetry: Arc::new(SilentTelemetry),
                crash_run: crashes,
                home_directory: home.clone(),
                platform,
                // The host has no terminal of its own, so its errors are seen here or nowhere.
                is_packaged: true,
                stall_at_quit_file: Some(config_dir.join(PTY_HOST_STALL_AT_QUIT_FILE_NAME)),
                is_agent_working: None,
                // The original runs the terminals in the app itself when no host stays up. Here nothing would keep
                // a crash of theirs away from the databases, and a start that failed says so.
                start_fallback: None,
                report_ping_failure: Box::new(move |error| {
                    let details = ChokepointDetails {
                        tags: [("stage".to_owned(), "heartbeat_ping".to_owned())].into(),
                        ..ChokepointDetails::default()
                    };
                    of_pings.report(&caught_remote(error), details);
                }),
            },
            link.clone(),
        );
        // Before anything is asked of it.
        transport.count_from(last);
        if is_made_first {
            // `begin` starts it, which is a service.
            transport.hold();
        }
        if let Some(reports) = reports::here() {
            reports.follow_host(&transport);
        }
        let client = PtyHostClient::new(
            transport.clone(),
            Arc::new(SystemClock),
            describe_timeout(main.clone()),
        );

        let own_environment = Arc::new(process_environment);
        let hook_node = Arc::new(HookNode::new(
            Arc::clone(&off_main),
            files.clone(),
            look_up_on_path(files.clone(), own_environment.clone(), platform),
            own_environment,
            platform,
        ));
        let environment = hook_node.read_environment();
        let find_program = look_up_on_path(files.clone(), Arc::clone(&environment), platform);
        let keys = Rc::<AutomatedKeys>::default();
        let programs = client.programs();
        off_main.set_pty_spawner(Some(programs.pty_spawner()));
        // What another part starts runs in the host too, so that the core's own thread starts nothing. Only from here
        // on: Git for a page's first question would start the host with the variables from before the login shell.
        let (executor, cli_spawner) = (programs.executor(), programs.cli_spawner());
        let (starts, host) = (Arc::clone(&off_main), Arc::clone(&transport));
        let begin = move || {
            starts.set_executor(Some(executor.clone()));
            starts.set_cli_spawner(Some(cli_spawner.clone()));
            host.start();
        };
        let launches = LaunchReporter::new(LaunchParts {
            main: main.clone(),
            errors: log.clone(),
            usage: Arc::new(NoUsage),
            identities: Arc::new(CliIdentities::new(files.clone())),
            find_program: Arc::clone(&find_program),
            network: NetworkCheck::new(main.clone(), Rc::new(SystemNetwork)),
            host_gap: transport.clone(),
            platform,
        });
        let holds = Rc::new(CommandHolds {
            plan_approvals: Arc::default(),
            reporter: Arc::clone(&reporter),
            settle_host_files: {
                let runtime = link.clone();
                Box::new(move |session_id| {
                    let _inside = runtime.enter();
                    drop(host_files.settle(session_id));
                })
            },
        });
        let reaps = TaskReapReporter::new(
            main.clone(),
            log.clone(),
            Arc::new(NoUsage),
            transport.clone(),
            platform,
        );
        let wsl_hooks = WslHooks {
            platform,
            bridges: Rc::new(Bridges),
            relay: McpRelay {
                http: Rc::new(SystemRelayHttp::new().map_err(io::Error::other)?),
                server: Rc::new(move || server.for_relay()),
                reporter: Arc::clone(&reporter),
                timeout: MCP_RELAY_TIMEOUT,
            },
            read_tracked: Rc::new(|path| Box::pin(tokio::fs::read_to_string(path.to_owned()))),
        };
        relays.open(&main, wsl_hooks.clone(), Arc::clone(&reporter));
        let parts = ManagerParts {
            host: client,
            host_gap: transport.clone(),
            report_host_error: {
                let host_reports = Arc::clone(&host_reports);
                Box::new(move |code, error| host_reports.handled_error(code, error))
            },
            errors: log.clone(),
            usage: Arc::new(NoUsage),
            launches: Rc::clone(&launches),
            reaps: Rc::clone(&reaps),
            history_views: HistoryViewReports::new(log),
            keys: Rc::clone(&keys),
            trace: traces.trace,
            traces: traces.recorder,
            shells: Rc::new(ShellResolver::new(
                find_program,
                Arc::clone(&off_main),
                Arc::clone(&environment),
                platform,
            )),
            hook_node: Arc::clone(&hook_node),
            wsl_hooks,
            distros: Rc::new(OffMainDistroReaper {
                main: main.clone(),
                wsl: Arc::new(WslPrograms::new(off_main, environment, link)),
            }),
            task_folders: Arc::new(TaskFoldersOnDisk(files)),
            holds: Rc::clone(&holds),
            reporter: Arc::clone(&reporter),
            shutdown: Rc::new(SessionShutdown {
                timers: Rc::clone(&timers),
                flag: quitting,
            }),
            commands: Rc::new(GitCommands(pull_requests)),
            processes,
            shell_output_files: shell_output_files(&process_environment()),
            debug_snapshots: Some(debug_snapshots),
            platform,
            arch: node_arch(),
            home,
            gate,
            main_pid: std::process::id(),
            resting_grid_delay: RESTING_GRID_DELAY,
            main: main.clone(),
        };
        let manager = SessionManager::new(parts, |owner| {
            let options = EngineOptions {
                is_development: IS_DEV,
                ..EngineOptions::default()
            };
            Engine::new(owner, timers, options)
        });
        manager.set_agents_can_stay(move || hooks_stay() && host_stays.load(Ordering::Relaxed));
        let earlier = note.map(|note| note.hold(last, &manager));
        Ok(Self {
            host: transport,
            begin: Rc::new(begin),
            manager,
            hook_node,
            main,
            keys,
            reporter,
            host_reports,
            launches,
            holds,
            reaps,
            earlier: RefCell::new(earlier),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_can_turn_the_watcher_of_background_shells_off() {
        let watches = |value: Option<&str>| {
            let set = value.map(|value| (SHELL_WATCHER_VARIABLE.to_owned(), value.to_owned()));
            shell_output_files(&Environment::from_iter(set)).is_some()
        };
        assert!(watches(None));
        assert!(watches(Some("1")));
        assert!(!watches(Some("0")));
        // Windows takes a name in any case.
        let lower = Environment::from([(SHELL_WATCHER_VARIABLE.to_lowercase(), "0".to_owned())]);
        assert_eq!(shell_output_files(&lower).is_some(), !cfg!(windows));
    }
}
