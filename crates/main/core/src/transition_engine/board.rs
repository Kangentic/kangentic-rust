//! The columns, the backlog, the imports and the end of a task, and the messages about them.

use std::io;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_artifacts::service::LocalArtifacts;
use kangentic_boards_gitlab::GitLabAccounts;
use kangentic_boards_import_script::{ScriptsHere, UsersShell};
use kangentic_boards_registry::board_registry::BoardRegistry;
use kangentic_config::databases::Databases;
use kangentic_database::SystemStamps;
use kangentic_design_serve::DesignServes;
use kangentic_git_worktrees::worktrees::Worktrees;
use kangentic_ipc_handlers::attachments::{AttachmentOpener, SystemAttachmentOpener};
use kangentic_ipc_handlers::backlog::outside::{AgentStarts, IssueServers, SettingsWithSources};
use kangentic_ipc_handlers::backlog::{BacklogMessages, ImportParts, Promotions};
use kangentic_ipc_handlers::board::BoardMessages;
use kangentic_ipc_handlers::register_all::messages::BoardConnections;
use kangentic_ipc_handlers::register_all::send_to_renderer::PushLog;
use kangentic_ipc_handlers::sessions::auto_spawn_reconcile::AutoSpawnReconcile;
use kangentic_ipc_handlers::sessions::session_metrics::{SessionMetrics, SessionMetricsParts};
use kangentic_ipc_handlers::sessions::session_reconcile::{
    SessionReconcile, SessionReconcileParts,
};
use kangentic_ipc_handlers::tasks::git_stats_capture::{GitStatsCapture, GitStatsParts};
use kangentic_ipc_handlers::tasks::strategy_propagation::StrategyPropagation;
use kangentic_ipc_handlers::tasks::task_lifecycle_lock::TaskLifecycleLocks;
use kangentic_ipc_handlers::tasks::task_runtime_override::TaskSettings;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::ProjectVerifiers;
use kangentic_ipc_task_lifecycle::cleanup::leftover_process_reports::{
    LeftoverProcessReports, REPORT_MAX_WAIT, REPORT_QUIET,
};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::{
    AccountStops, DoneRemovalRetries, TaskCleanup,
};
use kangentic_ipc_task_lifecycle::cleanup::task_delete::TaskDeletion;
use kangentic_ipc_task_lifecycle::files::open_path::PathOpener;
use kangentic_ipc_task_lifecycle::tasks::task_windows::TaskWindows;
use kangentic_ipc_task_lifecycle::worktrees::task_git::TaskGit;
use kangentic_retrieval_index::worker::calls::RetrievalCalls;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_workflows::AgentEfforts;
use serde_json::Value;

use crate::agent::spawns::StartSide;
use crate::agent::starting::Starting;
use crate::artifacts::local_artifacts;
use crate::boards::import_scripts::UsersBrowser;
use crate::boards::imports::Imports;
use crate::desk::Desk;
use crate::git::GitSide;
use crate::pty::spawn_helper::spawn_helper;
use crate::shared::{OnTheDesk, Shared};
use kangentic_browser_window_panes::outside::DraftsOfPanes;
use kangentic_pty_session_access::sessions::SessionsAfar;

/// The board and what a task leaves behind, made once for the whole app.
pub struct BoardSide {
    pub board: Rc<BoardMessages>,
    pub backlog: Rc<BacklogMessages>,
    pub settings: Rc<TaskSettings>,
    pub connections: Rc<BoardConnections>,
    /// What takes a task away, for every part that does.
    pub deletion: Rc<TaskDeletion>,
    pub boards: Arc<BoardRegistry>,
    /// Where the artifacts of every task are kept.
    pub artifacts: LocalArtifacts,
    /// The builds of designs that run.
    pub serves: DesignServes,
    /// What a session used.
    pub metrics: Rc<SessionMetrics>,
    /// What a task's branch changed.
    pub churn: Rc<GitStatsCapture>,
}

impl BoardSide {
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        git: &GitSide,
        starts: &StartSide,
        index: Arc<dyn RetrievalCalls>,
        (serves, drafts): (DesignServes, DraftsOfPanes),
        (starting, sessions): (&Starting, Option<SessionsAfar>),
    ) -> io::Result<Self> {
        let scripts = ScriptsHere {
            shells: sessions.map(|sessions| Arc::new(sessions) as Arc<dyn UsersShell>),
            spawn_helper,
            off_main: Arc::clone(&starting.off_main),
        };
        let browser = UsersBrowser(desk.window.clone());
        let imports = Imports::new(
            &git.clients,
            desk.databases.paths().guard(),
            &desk.hosts,
            browser,
            scripts,
        );
        let imports = imports.map_err(io::Error::other)?;
        let churn = GitStatsCapture::new(GitStatsParts {
            git: Rc::new(git.worktrees.git().clone()),
            repos: shared.repos(),
            reports: shared.reports.clone(),
            background: Rc::new(OnTheDesk),
            timers: Rc::clone(&desk.timers),
        });
        let passes = Rc::clone(&shared.messaging.passes);
        let metrics = session_metrics(desk, shared, index);
        let settings = task_settings_of(desk, shared, (&churn, &metrics), &starts.git);
        let artifacts = local_artifacts(&git.worktrees, desk.hosts.project_hosts());
        let deletion = Rc::new(deletion(
            desk,
            shared,
            &git.worktrees,
            Rc::clone(&churn),
            &artifacts,
            drafts,
        ));
        let agents = &shared.agents;
        let window = Rc::new(shared.window.clone());
        let locks = Rc::new(shared.locks.clone());
        let opener: Rc<dyn AttachmentOpener> = Rc::new(SystemAttachmentOpener {
            opener: PathOpener {
                shell: Rc::new(shared.desktop.clone()),
                timers: Rc::clone(&desk.timers),
                background: Rc::new(OnTheDesk),
                reports: shared.reports.clone(),
            },
            files: Arc::new(SystemFiles),
            platform: Platform::current(),
            temp_folder: starting.temp_directory.as_str().into(),
        });
        let propagation = StrategyPropagation {
            auto_spawn: AutoSpawnReconcile {
                sessions: Rc::clone(&agents.restarted),
                repos: shared.repos(),
                reconcile: settings.reconcile.clone(),
                locks: locks.clone(),
                starts: Rc::clone(&agents.starts),
                typed: Rc::clone(&agents.typed),
                passes: Rc::clone(&passes),
                window: window.clone(),
                reports: shared.reports.clone(),
                background: Rc::new(OnTheDesk),
            },
            settings: settings.clone(),
            window: window.clone(),
            background: Rc::new(OnTheDesk),
            timers: Rc::clone(&desk.timers),
        };
        let board = BoardMessages {
            repos: shared.repos(),
            announcer: shared.announcer(),
            opener: Rc::clone(&opener),
            files: Rc::new(desk.board_files.clone()),
            settings: Arc::new(desk.configs.clone()),
            propagation,
            plan_approvals: Rc::clone(&agents.plan_approvals),
            reruns: Rc::clone(&agents.reruns),
            windows: window.clone(),
        };
        let backlog = BacklogMessages {
            repos: shared.repos(),
            announcer: shared.announcer(),
            opener,
            locks,
            promotions: Promotions::default(),
            starts: Rc::new(AgentStarts {
                spawns: starts.spawns(),
                git: starts.git.clone(),
            }),
            ends: deletion.clone(),
            pull_requests: Rc::new(git.links.clone()),
            window,
            push_log: Rc::new(NoPushLog),
            workflows: Rc::new(shared.workflows.clone()),
            typed_messages: Rc::clone(&agents.typed),
            deliveries: passes,
            servers: Rc::new(GitLabServers(git.clients.gitlab.clone())),
            background: Rc::new(OnTheDesk),
            import: ImportParts {
                boards: Arc::clone(&imports.boards),
                parsers: imports.parsers,
                overrides: Arc::new(SettingsWithSources(Arc::new(desk.configs.clone()))),
                clock: git.clients.services.clock.clone(),
                imported: Arc::<Databases>::clone(&desk.databases),
                settings: Rc::new(shared.settings.clone()),
            },
            reconciles: TaskLifecycleLocks::default(),
        };
        Ok(Self {
            board: Rc::new(board),
            backlog: Rc::new(backlog),
            settings: Rc::new(settings),
            connections: Rc::new(imports.connections),
            deletion,
            boards: imports.boards,
            artifacts,
            serves,
            metrics,
            churn,
        })
    }
}

fn session_metrics(
    desk: &Desk,
    shared: &Shared,
    index: Arc<dyn RetrievalCalls>,
) -> Rc<SessionMetrics> {
    let agents = &shared.agents;
    SessionMetrics::new(SessionMetricsParts {
        sessions: Rc::clone(&agents.metered),
        repos: shared.repos(),
        agents: Rc::clone(&agents.transcripts),
        worker: index,
        efforts: Rc::new(AgentEfforts::default()),
        reports: shared.reports.clone(),
        background: Rc::new(OnTheDesk),
        timers: Rc::clone(&desk.timers),
    })
}

/// What changes the settings of a task whose agent runs.
fn task_settings_of(
    desk: &Desk,
    shared: &Shared,
    (churn, metrics): (&Rc<GitStatsCapture>, &Rc<SessionMetrics>),
    task_git: &TaskGit,
) -> TaskSettings {
    let agents = &shared.agents;
    let profiles = Rc::clone(&task_git.profiles);
    let reconcile = SessionReconcile::new(SessionReconcileParts {
        sessions: Rc::clone(&agents.restarted),
        repos: shared.repos(),
        metrics: Rc::clone(metrics),
        churn: Rc::clone(churn),
        board: Rc::new(shared.settings.clone()),
        profiles: profiles.clone(),
        settings: Rc::new(shared.settings.clone()),
        browser: Rc::clone(&agents.browser_holds),
        progress: Rc::clone(&task_git.progress),
        resumes: Rc::clone(&agents.resumes),
        verifiers: ProjectVerifiers {
            repos: shared.repos(),
            agents: Rc::clone(&agents.agents),
            timers: Rc::clone(&desk.timers),
        },
        messages: Rc::clone(&agents.background_messages),
        reports: shared.reports.clone(),
    });
    TaskSettings {
        sessions: Rc::clone(&agents.restarted),
        repos: shared.repos(),
        profiles,
        agents: Rc::clone(&agents.agents),
        reconcile,
        recaps: Rc::clone(&shared.messaging.recaps),
        locks: Rc::new(shared.locks.clone()),
        announcer: shared.announcer(),
    }
}

/// What takes a task away: its terminal, its worktree and branch, its files and its row.
fn deletion(
    desk: &Desk,
    shared: &Shared,
    worktrees: &Worktrees,
    churn: Rc<GitStatsCapture>,
    artifacts: &LocalArtifacts,
    drafts: DraftsOfPanes,
) -> TaskDeletion {
    let platform = Platform::current();
    let agents = &shared.agents;
    let trees = Rc::new(worktrees.clone());
    let cleanup = TaskCleanup {
        repos: shared.repos(),
        settings: Rc::new(shared.settings.clone()),
        agents: Rc::clone(&agents.agents),
        accounts: Rc::new(AccountStops(Arc::clone(&agents.accounts))),
        disk: SessionDisk {
            files: Arc::new(SystemFiles),
            platform,
        },
        stop_scripts: Rc::clone(&agents.stop_scripts),
        previews: desk.developer.previews(),
        sessions: Rc::clone(&agents.cleanup),
        design_agents: Rc::clone(&agents.design_agents),
        drafts: Rc::new(drafts),
        windows: TaskWindows {
            pop_outs: shared.pop_outs.clone(),
            browsers: Rc::clone(&agents.task_browsers),
            reports: shared.reports.clone(),
        },
        main_window: Rc::new(shared.window.clone()),
        leftovers: LeftoverProcessReports::new(
            Rc::clone(&desk.timers),
            Rc::new(SystemStamps),
            shared.reports.clone(),
            REPORT_QUIET,
            REPORT_MAX_WAIT,
        ),
        worktrees: trees.clone(),
        folders: trees,
        locks: Rc::new(shared.locks.clone()),
        churn,
        timers: Rc::clone(&desk.timers),
        background: Rc::new(OnTheDesk),
        platform,
        reports: shared.reports.clone(),
        app: Rc::new(shared.running.clone()),
        retries: Rc::new(DoneRemovalRetries::default()),
    };
    TaskDeletion {
        cleanup,
        artifacts: Rc::new(artifacts.clone()),
        asked: Rc::new(desk.configs.clone()),
        workflows: Rc::new(shared.workflows.clone()),
        global: Rc::new(Arc::clone(&desk.databases)),
        dev_ports: Arc::clone(&desk.dev_ports),
        home_links: Arc::clone(&desk.home_links),
    }
}

/// The original writes down each push for its developers' tools.
pub struct NoPushLog;

impl PushLog for NoPushLog {
    fn record(&self, _channel: &str, _values: Vec<Value>, _is_dropped: bool) {}
}

/// `issue-link-servers.ts`
pub struct GitLabServers(pub GitLabAccounts);

impl IssueServers for GitLabServers {
    fn known(&self) -> IssueLinkServers {
        IssueLinkServers {
            gitlab: self.0.connected_sites().into_iter().collect(),
        }
    }

    fn ready(&self) -> LocalBoxFuture<'static, IssueLinkServers> {
        let servers = Self(self.0.clone());
        Box::pin(async move {
            servers.0.warm().await;
            servers.known()
        })
    }
}
