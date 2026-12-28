//! The accounts of the agents: the list, its order, and which one an agent runs as.
//!
//! Their rows are in the core's global database, and their folders are inside its data folder. A sign-in starts the
//! agent's own program in a terminal of the program that has the terminals. That one runs only where `may_start.rs` lets it,
//! so elsewhere a sign-in answers that it did not start.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_accounts::config_changed::AccountsConfigChanges;
use kangentic_accounts::folder::{AccountFolders, FolderHost, WritePrivateJson};
use kangentic_accounts::login::LoginMachine;
use kangentic_accounts::login_watch::watch_on_main;
use kangentic_accounts::report::AccountReports;
use kangentic_accounts::session_move::RestartOutcome;
use kangentic_activity_tracking::OpenWork;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_pty::OffMainPtySpawner;
use kangentic_analytics::analytics::run_state::{MachineReadings, RunState};
use kangentic_analytics::analytics::run_uptime::{QuitBy, RunUptime};
use kangentic_analytics::outside as analytics;
use kangentic_config::config::atomic_write_json;
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;
use kangentic_ipc_handlers::accounts::{
    AccountMessages, AccountOutside, AccountParts, AccountSessions, AgentMove, AgentRestarts,
    KeyFilePicker, SavedAccounts, ThisComputer,
};
use kangentic_ipc_handlers::command_terminals::CommandTerminals;
use kangentic_ipc_helpers::app::{Failure, SessionPathContext, Sessions};
use kangentic_pty_host::scheduling_gap::HostSchedulingGap;
use kangentic_pty_sessions::events::Events;
use kangentic_pty_sessions::manager::AccountHome;
use kangentic_pty_sessions::typing::safe_point::SafePointReader;
use kangentic_shared_types::{ActivityState, ActivityStatsSnapshot, Session, StoredCliTarget};
use kangentic_startup::files::{JsonFiles, WriteOptions};
use kangentic_workflows::{self as workflows, Workflows};
use serde_json::Value;
use tokio::runtime::Handle;

use super::agents::no_terminal;
use super::board::NoPushLog;
use super::desk::Desk;
use super::desktop::Desktop;
use super::git::NoUsage;
use super::live::LiveAgents;
use super::no_agents::NO_SESSION;
use super::outside::Log;
use super::parts::Sides;
use super::shared::{OnTheDesk, Shared};
use super::starting::{SeenByAgents, Starting};
use crate::window_messages::{PickPath, WindowCall};

/// The rights of a file that only its owner may read.
const OWNER_ONLY: u32 = 0o600;

pub struct AccountSide {
    pub messages: Rc<AccountMessages>,
}

impl AccountSide {
    /// Has to be called on the desk's thread, whose runtime the accounts work on. `changes` is told when the settings
    /// of the accounts change.
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        sides: &Sides<'_>,
        (starting, live): (&Starting, Option<&LiveAgents>),
        changes: Arc<AccountsConfigChanges>,
    ) -> Self {
        let platform = Platform::current();
        let here = Handle::current();
        let data_folder = desk.databases.paths().config_dir();
        // The home folder and the variables that the agents see too.
        let SeenByAgents {
            home: home_folder,
            environment,
            ..
        } = starting.agents.clone();
        let folders = FolderHost {
            disk: Arc::new(SystemFiles),
            writer: Arc::new(PrivateJson(Arc::clone(&desk.writer))),
            open_reads: desk.open_reads.clone(),
            clock: Arc::new(SystemClock),
            platform,
            environment: environment(),
            temp_folder: sides.git.temp_directory.clone(),
            home_folder: home_folder.clone(),
        };
        let outside = AccountOutside {
            rows: Arc::new(SavedAccounts {
                databases: Arc::clone(&desk.databases),
                stamps: SystemStamps,
            }),
            agents: sides.agents.registry.clone(),
            settings: Arc::new(desk.configs.clone()),
            homes: Arc::new(AccountFolders::new(folders, here.clone())),
            machine: Arc::new(ThisComputer {
                cli_targets: Arc::clone(&sides.agents.targets),
                run_state: Arc::new(run_state()),
            }),
            writer: desk.writer.clone(),
            inherited: Arc::clone(&sides.agents.homes.inherited),
            environment: Arc::clone(&environment),
            scheduling_gap: Arc::new(HostSchedulingGap::default()),
            clock: Arc::new(SystemClock),
            reports: Arc::new(AccountReports::new(
                Arc::new(Log),
                Arc::new(NoUsage),
                platform,
            )),
            boot_settled: {
                let boot = desk.boot.anywhere();
                Arc::new(move || Box::pin(boot.clone().wait()))
            },
            homes_settled: {
                let homes = sides.agents.homes.clone();
                Arc::new(move || {
                    let homes = homes.clone();
                    Box::pin(async move { homes.settled().await })
                })
            },
            platform,
            config_dir: data_folder.display().to_string(),
        };
        let nobody = Rc::new(NoAccountSessions::default());
        let sessions: Rc<dyn AccountSessions> = match live {
            Some(live) => live.app.clone(),
            None => nobody.clone(),
        };
        let agent_restarts: Rc<dyn AgentRestarts> = match sides.terminals {
            Some(side) => Rc::new(Restarts {
                terminals: Rc::clone(&side.terminals),
                workflows: Rc::clone(&sides.workflows.workflows),
            }),
            None => nobody.clone(),
        };
        let parts = AccountParts {
            sessions,
            task_restarts: Rc::new(sides.board.settings.reconcile.clone()),
            agent_restarts,
            locks: Rc::new(shared.locks.clone()),
            repos: shared.repos(),
            recaps: Rc::clone(&shared.messaging.recaps),
            retrieval: Arc::new(sides.search.calls.clone()),
            key_files: Rc::new(shared.desktop.clone()),
            window: Rc::new(shared.window.clone()),
            push_log: Rc::new(NoPushLog),
            config_changes: changes,
            background: Rc::new(OnTheDesk),
            runtime: here,
        };
        let login = LoginMachine {
            platform,
            home_folder,
            environment,
            open_terminal: in_the_host(&starting.off_main),
        };
        Self {
            messages: AccountMessages::new(parts, outside, login, watch_on_main(&desk.main)),
        }
    }

    /// `stopAccounts`
    pub fn ending(&self) -> impl FnOnce() + 'static {
        let messages = Rc::clone(&self.messages);
        move || messages.stop()
    }
}

/// Opens a sign-in's terminal in the program that has the terminals. Without that program there is none.
fn in_the_host(off_main: &Arc<OffMain>) -> OffMainPtySpawner {
    let off_main = Arc::clone(off_main);
    Arc::new(move |file, arguments, options| {
        let (off_main, file) = (Arc::clone(&off_main), file.to_owned());
        let (arguments, options) = (arguments.clone(), options.clone());
        Box::pin(async move {
            let nowhere_else = no_terminal();
            let opening = off_main.spawn_off_main_pty(&file, &arguments, &options, &nowhere_else);
            opening.await
        })
    })
}

/// The state of the app for its reports, which the port does not send. No run is written down.
fn run_state() -> RunState {
    let uptime = RunUptime::new(
        Arc::new(analytics::SystemFiles),
        Box::new(|path, value| {
            atomic_write_json(&LocalDisk, path, value).map_err(|error| error.source)
        }),
        Box::new(|| QuitBy::User),
    );
    RunState::new(Arc::default(), Arc::new(uptime), Box::new(NoReadings))
}

/// The browser panes keep these two, and the core has none.
struct NoReadings;

impl MachineReadings for NoReadings {
    fn since_wake_bucket(&self, _now: i64) -> String {
        "none".to_owned()
    }

    fn cpu_speed_limit_bucket(&self) -> String {
        "unknown".to_owned()
    }
}

/// `safeWriteJson(path, value, source, { mode: 0o600 })`
struct PrivateJson(Arc<JsonFiles>);

impl WritePrivateJson for PrivateJson {
    fn write_private_json(&self, path: &str, value: &Value, source: &str) -> bool {
        let options = WriteOptions {
            mode: Some(OWNER_ONLY),
            ..WriteOptions::default()
        };
        self.0.write(Path::new(path), value, source, options)
    }
}

/// The accounts listen to sessions. Here there are none, so nothing is ever told.
#[derive(Default)]
struct NoAccountSessions {
    events: Events,
}

impl Sessions for NoAccountSessions {
    fn list(&self) -> Vec<Session> {
        Vec::new()
    }

    fn get(&self, _session_id: &str) -> Option<Session> {
        None
    }

    fn agent_name(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn cli_target(&self, _session_id: &str) -> Option<StoredCliTarget> {
        None
    }

    fn home_account_id(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn path_context(&self, _session_id: &str) -> Option<SessionPathContext> {
        None
    }

    fn reported_plan_mode(&self, _session_id: &str) -> Option<bool> {
        None
    }

    fn end_command_terminal(&self, _session_id: &str) {}

    fn end_shell_pane(&self, _session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }
}

impl SafePointReader for NoAccountSessions {
    fn automated_keys_blocker(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn open_work(&self, _session_id: &str) -> OpenWork {
        OpenWork::default()
    }

    fn activity_stats_snapshot(&self, _session_id: &str) -> Option<ActivityStatsSnapshot> {
        None
    }

    fn pending_draft(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn activity(&self, _session_id: &str) -> Option<ActivityState> {
        None
    }
}

impl AccountSessions for NoAccountSessions {
    fn events(&self) -> &Events {
        &self.events
    }

    fn repoint_account(&self, _home_account_id: &str, _to_account_id: &str) -> usize {
        0
    }

    fn read_pending_draft(&self, _session_id: &str) -> LocalBoxFuture<'static, Option<String>> {
        Box::pin(async { None })
    }

    fn set_account_home_resolver(&self, _resolver: Box<dyn Fn(&str) -> AccountHome>) {}
}

/// Starts again, on another account, an agent that has no task.
struct Restarts {
    terminals: Rc<CommandTerminals>,
    workflows: Rc<Workflows>,
}

impl AgentRestarts for Restarts {
    fn command_terminal(
        &self,
        session_id: &str,
        to: AgentMove,
    ) -> LocalBoxFuture<'static, Result<RestartOutcome, Failure>> {
        let (terminals, session_id) = (Rc::clone(&self.terminals), session_id.to_owned());
        Box::pin(async move { terminals.restart_on(&session_id, to).await })
    }

    fn workflow_agent(
        &self,
        workflow_id: &str,
        to: AgentMove,
    ) -> LocalBoxFuture<'static, Result<RestartOutcome, Failure>> {
        let (agents, workflow_id) = (Rc::clone(&self.workflows), workflow_id.to_owned());
        Box::pin(async move {
            let moved = agents.restart_agent_on(
                &workflow_id,
                &to.account_id,
                to.prompt.as_deref(),
                || (to.still_safe)(),
                to.session_start_context.as_deref(),
            );
            Ok(match moved.await? {
                workflows::RestartOutcome::Moved => RestartOutcome::Moved,
                workflows::RestartOutcome::Deferred => RestartOutcome::Deferred,
                workflows::RestartOutcome::Failed => RestartOutcome::Failed,
            })
        })
    }
}

impl AgentRestarts for NoAccountSessions {
    fn command_terminal(
        &self,
        _session_id: &str,
        _to: AgentMove,
    ) -> LocalBoxFuture<'static, Result<RestartOutcome, Failure>> {
        Box::pin(async { Err(NO_SESSION.into()) })
    }

    fn workflow_agent(
        &self,
        _workflow_id: &str,
        _to: AgentMove,
    ) -> LocalBoxFuture<'static, Result<RestartOutcome, Failure>> {
        Box::pin(async { Err(NO_SESSION.into()) })
    }
}

/// The library has no way to ask for hidden files (`showHiddenFiles`), which only macOS and Linux hide in a dialog.
impl KeyFilePicker for Desktop {
    fn pick(&self) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        let chosen = self.link.ask::<Vec<String>>(WindowCall::PickPath(PickPath {
            folder: false,
            title: None,
            start: None,
            filter: None,
        }));
        Box::pin(async move { Ok(chosen.await?.into_iter().next()) })
    }
}
