//! What brings the agents of a project back when it opens, and starts the ones its columns ask for. Only in the test
//! container, because only there an agent starts.
//!
//! The rules are in `kangentic-accounts::startup`. Here its questions go to the sessions, the settings and the locks of
//! this core. No host is connected, so none gives an agent back.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use jiff::tz::TimeZone;
use kangentic_accounts::startup::{
    ListedSession, McpEndpoint, PreflightFailure, StartedSession, StartupApp, StartupParts, StartupSessions,
    StartupSettings, SuspendedPlaceholder, TurnRecords, recap_from,
};
use kangentic_activity_tracking::IntervalSweep;
use kangentic_agent_common::clock::SystemClock;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::ErrorReports;
use kangentic_app_config::config::app_config;
use kangentic_app_messages::ipc_context::IpcContext;
use kangentic_app_messages::task_lifecycle_lock::TaskLifecycleLocks;
use kangentic_app_messages_tasks::projects::{AgentPasses, AppAgentPasses, AppStartup, HostAdopter};
use kangentic_app_messages_tasks::session_resume_controllers::ResumesInFlight;
use kangentic_app_messages_tasks::task_move::TaskMover;
use kangentic_app_services::app::{AppState as _, TaskLocks as _};
use kangentic_automations::turn_end::CarriedTurns;
use kangentic_database::SystemStamps;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_pty_sessions::manager::StartInput;
use kangentic_pty_sessions::registry::SuspendedPlaceholderInput;
use kangentic_pty_sessions::reports::launch::{self, LaunchReporter};
use kangentic_remote_hosts::rejoin_sessions::{
    AgentOfRecord, RecordAdopterHost, RemoteSessionAdoption, SessionOutputPaths,
};
use kangentic_remote_hosts::report::RemoteReporters;
use kangentic_remote_link::Later;
use kangentic_search_index::calls::RetrievalCalls;
use kangentic_shared_types::{AppConfig, LaunchStartPath, OrUnknown, Session};
use kangentic_tool_server::caller_url::append_caller_session;
use kangentic_transitions::cleanup_outside::TaskLock;
use kangentic_transitions::expired_recap_sources::ExpiredRecapSources;
use kangentic_transitions::transition_engine::LaunchAgent;

use super::git::{GitSide, NoUsage};
use super::live::LiveAgents;
use super::live_sessions::LiveSessions;
use super::outside::Log;
use super::shared::{AppSettings, Running, Shared};
use super::spawns::LiveStarts;
use super::workflows::WorkflowSide;

/// What the passes are made of.
pub struct PassesFrom<'a> {
    pub context: &'a Rc<IpcContext>,
    pub live: &'a LiveAgents,
    pub started: &'a LiveStarts,
    pub git: &'a GitSide,
    pub index: Arc<dyn RetrievalCalls>,
    pub moves: &'a Rc<TaskMover>,
    pub workflows: &'a WorkflowSide,
}

/// See the module.
pub fn agent_passes(shared: &Shared, from: &PassesFrom<'_>) -> Rc<dyn AgentPasses> {
    let (server, tried) = (Rc::clone(from.context), shared.tools_tried.clone());
    let reports: Arc<dyn ErrorReports> = Arc::new(Log);
    Rc::new(AppAgentPasses {
        startup: AppStartup {
            parts_of: parts_of(shared, from),
            mcp_of: Rc::new(move |project_id| {
                use kangentic_app_services::app::ToolServer as _;
                let (server, tried) = (Rc::clone(&server), tried.clone());
                let project_id = project_id.to_owned();
                async move {
                    tried.wait().await;
                    let connection = server.connection(&project_id)?;
                    Some(McpEndpoint {
                        url: connection.url,
                        token: connection.token,
                    })
                }
                .boxed_local()
            }),
            adopter: HostAdopter {
                host: Arc::new(NoHostGivesBack),
                resolver: None,
                reporter: Arc::new(RemoteReporters::new(&reports)),
            },
        },
        autos: from.started.autos.clone(),
    })
}

fn parts_of(shared: &Shared, from: &PassesFrom<'_>) -> Rc<dyn Fn(&str) -> StartupParts> {
    let starts = from.started.spawns.engines.starts.clone();
    let repos = shared.repos();
    let sessions: Rc<dyn StartupSessions> = from.live.sessions.clone();
    let settings: Rc<dyn StartupSettings> = Rc::new(shared.settings.clone());
    let worktrees = Rc::new(from.git.worktrees.clone());
    let workflows = Rc::new(Rc::clone(&from.workflows.workflows));
    let turns = Rc::new(TurnRecords {
        typed: Rc::clone(&from.live.typing.typed),
        recaps: Rc::clone(&shared.messaging.recaps),
        carried: Rc::new(CarriedTurns {
            reader: Rc::clone(&from.started.reader),
            reports: shared.reports.clone(),
        }),
    });
    let app = Rc::new(AroundStart {
        running: shared.running.clone(),
        locks: shared.locks.clone(),
        moves: Rc::clone(from.moves),
        resumes: shared.resumes.clone(),
        launches: Rc::clone(&from.live.side.launches),
    });
    let (index, git) = (Arc::clone(&from.index), from.git.worktrees.git().clone());
    let interval_sweep = Rc::<RefCell<IntervalSweep>>::default();
    Rc::new(move |project_id| {
        let agents = Rc::clone(&starts.agents);
        let (index, git) = (Arc::clone(&index), git.clone());
        StartupParts {
            rows: repos.rows(project_id),
            stamps: Rc::new(SystemStamps),
            agents: Rc::new(move |name| agents.get(name).map(|agent| agent as Rc<dyn LaunchAgent>)),
            sessions: Rc::clone(&sessions),
            settings: Rc::clone(&settings),
            accounts: Rc::clone(&starts.accounts),
            hosts: Rc::clone(&starts.hosts),
            worktrees: worktrees.clone(),
            workflows: workflows.clone(),
            turns: turns.clone(),
            app: app.clone(),
            recap_of_project: Rc::new(move |project_id| {
                let index = Arc::clone(&index);
                recap_from(ExpiredRecapSources::new(
                    index,
                    git.clone(),
                    project_id.to_owned(),
                ))
            }),
            holds: Rc::clone(&starts.holds),
            shims: Arc::clone(&starts.shims),
            disk: starts.disk.clone(),
            usage: Arc::new(NoUsage),
            interval_sweep: Rc::clone(&interval_sweep),
            clock: Arc::new(SystemClock),
            time_zone: TimeZone::system(),
            is_packaged: !cfg!(debug_assertions),
        }
    })
}

impl StartupSessions for LiveSessions {
    fn sessions(&self) -> Vec<ListedSession> {
        let listed = self.terminals.0.list_sessions().into_iter();
        let listed = listed.map(|session| ListedSession {
            id: session.id,
            task_id: session.task_id,
            status: session.status,
        });
        listed.collect()
    }

    fn has_session_for_task(&self, task_id: &str) -> bool {
        self.terminals.0.sessions().has_session_for_task(task_id)
    }

    fn has_live_session(&self, task_id: &str) -> bool {
        self.terminals.0.find_live_session_by_task_id(task_id).is_some()
    }

    fn shell(&self) -> LocalBoxFuture<'_, Result<String, Caught>> {
        self.terminals.0.shell().map(Ok).boxed_local()
    }

    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'_, Result<StartedSession, Caught>> {
        let SpawnRequest { input, agent } = request;
        let started = self.terminals.0.spawn(StartInput {
            agent: agent.map(|agent| (self.agents.as_session_agent())(agent)),
            ..input.into()
        });
        Box::pin(async move {
            let Session { id, status, .. } = started.await.map_err(Caught::from)?;
            Ok(StartedSession { id, status })
        })
    }

    fn register_suspended_placeholder(&self, placeholder: SuspendedPlaceholder) -> Result<(), Caught> {
        // The app itself writes both reasons, so each is one it knows.
        self.terminals
            .0
            .register_suspended_placeholder(SuspendedPlaceholderInput {
                task_id: placeholder.task_id,
                project_id: placeholder.project_id,
                cwd: placeholder.cwd,
                start_blocked_reason: placeholder
                    .start_blocked_reason
                    .as_ref()
                    .and_then(OrUnknown::known),
                suspended_by: placeholder.suspended_by.as_ref().and_then(OrUnknown::known),
            });
        Ok(())
    }

    fn reannounce_open_turn(&self, session_id: &str) -> Result<(), Caught> {
        self.terminals.0.reannounce_open_turn(session_id);
        Ok(())
    }
}

impl StartupSettings for AppSettings {
    fn load(&self) -> Result<AppConfig, Caught> {
        Ok(app_config(&self.configs.load()))
    }

    fn effective(&self, project_path: &str) -> Result<AppConfig, Caught> {
        let settings = self.configs.effective_config(Some(Path::new(project_path)));
        Ok(app_config(&settings))
    }
}

/// The rest of the core around a start.
struct AroundStart {
    running: Running,
    locks: TaskLifecycleLocks,
    moves: Rc<TaskMover>,
    resumes: ResumesInFlight,
    launches: Rc<LaunchReporter>,
}

impl StartupApp for AroundStart {
    fn is_shutting_down(&self) -> bool {
        self.running.is_shutting_down()
    }

    fn lock_task<'a>(&'a self, task_id: &'a str) -> LocalBoxFuture<'a, TaskLock> {
        self.locks.lock(task_id)
    }

    fn is_board_spawn_in_flight(&self, task_id: &str) -> bool {
        self.moves.moves.is_in_flight(task_id) || self.resumes.is_in_flight(task_id)
    }

    fn report_preflight_failure(&self, failure: PreflightFailure) {
        self.launches.report_preflight_failure(launch::PreflightFailure {
            cause: failure.cause.as_str(),
            error: failure.error.map(Into::into),
            agent: failure.agent.as_deref(),
            agent_cli_version: failure.agent_cli_version.as_deref(),
            start_path: LaunchStartPath::StartupRecovery,
            is_already_counted: false,
        });
    }

    fn caller_url(&self, server_url: Option<&str>, session_id: &str) -> Option<String> {
        append_caller_session(server_url, session_id)
    }
}

/// Nobody asks it, because there is no resolver of hosts.
struct NoHostGivesBack;

impl RecordAdopterHost for NoHostGivesBack {
    fn agent_by_session_type(&self, _session_type: &str) -> Option<AgentOfRecord> {
        None
    }

    fn session_output_paths(&self, session_directory: &str) -> SessionOutputPaths {
        kangentic_transitions::session_paths::session_output_paths(
            kangentic_agent_common::Platform::current(),
            session_directory,
        )
    }

    fn adopt_remote_session(
        &self,
        _adoption: RemoteSessionAdoption,
    ) -> Later<kangentic_remote_hosts::error::Result<Option<Session>>> {
        Box::pin(async { Ok(None) })
    }
}
