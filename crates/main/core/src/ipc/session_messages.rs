//! The messages about sessions, and what the core does when a session tells something. Only with [`LiveAgents`].
//! Elsewhere `nothing_yet.rs` says that there are no sessions.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::terminal_links::link_path_service::LiveLinkPaths;
use kangentic_agent_core::project_context::AppAgents;
use kangentic_agent_core::transcripts::MessageTrailTracker;
use kangentic_artifacts::artifacts::detection::ArtifactDetection;
use kangentic_automations::stop_script::StopScripts;
use kangentic_automations::turn_end::TurnEndPasses;
use kangentic_config::config::apply_runtime_config;
use kangentic_database::SystemStamps;
use kangentic_ipc_handlers::browser::browser_payload::CaptureRules;
use kangentic_ipc_handlers::register_all::answers::{ClosedProjects, RecordsInApp};
use kangentic_ipc_handlers::register_all::messages::SessionMessages;
use kangentic_ipc_handlers::sessions::session_reconcile::SessionReconcile;
use kangentic_ipc_handlers::sessions::sessions_in_app::{AppRunMetrics, AppTaskSessions};
use kangentic_ipc_session_handlers::app_thread::app_thread;
use kangentic_ipc_session_handlers::sessions::in_app::{
    AppArtifactNews, AppLaunchAccounts, AppLinkPaths, AppQueue,
};
use kangentic_ipc_session_handlers::sessions::parts::{IdleTasks, PagePorts, SessionWindows};
use kangentic_ipc_session_handlers::sessions::tasks_in_app::{
    AppKeptOfSessions, AppTaskResumes, AppTaskSessionRefs,
};
use kangentic_ipc_session_handlers::sessions::trail::TrailHost;
use kangentic_ipc_session_handlers::sessions::{AppSessions, SessionParts};
use kangentic_ipc_task_handlers::sessions::launches_in_app::AppLaunches;
use kangentic_ipc_task_handlers::sessions::session_grid_persistence::{
    TerminalGridParts, TerminalGrids,
};
use kangentic_ipc_task_handlers::sessions::session_pause::SessionPauses;
use kangentic_ipc_task_handlers::sessions::session_resume::SessionResumes;
use kangentic_ipc_task_handlers::sessions::session_resume_on_open::ResumesOnOpen;
use kangentic_ipc_task_handlers::sessions::session_transcript_path::TranscriptPaths;
use kangentic_ipc_task_handlers::task_move::TaskMover;
use kangentic_ipc_task_lifecycle::agents::idle_pause_lift::WorkflowHolds;
use kangentic_ipc_task_lifecycle::agents::resume_miss::{LaunchOutputs, ResumeMisses};
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_history::CommandTerminalHistory;
use kangentic_ipc_task_lifecycle::files::session_file_delivery::SessionFiles;
use kangentic_ipc_task_lifecycle::tasks::task_report::TaskReports;
use kangentic_pty_lifecycle::wsl::SystemWslTags;
use kangentic_pty_sessions::events::Subscription;
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::reports::output_class::LaunchOutputClass;
use kangentic_retrieval_index::worker::calls::RetrievalCalls;
use kangentic_transition_engine::messages::terminal_submit_scheduler::TerminalSubmitScheduler;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_workflows::SessionRefresh;
use serde_json::Value;

use crate::agent::spawns::{LiveStarts, StartSide};
use crate::artifacts::ArtifactSide;
use crate::desk::Desk;
use crate::git::NoUsage;
use crate::outside::Log;
use crate::pty::live::LiveAgents;
use crate::shared::{Facts, MainPage, OnTheDesk, Shared};
use crate::transition_engine::parts::Sides;
use crate::workflows::WorkflowsLater;
use kangentic_window_link::WindowCall;

/// What [`SessionMessagesSide::new`] is made of.
pub struct SessionsFrom<'a> {
    pub live: &'a LiveAgents,
    pub started: &'a LiveStarts,
    pub sides: &'a Sides<'a>,
    pub moves: &'a Rc<TaskMover>,
    pub artifacts: &'a ArtifactSide,
    pub history: &'a Rc<CommandTerminalHistory>,
    /// The search worker, which reads what an agent wrote.
    pub index: Arc<dyn RetrievalCalls>,
}

/// Made once for the whole core.
pub struct SessionMessagesSide {
    pub messages: Rc<SessionMessages>,
    heard: RefCell<Vec<Subscription>>,
}

impl SessionMessagesSide {
    /// Has to be called on the desk's thread, inside its `LocalSet`, before a project is opened.
    pub fn new(desk: &Desk, shared: &Shared, from: &SessionsFrom<'_>) -> Self {
        let live = from.live;
        let manager = &live.side.manager;
        answer_the_manager(desk, shared, from);

        let registry = Arc::new(AppAgents(Arc::clone(&from.sides.agents.registry)));
        let artifacts = Arc::new(ArtifactDetection::new(
            Arc::clone(&from.artifacts.links),
            Arc::clone(&shared.agents.of_links),
            registry.clone(),
            Arc::new(Log),
        ));
        // The trails ask the messages, and the messages ask the trails.
        let (thread, jobs) = app_thread::<AppSessions>();
        let trails = Rc::new(MessageTrailTracker::new(
            TrailHost {
                app: thread,
                retrieval: Arc::clone(&from.index),
                remote_agents: registry.clone(),
                artifacts: Arc::clone(&artifacts),
            },
            desk.runtime.clone(),
        ));
        manager.set_transcript_positions(trails.clone());
        let app = AppSessions::new(session_parts(desk, shared, from, trails, artifacts));
        tokio::task::spawn_local(jobs.serve(&app));

        let heard = app.listen(manager.events());
        let messages = SessionMessages {
            app,
            manager: Rc::clone(manager),
            reports: TaskReports {
                repos: shared.repos(),
                settings: Rc::new(shared.settings.clone()),
                retrieval: Arc::clone(&from.index),
                remote_agents: Rc::new(AppAgents(Arc::clone(&from.sides.agents.registry))),
                reports: shared.reports.clone(),
                timers: Rc::clone(&desk.timers),
                background: Rc::new(OnTheDesk),
            },
            files: SessionFiles {
                hosts: desk.hosts.project_hosts(),
                disk: Arc::new(SystemFiles),
                rules: Rc::new(CaptureRules),
                sessions: live.app.clone(),
                projects: Rc::new(shared.projects.clone()),
                timers: Rc::clone(&desk.timers),
            },
        };
        // Before a project is open, so that no agent starts under the limit of a new session manager.
        apply_runtime_config(&*shared.agents.runtime, &desk.configs, None);
        Self {
            messages: Rc::new(messages),
            heard: RefCell::new(heard),
        }
    }

    /// What has to hear that a page is gone.
    pub fn page_left(&self) -> impl Fn(u32) + 'static {
        let app = Rc::clone(&self.messages.app);
        move |page| app.page_left(u64::from(page))
    }

    /// Stops hearing the sessions. `quit.rs` has written down how they ended.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let heard = self.heard.take();
        move || drop(heard)
    }
}

/// What the session manager asks of the projects, and when it looks at its queue again.
fn answer_the_manager(desk: &Desk, shared: &Shared, from: &SessionsFrom<'_>) {
    let manager = &from.live.side.manager;
    let records = RecordsInApp {
        databases: Rc::new(shared.projects.clone()),
        stamps: Rc::new(SystemStamps),
        metrics: Rc::clone(&from.sides.board.metrics),
        background: Rc::new(OnTheDesk),
    };
    let holders = Rc::downgrade(manager);
    let projects = Rc::new(ClosedProjects::new(Rc::new(records), move || {
        holders
            .upgrade()
            .map(|manager| manager.column_holders())
            .unwrap_or_default()
    }));
    manager.set_earlier_runs(projects.clone());
    manager.set_queue_gate(projects);
    let afar = from.live.afar.clone();
    // A column's limit is in the board's file, so a queued agent may start now.
    desk.board_files.on_applied(Arc::new(move |_| {
        afar.0.tell(|manager| manager.drain_queue());
    }));
}

fn session_parts(
    desk: &Desk,
    shared: &Shared,
    from: &SessionsFrom<'_>,
    trails: Rc<MessageTrailTracker<TrailHost>>,
    artifacts: Arc<ArtifactDetection>,
) -> SessionParts {
    let (live, sides, agents) = (from.live, from.sides, &shared.agents);
    let terminals = Rc::new(live.sessions.terminals.clone());
    let (repos, settings) = (shared.repos(), Rc::new(shared.settings.clone()));
    let (locks, running) = (
        Rc::new(shared.locks.clone()),
        Rc::new(shared.running.clone()),
    );
    let tasks = task_sessions(shared, &sides.board.settings.reconcile);
    let resumes = resumes(shared, sides.starts, from.started, tasks.clone());
    let history = Rc::clone(from.history);
    SessionParts {
        sessions: terminals.clone(),
        repos: repos.clone(),
        windows: Rc::new(shared.window.clone()),
        ports: Rc::new(OwnLines),
        locks: locks.clone(),
        pauses: Rc::new(pauses(shared, live, tasks.clone())),
        resumes: Rc::new(AppTaskResumes {
            on_open: ResumesOnOpen::new(resumes.clone(), Rc::new(shared.workflows.clone())),
            resumes,
        }),
        running_resumes: Rc::new(shared.resumes.clone()),
        session_refs: Rc::new(AppTaskSessionRefs(tasks)),
        moves: Rc::clone(from.moves) as _,
        kept: Rc::new(AppKeptOfSessions {
            grids: TerminalGrids::new(TerminalGridParts {
                app: running.clone(),
                sessions: terminals.clone(),
                repos: repos.clone(),
                record_command_terminal: Rc::new(move |session_id, grid| {
                    history.record_grid(session_id, grid);
                }),
                reports: shared.reports.clone(),
                facts: Rc::new(Facts),
                background: Rc::new(OnTheDesk),
                timers: Rc::clone(&desk.timers),
            }),
            paths: Rc::new(TranscriptPaths::new(
                running.clone(),
                terminals,
                repos.clone(),
                shared.reports.clone(),
            )),
        }),
        own_calls: Rc::new(agents.own_calls.clone()),
        metrics: Rc::new(AppRunMetrics {
            metrics: Rc::clone(&sides.board.metrics),
            churn: Rc::clone(&sides.board.churn),
            board: settings.clone(),
            settings: settings.clone(),
        }),
        pull_requests: Rc::new(sides.git.links.clone()),
        counts: Rc::new(NoUsage),
        agents: Rc::new(AppAgents(Arc::clone(&sides.agents.registry))),
        notices: Rc::clone(&sides.starts.git.notices) as _,
        accounts: Rc::new(AppLaunchAccounts(Arc::clone(&agents.accounts))),
        resume_misses: Rc::new(ResumeMisses {
            sessions: Rc::clone(&agents.sessions),
            outputs: Rc::new(Printed(Rc::clone(&live.side.manager))),
            agents: Rc::clone(&agents.agents),
            repos: repos.clone(),
            locks,
            disk: SessionDisk {
                files: Arc::new(SystemFiles),
                platform: Platform::current(),
            },
            reports: shared.reports.clone(),
        }),
        idle_tasks: Rc::new(Idling {
            workflows: shared.workflows.clone(),
            typing: Rc::clone(&live.typing.scheduler),
            passes: Rc::clone(&shared.messaging.passes),
            stop_scripts: Rc::clone(&from.started.stop_scripts),
        }),
        queue: Rc::new(AppQueue {
            repos,
            slots: Rc::clone(&agents.slots),
        }),
        links: Rc::new(AppLinkPaths(Rc::new(LiveLinkPaths {
            files: Arc::new(SystemFiles),
            off_main: Arc::clone(&sides.git.off_main),
            distros: Arc::clone(&sides.agents.distros),
            tags: Arc::new(SystemWslTags),
            reveal_file: {
                let link = shared.desktop.link.clone();
                Arc::new(move |path| link.tell(WindowCall::RevealPath(path.to_owned())))
            },
            home: sides.agents.adapters.claude_machine.home.clone(),
            platform: Platform::current(),
            default_distro: Arc::default(),
        }))),
        trails,
        artifacts: Rc::new(AppArtifactNews(artifacts)),
        workflows: Rc::new(SessionRefresh::new(Rc::clone(&sides.workflows.workflows))),
        profiles: Rc::clone(&sides.starts.git.profiles),
        settings,
        browser: Rc::clone(&shared.agents.browser_holds),
        retrieval: Arc::clone(&from.index),
        announcer: shared.announcer(),
        app: running,
        reports: shared.reports.clone(),
        timers: Rc::clone(&desk.timers),
        background: Rc::new(OnTheDesk),
    }
}

/// Which session a task has.
pub fn task_sessions(shared: &Shared, reconcile: &SessionReconcile) -> Rc<AppTaskSessions> {
    Rc::new(AppTaskSessions {
        locks: shared.locks.clone(),
        reconcile: reconcile.clone(),
    })
}

/// Pauses the agent of a task.
pub fn pauses(shared: &Shared, live: &LiveAgents, tasks: Rc<AppTaskSessions>) -> SessionPauses {
    SessionPauses {
        open: Rc::new(shared.projects.open.clone()),
        sessions: Rc::new(live.sessions.terminals.clone()),
        tasks,
        resumes: shared.resumes.clone(),
        reports: shared.reports.clone(),
    }
}

/// Brings the agent of a task back.
pub fn resumes(
    shared: &Shared,
    starts: &StartSide,
    started: &LiveStarts,
    tasks: Rc<AppTaskSessions>,
) -> SessionResumes {
    let (git, spawns) = (&starts.git, &started.spawns);
    let launches = Rc::new(AppLaunches {
        spawns: spawns.clone(),
        git: git.clone(),
        autos: started.autos.clone(),
    });
    SessionResumes {
        repos: shared.repos(),
        sessions: Rc::clone(&shared.agents.typing),
        tasks,
        resumes: shared.resumes.clone(),
        progress: Rc::clone(&git.progress),
        held: Rc::clone(&shared.messaging.held),
        recaps: Rc::clone(&shared.messaging.recaps),
        verifiers: Rc::new(spawns.verifiers.clone()),
        launches: launches.clone(),
        owed: Rc::new(spawns.owed.clone()),
        failures: launches,
        reports: shared.reports.clone(),
    }
}

impl SessionWindows for MainPage {
    /// The core ends with its last window.
    fn is_closed(&self) -> bool {
        false
    }

    fn broadcast(&self, channel: &str, values: &[Value]) {
        self.pushes.send_on(channel, values);
    }

    fn send(&self, channel: &str, values: &[Value]) {
        self.pushes.send_on(channel, values);
    }
}

/// A window joins the terminals by itself (`Role::Terminals`), so there is no port to send it.
struct OwnLines;

impl PagePorts for OwnLines {
    fn is_there(&self, _page: u64) -> bool {
        true
    }

    fn post(&self, _page: u64) -> std::result::Result<(), Failure> {
        Ok(())
    }

    fn report_failure(&self) {}
}

/// What a launch printed last, as the session manager reads it.
struct Printed(Rc<SessionManager>);

impl LaunchOutputs for Printed {
    fn is_conversation_missing(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, std::result::Result<bool, Failure>> {
        let reading = self.0.launch_output_class(session_id);
        Box::pin(async move { Ok(reading.await == Some(LaunchOutputClass::ConversationMissing)) })
    }
}

/// What stops with an agent that idled too long.
struct Idling {
    workflows: WorkflowsLater,
    typing: Rc<TerminalSubmitScheduler>,
    passes: Rc<TurnEndPasses>,
    stop_scripts: Rc<StopScripts>,
}

impl IdleTasks for Idling {
    fn is_under_recovery(&self, task_id: &str) -> bool {
        WorkflowHolds::is_under_recovery(&self.workflows, task_id)
    }

    fn is_waiting_at_limit(&self, session_id: &str) -> bool {
        let workflows = self.workflows.made();
        workflows.is_some_and(|workflows| workflows.is_waiting_at_limit(session_id))
    }

    fn cancel_typing(&self, task_id: &str) {
        self.typing.cancel(task_id);
    }

    fn supersede_deliveries(&self, task_id: &str) {
        self.passes.supersede_deliveries(task_id);
    }

    fn start_parked_stop(&self, project_id: &str, task_id: &str) {
        self.stop_scripts.start_parked(project_id, task_id);
    }
}
