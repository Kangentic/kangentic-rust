//! The projects in the sidebar: how one is made, opened, moved to another folder and deleted, and which of their tasks
//! are paused.
//!
//! An opened project brings its own things in order as in the original. What starts or brings back an agent
//! is one of `AgentParts`. Every folder is one of the test projects: [`AppProjects`] gives out no other, and none is written.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::project_context::AppAgents;
use kangentic_analytics::analytics::usage::OnboardingMilestone;
use kangentic_analytics::outside as analytics;
use kangentic_artifacts::artifacts::design_agent::DesignAgents;
use kangentic_automations::ChokepointReports;
use kangentic_automations::app::Reports as _;
use kangentic_config::config::{
    BoardConfigManager, ConfigManager, DiscoveredContextWindow, RuntimeSettings, app_config,
};
use kangentic_config::platform::StayAwake;
use kangentic_database::Stamps as _;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{ProjectGroupRepository, RepositoryError, WorkflowRepository};
use kangentic_diagnostics::crashes::crash_capture::MainFailure;
use kangentic_git_core::error::Cause;
use kangentic_git_worktrees::git::git_fetch_scheduler::{AutoFetchApp, GitFetchScheduler};
use kangentic_i18n::Text;
use kangentic_ipc_handlers::command_terminals::CommandTerminals;
use kangentic_ipc_handlers::project_boards::{
    AnnouncedBoards, AppBoardTasks, ProjectBoardMessageParts, ProjectBoardMessages,
};
use kangentic_ipc_handlers::register_all::ipc_context::IpcContext;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_handlers::sessions::sessions_in_app::AppTaskSessions;
use kangentic_ipc_session_handlers::ssh_hosts::{AppHostedProjects, HostProjects};
use kangentic_ipc_task_handlers::app::MainThread;
use kangentic_ipc_task_handlers::projects::directory_move::{DirectoryMover, FolderRenames};
use kangentic_ipc_task_handlers::projects::project_paused_tasks::{
    PausedTaskMessages, PausedTaskParts,
};
use kangentic_ipc_task_handlers::projects::project_relocate::{
    AppRelocatedFolders, ProjectRelocation, RelocatingApp,
};
use kangentic_ipc_task_handlers::projects::{
    AppDeletedParts, AppHosts, AppOpenedParts, AppProjectBoard, AppProjectGit, AppRecovery,
    OpenedProjects, ProjectHosts, ProjectMessages, ProjectParts, ProjectRows, ProjectSweeps,
    ShownProject as _, ToolBreakdownReplays,
};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::ProjectVerifiers;
use kangentic_ipc_task_lifecycle::app::{Failure, FixedTags, OpenProject as _};
use kangentic_ipc_task_lifecycle::messages::auto_command_outcome::AutoCommandOutcomes;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::OwedMessages;
use kangentic_ipc_task_lifecycle::projects::hide_project::{HideProject, ProjectWork};
use kangentic_ipc_task_lifecycle::projects::project_create::{
    InstalledDesignAgent, NewProjects, ProjectCreation, ProjectMcpConfig, RemoteProjects,
    UsageCounts,
};
use kangentic_ipc_task_lifecycle::projects::project_entry_search::{
    DiskFolders, EntrySearchParts, OffMainGit, ProjectEntrySearch,
};
use kangentic_ipc_task_lifecycle::projects::project_folder_removal::{
    ProjectDeletions, ProjectFolderRemover, SentReports, WorktreeFolders,
};
use kangentic_ipc_task_lifecycle::worktrees::spare_worktrees::SpareSweeps;
use kangentic_pr::refresh_scheduler::PrRefreshScheduler;
use kangentic_project_boards::{ProjectBoardParts, ProjectBoardService, ProjectBoardsTracker};
use kangentic_retrieval_index::retrieval_service::RetrievalService;
use kangentic_retrieval_index::worker::calls::{CallTimeout, call};
use kangentic_retrieval_index::worker::retrieval_client::RetrievalClient;
use kangentic_retrieval_worker::worker::requests::ReplayToolBreakdowns;
use kangentic_shared_types::{
    Number, Project, ProjectCreateInput, ProjectGroup, ProjectGroupCreateInput,
    ProjectMoveProgress, ProjectRelocateMode, ipc,
};
use kangentic_startup::updater::AutoUpdateSetting;
use kangentic_transition_engine::cleanup::cleanup_worktrees::ProjectWorktrees;
use kangentic_transition_engine::cleanup::resource_cleanup::{
    CleanupMemory, ReadWorkflow, Uploads,
};
use kangentic_workflows::Workflows;
use serde_json::json;
use tokio::sync::mpsc;

use super::desk::Desk;
use super::developer::Developer;
use super::git::NoUsage;
use super::outside::Log;
use super::shared::{AppProjects, Found, OnTheDesk, OpenNow, Shared, ShownEverywhere};
use kangentic_ipc_handlers::issue_links::issue_titles;
use kangentic_ipc_task_handlers::sessions::session_pause::{PauseOptions, SessionPauses};
use kangentic_shared_types::SuspendedBy;
use kangentic_window::pushes::Pushes;

use super::agent::agents::AgentSide;
use super::boards::issue_links::issue_host;
use super::ipc::session_messages::{pauses, task_sessions};
use super::transition_engine::parts::Sides;

/// The projects, made once for the whole app.
pub struct ProjectSide {
    pub messages: Rc<ProjectMessages>,
    pub paused: Rc<PausedTaskMessages>,
    pub boards: Rc<ProjectBoardMessages>,
    pub work: ProjectWorkers,
    /// What the hosts do with the projects on them.
    pub of_hosts: Rc<HostProjects>,
    deletions: ProjectDeletions,
}

/// What works on the open project by itself, and takes up a setting once it is saved.
#[derive(Clone)]
pub struct ProjectWorkers {
    pub fetches: GitFetchScheduler,
    pub pull_requests: PrRefreshScheduler,
    pub runtime: Rc<dyn RuntimeSettings>,
}

impl ProjectSide {
    pub fn new(desk: &Desk, shared: &Shared, context: &Rc<IpcContext>, sides: &Sides<'_>) -> Self {
        let paused = Rc::new(paused_tasks_of(desk, shared));
        let telling = Rc::clone(&paused);
        shared.board.listen(move |_, _| telling.board_changed());
        let boards = Rc::new(boards_of(desk, shared, sides));
        let work = ProjectWorkers {
            fetches: GitFetchScheduler::new(
                sides.git.worktrees.clone(),
                Arc::new(FetchedProject {
                    open: desk.open_now.clone(),
                    configs: desk.configs.clone(),
                }),
            ),
            pull_requests: PrRefreshScheduler::new(sides.git.links.clone()),
            runtime: Rc::clone(&shared.agents.runtime),
        };
        let deletions = ProjectDeletions::new(Platform::current());
        let parts = parts(
            desk,
            shared,
            context,
            sides,
            work.clone(),
            deletions.clone(),
        );
        let hiding = HideProject {
            work: Rc::clone(&parts.work),
            pull_requests: Rc::clone(&parts.pull_requests),
            sessions: Rc::clone(&shared.agents.sessions),
            open: Rc::new(ShownEverywhere {
                context: Rc::clone(context),
                open: desk.open_now.clone(),
            }),
            windows: parts.windows.clone(),
            expired: Rc::clone(&parts.expired),
            reports: Rc::clone(&parts.reports),
        };
        let messages = ProjectMessages::new(parts);
        Self {
            deletions,
            of_hosts: Rc::new(HostProjects {
                projects: Rc::new(AppHostedProjects {
                    messages: messages.clone(),
                    rows: Rc::new(shared.projects.clone()),
                    hiding,
                }),
                repos: shared.repos(),
                sessions: Rc::clone(&shared.agents.sessions),
                window: Rc::new(shared.window.clone()),
                background: Rc::new(OnTheDesk),
            }),
            messages: Rc::new(messages),
            paused,
            boards,
            work,
        }
    }
}

fn paused_tasks_of(desk: &Desk, shared: &Shared) -> PausedTaskMessages {
    let pushes = desk.pushes.clone();
    PausedTaskMessages::new(PausedTaskParts {
        databases: Arc::clone(&desk.databases),
        sessions: Rc::clone(&shared.agents.sessions),
        window: Rc::new(shared.window.clone()),
        send: Rc::new(move |paused| {
            pushes.send_on(ipc::PROJECT_PAUSED_TASKS_CHANGED, &[json!(paused)])
        }),
        timers: Rc::clone(&desk.timers),
        reports: shared.reports.clone(),
    })
}

/// The boards of all projects, and who says that they changed.
fn boards_of(desk: &Desk, shared: &Shared, sides: &Sides<'_>) -> ProjectBoardMessages {
    let (projects, pushes) = (shared.projects.clone(), desk.pushes.clone());
    let sessions = Rc::clone(&shared.agents.of_workflows);
    let tasks = AppBoardTasks {
        has_agent: Rc::new(move |task_id| sessions.has_live_or_starting(task_id)),
        workflows: Rc::clone(&sides.workflows.workflows),
        deletion: Rc::clone(&sides.board.deletion),
        announcer: shared.announcer(),
    };
    let boards = ProjectBoardMessages::new(ProjectBoardMessageParts {
        service: ProjectBoardService::new(ProjectBoardParts {
            projects: Arc::new(projects.clone()),
            databases: Arc::clone(&desk.databases),
            files: desk.board_files.clone(),
            announcer: Rc::new(AnnouncedBoards(shared.announcer())),
            tasks: Rc::new(tasks),
        }),
        tracker: Rc::new(ProjectBoardsTracker::new(Arc::clone(&desk.databases))),
        project_ids: Rc::new(move || {
            let projects = projects.rows(|projects| projects.list())?;
            Ok(projects.into_iter().map(|project| project.id).collect())
        }),
        sessions: Rc::clone(&shared.agents.sessions),
        window: Rc::new(shared.window.clone()),
        app: Rc::new(shared.running.clone()),
        send: Rc::new(move |boards| pushes.send_on(ipc::PROJECT_BOARDS_CHANGED, &[boards])),
        timers: Rc::clone(&desk.timers),
        background: Rc::new(OnTheDesk),
        reports: Arc::new(Log),
    });
    let telling = boards.clone();
    shared
        .board
        .listen(move |project_id, _| telling.boards_changed(project_id));
    // The files are applied on a thread of their own.
    let (told, mut applied) = mpsc::unbounded_channel::<String>();
    desk.board_files.on_applied(Arc::new(move |project_id| {
        // Fails only while the core ends.
        let _ = told.send(project_id.to_owned());
    }));
    let telling = boards.clone();
    tokio::task::spawn_local(async move {
        while let Some(project_id) = applied.recv().await {
            telling.boards_changed(&project_id);
        }
    });
    boards
}

impl ProjectSide {
    /// Makes a project out of a folder, for an agent that asks for one.
    pub fn creation(&self, desk: &Desk, shared: &Shared, known: &AgentSide) -> ProjectCreation {
        creation(desk, shared, known, &self.deletions)
    }
}

/// `ProjectMcpConfig` of the open project's tool server.
pub fn tools_file(shared: &Shared, context: &Rc<IpcContext>) -> ProjectMcpConfig {
    ProjectMcpConfig {
        settings: Rc::new(shared.settings.clone()),
        tools: context.clone(),
        files: Arc::new(SystemFiles),
        reports: shared.reports.clone(),
        platform: Platform::current(),
    }
}

/// What makes a project. `deletions` is the one that also takes projects away.
fn creation(
    desk: &Desk,
    shared: &Shared,
    known: &AgentSide,
    deletions: &ProjectDeletions,
) -> ProjectCreation {
    let projects = Rc::new(shared.projects.clone());
    ProjectCreation {
        projects: projects.clone(),
        new_projects: projects.clone(),
        databases: projects,
        settings: Rc::new(shared.settings.clone()),
        overrides: Rc::new(desk.configs.clone()),
        agents: Rc::clone(&shared.agents.agents),
        first_design_agent: Rc::new(InstalledDesignAgent {
            projects: Arc::new(shared.projects.clone()),
            settings: Arc::new(shared.settings.clone()),
            agents: Arc::new(AppAgents(Arc::clone(&known.registry))),
            hosting: desk.hosts.get(),
        }),
        remote: desk
            .hosts
            .get()
            .map(|_| Rc::new(desk.hosts.clone()) as Rc<dyn RemoteProjects>),
        deletions: deletions.clone(),
        counts: Rc::new(NoUsage),
        files: Arc::new(SystemFiles),
        platform: Platform::current(),
    }
}

fn parts(
    desk: &Desk,
    shared: &Shared,
    context: &Rc<IpcContext>,
    sides: &Sides<'_>,
    workers: ProjectWorkers,
    deletions: ProjectDeletions,
) -> ProjectParts {
    let platform = Platform::current();
    let Sides {
        git,
        agents: known,
        board,
        search,
        workflows,
        ..
    } = *sides;
    let agents = &shared.agents;
    let projects = Rc::new(shared.projects.clone());
    let window = Rc::new(shared.window.clone());
    let shown = Rc::new(ShownEverywhere {
        context: Rc::clone(context),
        open: desk.open_now.clone(),
    });
    let spares = SpareSweeps {
        pool: Rc::new(git.spares.clone()),
        background: Rc::new(OnTheDesk),
        reports: shared.reports.clone(),
    };
    let ProjectWorkers {
        fetches,
        pull_requests,
        runtime,
    } = workers;
    let work = Rc::new(WorkOnProjects {
        workflows: Rc::clone(&workflows.workflows),
        fetches: fetches.clone(),
        index: Arc::clone(&search.index),
        board_files: desk.board_files.clone(),
        opened: context.opened.clone(),
        terminals: sides.terminals.map(|side| Rc::clone(&side.terminals)),
        pauses: sides.live.map(|live| {
            pauses(
                shared,
                live,
                task_sessions(shared, &board.settings.reconcile),
            )
        }),
        design_agents: sides.designs.map(|side| Arc::clone(&side.agents)),
    });
    let cleanup = board.deletion.cleanup.clone();
    let reports_sent = Rc::new(Told(shared.reports.clone()));
    let relocation = ProjectRelocation {
        platform,
        open: shown.clone(),
        window: window.clone(),
        sessions: agents.of_projects.clone(),
        tasks: Rc::new(AppTaskSessions {
            locks: shared.locks.clone(),
            reconcile: board.settings.reconcile.clone(),
        }),
        resumes: shared.resumes.clone(),
        repos: shared.repos(),
        work: work.clone(),
        folders: Rc::new(AppRelocatedFolders {
            disk: Arc::new(SystemFiles),
            mover: DirectoryMover {
                renames: FolderRenames {
                    disk: Arc::new(SystemFiles),
                },
                worktrees: git.worktrees.clone(),
                clock: Arc::new(SystemClock),
            },
            deletions: deletions.clone(),
            diffs: git.watcher.clone(),
            worktrees: git.worktrees.clone(),
            spares: spares.clone(),
            databases: Arc::clone(&desk.databases),
        }),
        app: Rc::new(MovedProject {
            projects: shared.projects.clone(),
            shown: Rc::clone(&shown),
            opened: context.opened.clone(),
            pushes: desk.pushes.clone(),
        }),
        agents: Rc::new(known.registry.as_ref().clone()),
        reports: shared.reports.clone(),
        background: Rc::new(OnTheDesk),
    };
    let calls = search.calls.clone();
    ProjectParts {
        platform,
        files: Arc::new(SystemFiles),
        rows: projects,
        shown,
        window: window.clone(),
        sessions: Rc::clone(&agents.of_projects),
        repos: shared.repos(),
        soft: Arc::clone(&desk.soft),
        creation: creation(desk, shared, known, &deletions),
        relocation,
        deletions,
        remover: ProjectFolderRemover {
            folders: Rc::new(WorktreeFolders {
                worktrees: git.worktrees.clone(),
                reaper: Arc::clone(&git.reaper),
            }),
            reports: reports_sent.clone(),
            app: Rc::new(shared.running.clone()),
            timers: Rc::clone(&desk.timers),
            platform,
        },
        search: ProjectEntrySearch::new(EntrySearchParts {
            git: Rc::new(OffMainGit {
                off_main: Arc::clone(&git.off_main),
                timers: Rc::clone(&desk.timers),
            }),
            folders: Rc::new(DiskFolders(Arc::new(SystemFiles))),
            timers: Rc::clone(&desk.timers),
            platform,
        }),
        mcp: tools_file(shared, context),
        git: Rc::new(AppProjectGit {
            worktrees: git.worktrees.clone(),
            spares: spares.clone(),
            off_main: Arc::clone(&git.off_main),
            files: Arc::new(SystemFiles),
            platform,
        }),
        board: Rc::new(AppProjectBoard {
            board: desk.board_files.clone(),
            window: Arc::new(desk.pushes.clone()),
        }),
        agents: Rc::new(known.registry.as_ref().clone()),
        work,
        pull_requests: Rc::new(pull_requests.clone()),
        deleted: Rc::new(AppDeletedParts {
            workflows: Rc::clone(&workflows.workflows),
            cleanup: cleanup.clone(),
            index: calls.clone(),
            databases: Arc::clone(&desk.databases),
        }),
        started: Rc::new(AppOpenedParts {
            disk: Arc::new(SystemFiles),
            platform,
            runtime,
            settings: desk.configs.clone(),
            pull_requests,
            fetches,
            index: Arc::clone(&search.index),
            usage: Arc::clone(&git.usage),
            boot_work: {
                let boot = Rc::clone(&desk.boot);
                Rc::new(move |work| {
                    let tracked = boot.track_work();
                    tokio::task::spawn_local(async move {
                        work.await;
                        drop(tracked);
                    });
                })
            },
            uncaught: {
                let pushes = desk.pushes.clone();
                Rc::new(move |error| {
                    tracing::error!("[PROJECT_OPEN] {error}");
                    pushes.core_failed(MainFailure::UnhandledRejection, &error.to_string());
                })
            },
        }),
        opened: context.opened.clone(),
        passes: Rc::new(AppRecovery {
            agents: Rc::clone(&agents.passes),
            sweeps: sweeps(desk, shared, sides),
            databases: Arc::clone(&desk.databases),
            spares,
            board: desk.board_files.clone(),
            settings: desk.configs.clone(),
            issue_titles: issue_titles(issue_host(desk, git, board), Arc::clone(&desk.databases)),
            replays: replays(calls),
        }),
        terminals: Rc::clone(&agents.terminal_restores),
        hosted_terminals: Rc::clone(&agents.hosted_terminals),
        hosts: desk.hosts.get().map(|hosting| {
            Rc::new(AppHosts {
                hosting,
                admin: desk.hosts.admin(),
                databases: Arc::clone(&desk.databases),
                dev_ports: Arc::clone(&desk.dev_ports),
                failure_log: Arc::new(Log),
            }) as Rc<dyn ProjectHosts>
        }),
        held: Rc::clone(&shared.messaging.held),
        owed: Rc::new(OwedMessages {
            repos: shared.repos(),
            sessions: Rc::clone(&agents.sessions),
            outcomes: AutoCommandOutcomes {
                repos: shared.repos(),
                window,
                reports: shared.reports.clone(),
            },
            sent_runs: Rc::clone(&shared.sent_runs),
            messages: Rc::clone(&agents.background_messages),
        }),
        verifiers: Rc::new(ProjectVerifiers {
            repos: shared.repos(),
            agents: Rc::clone(&agents.agents),
            timers: Rc::clone(&desk.timers),
        }),
        windows: cleanup.windows,
        expired: Rc::clone(&shared.expired),
        announcer: Rc::new(shared.announcer()),
        app: Rc::new(shared.running.clone()),
        background: Rc::new(OnTheDesk),
        reports: shared.reports.clone(),
        sent_reports: reports_sent,
        translate: Text::show,
    }
}

/// What brings a project's folders in order. It finds no process of an earlier run, because it asks `NoAgents` for them.
fn sweeps(desk: &Desk, shared: &Shared, sides: &Sides<'_>) -> ProjectSweeps {
    let worktrees = &sides.git.worktrees;
    let projects = shared.projects.clone();
    let workflows: ReadWorkflow = Rc::new(move |project_id, workflow_id| {
        let database = projects.databases.existing_project(project_id);
        let Some(connection) = database.map_err(|error| caught(&error))? else {
            return Ok(None);
        };
        WorkflowRepository::new(&connection, &SystemStamps, &Log)
            .get_by_id(workflow_id)
            .map_err(|error| caught(&error))
    });
    ProjectSweeps {
        main: MainThread {
            timers: Rc::clone(&desk.timers),
            spawn: Rc::new(|work| {
                tokio::task::spawn_local(work);
            }),
        },
        cleanup: sides.board.deletion.cleanup.clone(),
        worktrees: ProjectWorktrees {
            worktrees: worktrees.clone(),
            disk: Arc::new(SystemFiles),
        },
        git: worktrees.git().clone(),
        uploads: Uploads {
            files: Arc::new(analytics::SystemFiles),
            outside: Arc::new(worktrees.clone()),
            holds_folder: Arc::new(shared.phones.holds_upload()),
        },
        workflows,
        reports: Arc::new(Log),
        memory: Rc::new(CleanupMemory::new(SystemStamps.now())),
    }
}

fn replays(calls: RetrievalClient) -> ToolBreakdownReplays {
    Rc::new(move |sessions_dir, session_ids| {
        let request = ReplayToolBreakdowns {
            sessions_dir: sessions_dir.to_owned(),
            session_ids: session_ids.to_vec(),
        };
        let replaying = call(&calls, &request, CallTimeout::Never);
        Box::pin(async move { Ok(replaying.await?) })
    })
}

impl AppProjects {
    fn groups<T>(
        &self,
        work: impl FnOnce(&ProjectGroupRepository<'_>) -> Result<T, RepositoryError>,
    ) -> Found<T> {
        let global = self.databases.global().map_err(RepositoryError::from)?;
        Ok(work(&ProjectGroupRepository::new(&*global, &SystemStamps))?)
    }
}

impl ProjectRows for AppProjects {
    fn on_host(&self, host_id: &str) -> Found<Vec<Project>> {
        self.rows(|projects| projects.list_on_host(host_id))
    }

    fn last_opened(&self) -> Found<Option<Project>> {
        self.rows(|projects| projects.get_last_opened())
    }

    fn update_last_opened(&self, project_id: &str) -> Found<()> {
        self.rows(|projects| projects.update_last_opened(project_id))
    }

    fn delete(&self, project_id: &str) -> Found<()> {
        self.rows(|projects| projects.delete(project_id))
    }

    fn rename(&self, project_id: &str, name: &str) -> Found<Project> {
        self.rows(|projects| projects.rename(project_id, name))
    }

    fn set_default_agent(&self, project_id: &str, agent: &str) -> Found<Project> {
        self.rows(|projects| projects.set_default_agent(project_id, agent))
    }

    fn set_default_model(&self, project_id: &str, model: Option<&str>) -> Found<Project> {
        self.rows(|projects| projects.set_default_model(project_id, model))
    }

    fn set_default_effort(&self, project_id: &str, effort: Option<&str>) -> Found<Project> {
        self.rows(|projects| projects.set_default_effort(project_id, effort))
    }

    fn reorder(&self, project_ids: &[String]) -> Found<()> {
        self.rows(|projects| projects.reorder(project_ids))
    }

    fn set_group(&self, project_id: &str, group_id: Option<&str>) -> Found<()> {
        self.rows(|projects| projects.set_group(project_id, group_id))
    }

    fn groups(&self) -> Found<Vec<ProjectGroup>> {
        self.groups(|groups| groups.list())
    }

    fn create_group(&self, name: &str) -> Found<ProjectGroup> {
        let input = ProjectGroupCreateInput {
            name: name.to_owned(),
        };
        self.groups(|groups| groups.create(&input))
    }

    fn update_group(&self, group_id: &str, name: &str) -> Found<ProjectGroup> {
        self.groups(|groups| groups.update(group_id, name))
    }

    fn delete_group(&self, group_id: &str) -> Found<()> {
        self.groups(|groups| groups.delete(group_id))
    }

    fn reorder_groups(&self, group_ids: &[String]) -> Found<()> {
        self.groups(|groups| groups.reorder(group_ids))
    }

    fn set_group_collapsed(&self, group_id: &str, is_collapsed: bool) -> Found<()> {
        self.groups(|groups| groups.set_collapsed(group_id, is_collapsed))
    }
}

impl NewProjects for AppProjects {
    fn create(&self, input: &ProjectCreateInput) -> Result<Project, Failure> {
        self.check_folder(&input.path)?;
        Ok(self.rows(|projects| projects.create(input))?)
    }
}

/// The parts of the core that work on a project by themselves.
struct WorkOnProjects {
    workflows: Rc<Workflows>,
    fetches: GitFetchScheduler,
    index: Arc<RetrievalService>,
    board_files: BoardConfigManager,
    opened: OpenedProjects,
    /// Only with agents.
    terminals: Option<Rc<CommandTerminals>>,
    pauses: Option<SessionPauses>,
    design_agents: Option<Arc<DesignAgents>>,
}

impl ProjectWork for WorkOnProjects {
    fn pause_workflows<'a>(&'a self, project_id: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(self.workflows.pause_workflows_of_project(project_id))
    }

    fn end_workflow_agents<'a>(&'a self, project_id: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(self.workflows.end_agents_of_project(project_id))
    }

    fn end_design_agents<'a>(
        &'a self,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        let ending = self
            .design_agents
            .as_ref()
            .map(|agents| agents.end_of_project(project_id));
        Box::pin(async move {
            if let Some(ending) = ending {
                ending.await?;
            }
            Ok(())
        })
    }

    fn pause_task<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        let pausing = self.pauses.as_ref().map(|pauses| {
            let options = PauseOptions {
                project_id: Some(project_id),
                suspended_by: Some(SuspendedBy::System),
                ..PauseOptions::default()
            };
            pauses.pause(task_id, options)
        });
        Box::pin(async move {
            if let Some(pausing) = pausing {
                pausing.await?;
            }
            Ok(())
        })
    }

    fn stop_fetches(&self, project_id: &str) {
        self.fetches.stop(Some(project_id));
    }

    fn stop_retrieval(&self, project_id: &str) {
        self.index.stop(Some(project_id));
    }

    fn reconcile_embed_worker(&self) {
        self.index.reconcile_embed_worker();
    }

    fn detach_board_config(&self) {
        self.board_files.detach();
    }

    fn forget_that_it_was_opened(&self, project_id: &str) {
        self.opened.forget(project_id);
    }

    fn forget_command_terminal_restore(&self, project_id: &str) {
        if let Some(terminals) = &self.terminals {
            terminals.forget_restore(project_id);
        }
    }
}

/// Where a project is, for the rest of the core.
struct MovedProject {
    projects: AppProjects,
    shown: Rc<ShownEverywhere>,
    opened: OpenedProjects,
    pushes: Pushes,
}

impl RelocatingApp for MovedProject {
    fn update_path(&self, project_id: &str, new_path: &str) -> Result<Project, Failure> {
        self.projects.check_folder(new_path)?;
        Ok(self
            .projects
            .rows(|projects| projects.update_path(project_id, new_path))?)
    }

    fn set_open_path(&self, new_path: &str) {
        if let Some(project_id) = self.shown.id() {
            self.shown.show(&project_id, new_path);
        }
    }

    fn forget_recovery(&self, project_id: &str) {
        self.opened.forget_recovery(project_id);
    }

    fn move_progress(&self, progress: &ProjectMoveProgress) {
        self.pushes
            .send_on(ipc::PROJECT_MOVE_PROGRESS, &[json!(progress)]);
    }

    /// The port counts no use of anything.
    fn count_relocation(&self, _mode: ProjectRelocateMode) {}
}

impl UsageCounts for NoUsage {
    fn event(&self, _name: &str) {}

    fn milestone(&self, _milestone: OnboardingMilestone) {}
}

/// Reports, and says whether anything went out.
struct Told(Rc<ChokepointReports>);

impl SentReports for Told {
    fn report_and_tell(
        &self,
        source: &'static str,
        error: &Failure,
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) -> bool {
        let error = caught(&**error);
        self.0.report(source, &error, tags, detail_tags);
        error.was_sent()
    }
}

/// The project whose remotes are fetched.
struct FetchedProject {
    open: OpenNow,
    configs: ConfigManager,
}

impl AutoFetchApp for FetchedProject {
    fn current_project_id(&self) -> Option<String> {
        self.open.id()
    }

    fn is_auto_fetch_on(&self, project_path: &str) -> Result<bool, Cause> {
        let settings = self.configs.effective_config(Some(project_path.as_ref()));
        Ok(app_config(&settings).git.auto_fetch)
    }
}

/// The settings of the sessions have nobody here who keeps them.
#[derive(Default)]
pub struct NothingRuns {
    developer: Developer,
    auto_update: Rc<AutoUpdateSetting>,
    stay_awake: Arc<StayAwake>,
}

impl NothingRuns {
    pub fn new(desk: &Desk) -> Self {
        Self {
            developer: desk.developer.clone(),
            auto_update: Rc::clone(&desk.auto_update),
            stay_awake: Arc::clone(&desk.stay_awake),
        }
    }
}

impl RuntimeSettings for NothingRuns {
    fn set_max_concurrent(&self, _limit: Option<Number>) {}

    fn set_shell(&self, _shell: Option<&str>) {}

    fn set_idle_timeout(&self, _minutes: Number) {}

    fn hydrate_discovered_context_windows(&self, _windows: Vec<DiscoveredContextWindow>) {}

    fn apply_stay_awake(&self, on: bool) {
        self.stay_awake.apply_setting(on);
    }

    fn apply_auto_update(&self, on: bool) {
        self.auto_update.apply(on);
    }

    fn notify_devtools_refresh(&self) {
        self.developer.refresh();
    }
}

#[cfg(test)]
mod tests {
    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};

    use super::*;
    use crate::shared::Facts;

    /// Whether the build and its switches let reports out.
    struct Lets(bool);

    impl ErrorReports for Lets {
        fn report_handled_error(&self, _error: &Caught, _details: ReportDetails) -> bool {
            self.0
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    #[test]
    fn who_reports_hears_whether_it_went_out() {
        for lets_out in [true, false] {
            let reports = ChokepointReports::new(Arc::new(Lets(lets_out)), Rc::new(Facts));
            let told = Told(Rc::new(reports));
            let error: Failure = std::io::Error::other("the folder stays").into();
            let was_sent = told.report_and_tell("project", &error, &[("stage", "remove")], &[]);
            assert_eq!(was_sent, lets_out);
        }
    }
}
