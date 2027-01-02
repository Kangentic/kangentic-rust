//! The server that gives agents their tools, and what the page asks about it.
//!
//! The server is `AgentToolServer` of `kangentic-startup`, and the parts behind it are those the windows ask, so an agent
//! and a window change the same board. What needs a running agent is in `no_task_agents.rs`.
//!
//! It listens on `127.0.0.1` alone, unless the settings name another address.

use std::cell::OnceCell;
use std::error::Error;
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use jiff::tz::TimeZone;
use kangentic_agent_commands::app::{DesignGuide, TaskRemoval, ThisDisk};
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::project_context::{
    AccountSwitcherNow, AgentMessages, AppAccounts, AppAgents, AppCommandReports, AppCommands,
    AppFiles, AppMessages, AppOfProject, AppPullRequests, AppRows, AppTaskEnds, AppTaskServices,
    AppTools, CommandParts, ContextApp, ProjectContext, RequestResolvers, TaskServices,
    ToolCommands, ToolContexts, app_thread,
};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_core::server::connection_check::{ConnectionCheck, system_wsl};
use kangentic_agent_core::server::{AgentServerParts, CapturePlaces, McpServerAddress};
use kangentic_agent_core::server_start_failure::McpServerStartFailure;
use kangentic_agent_launch::running_work::ApprovalDeed;
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::reports::ToolReports;
use kangentic_agent_mcp_http::request::context::{
    CallFacts, CommandResponse, ProjectMove, ProjectMoveAsker,
};
use kangentic_agent_mcp_http::request::register_project::Registrations;
use kangentic_agent_mcp_http::tools::diagnostics_tools::Diagnostics;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_artifacts::artifacts::domain_report::ArtifactDomainReports;
use kangentic_browser_cdp::DiskShotFiles;
use kangentic_config::config::BoardConfigManager;
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;
use kangentic_dev_ports::LoopbackProbe;
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::memory::process_list::ProcessesOfTheApp;
use kangentic_ipc_handlers::backlog::outside::IssueServers as _;
use kangentic_ipc_session_handlers::app_thread as desk_thread;
use kangentic_ipc_session_handlers::task_parts::AppTaskStarts;
use kangentic_ipc_task_handlers::git::git_diff::GitDiffMessages;
use kangentic_ipc_task_handlers::mcp_server::{McpServerMessages, McpServerParts};
use kangentic_ipc_task_handlers::sessions::agents_in_app::AppConnectionChecks;
use kangentic_ipc_task_handlers::task_move::TaskMover;
use kangentic_ipc_task_lifecycle::app::{OpenProject as _, ToolServer};
use kangentic_ipc_task_lifecycle::projects::project_create::ProjectMcpConfig;
use kangentic_ipc_task_lifecycle::tasks::task_report::TaskReports;
use kangentic_mcp_server::EarlierServer;
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::{McpRelayServer, SystemRelayHttp};
use kangentic_pty_lifecycle::wsl::inherited_wslenv;
use kangentic_retrieval_index::retrieval_service::EmbedEngine as _;
use kangentic_shared_types::{McpConnectionFailure, ipc};
use kangentic_startup::files::{OwnAttachments, OwnFiles};
use kangentic_startup::program::ToolServerAddress;
use kangentic_startup::running::outside::ToolServer as _;
use kangentic_startup::running::tool_server::{AgentToolServer, Registered, caught_start_failure};
use kangentic_workflows::agent::agent_app::McpConnection;
use kangentic_workflows::app::Projects as _;
use serde_json::{Map, Value, json};
use tokio::sync::watch;
use tokio::time::Instant;

use super::conversations::ConversationSide;
use super::no_task_agents::{
    AgentlessServices, ChangedSettings, GuideForTools, MovesOfAgents, PortsOfTasks, WaitingMessages,
};
use super::owner_words::design_guide;
use super::steering::{SteeringFrom, SteeringSide};
use super::tools_here::{CoreItself, NewProjectsHere, ToolsHere};
use super::turn_ends::TurnEndSide;
use crate::accounts::AccountSide;
use crate::artifacts::ArtifactSide;
use crate::boards::issue_links::issue_host;
use crate::browser::browsers::BrowserSide;
use crate::desk::{Desk, DeskError, Result, priority_levels};
use crate::outside::{FoldersOfReports, Log, LogUntilQuit};
use crate::projects::ProjectSide;
use crate::pty::live::LiveAgents;
use crate::shared::{Facts, OnTheDesk, Shared};
use crate::transition_engine::board::GitLabServers;
use crate::transition_engine::parts::Sides;

/// The tool server, for the parts that are made before it. It has no address until it listens.
#[derive(Clone, Default)]
pub struct ServerLater(Rc<OnceCell<Rc<AgentToolServer>>>);

impl ServerLater {
    /// The first one given stays.
    pub fn is(&self, server: &Rc<AgentToolServer>) {
        let _ = self.0.set(Rc::clone(server));
    }

    /// Where the relay into a WSL distribution finds it.
    pub fn for_relay(&self) -> Option<McpRelayServer> {
        self.0.get()?.relay_server()
    }
}

impl ToolServer for ServerLater {
    fn connection(&self, project_id: &str) -> Option<McpConnection> {
        ToolServer::connection(&**self.0.get()?, project_id)
    }
}

/// The parts that the tools share with the windows.
pub struct SharedParts<'a> {
    pub sides: &'a Sides<'a>,
    pub projects: &'a ProjectSide,
    pub artifacts: &'a ArtifactSide,
    pub conversations: &'a ConversationSide,
    pub accounts: &'a AccountSide,
    pub browsers: &'a BrowserSide,
    pub diffs: &'a Rc<GitDiffMessages>,
    pub moves: &'a Rc<TaskMover>,
    /// `None` where no agent runs.
    pub turn_ends: Option<&'a TurnEndSide>,
    pub live: Option<&'a LiveAgents>,
}

/// The server and the check of its connection.
pub struct ToolSide {
    pub messages: Rc<McpServerMessages>,
    pub listening: Listening,
    /// `None` where no agent runs.
    pub steering: Option<SteeringSide>,
    /// The core as its own tools see it.
    #[cfg_attr(
        not(feature = "devtools"),
        expect(dead_code, reason = "only the tools for developers ask it")
    )]
    pub itself: Arc<CoreItself>,
    /// The commands of each project.
    #[cfg_attr(
        not(feature = "devtools"),
        expect(dead_code, reason = "only the tools for developers ask it")
    )]
    pub contexts: ToolContexts,
    /// The app as the tools have it, which the phones use too.
    pub app: ContextApp,
    pub commands: AppOfProject,
}

/// Whether the start of the server was tried, however it ended. The original makes no window before that. Here an agent's
/// start and the check of the connection wait for it, so no agent goes without the tools that come a moment later.
#[derive(Debug, Clone, Default)]
pub struct StartTried(Arc<watch::Sender<bool>>);

impl StartTried {
    fn set(&self) {
        self.0.send_replace(true);
    }

    pub async fn wait(&self) {
        // It fails only when the sender is gone, and this has it.
        let _ = self.0.subscribe().wait_for(|is_tried| *is_tried).await;
    }
}

/// Tells the developers that the server did not start.
pub fn report_start_failure(reports: impl ErrorReports + 'static, error: &(dyn Error + 'static)) {
    let reporter = ChokepointReporter::new("mcp_server_start", Arc::new(reports));
    reporter.report(&caught_start_failure(error), ChokepointDetails::default());
}

/// The one server, and what starts it.
#[derive(Clone)]
pub struct Listening {
    pub server: Rc<AgentToolServer>,
    pub tried: StartTried,
    registered: Registered,
}

impl Listening {
    /// Starts it and goes on at once, because no window waits for it. The open project's file for agents names its
    /// address as soon as there is one.
    pub fn start(&self, desk: &Rc<Desk>, config: ProjectMcpConfig) {
        if self.server.is_running() {
            // See `start_again`.
            sync_open_project(desk, &config);
            return;
        }
        self.registered.set();
        let address = ToolServerAddress::from_settings(&desk.configs.load());
        let mut starting = self.server.start_at(address);
        let (server, desk, tried) = (Rc::clone(&self.server), Rc::clone(desk), self.tried.clone());
        tokio::task::spawn_local(async move {
            // It serves on the runtime that it is started on. On this thread's own, a long answer to an agent would hold
            // up every window.
            let started = poll_fn(|context| {
                let _runtime = desk.runtime.enter();
                starting.as_mut().poll(context)
            });
            if let Err(error) = started.await {
                tracing::error!("[tools] the server did not start: {error}");
                server.note_start_failure(&error);
                report_start_failure(LogUntilQuit(Arc::clone(&desk.quitting)), &*error);
                tried.set();
                return;
            }
            tried.set();
            sync_open_project(&desk, &config);
        });
    }

    /// Starts it where the one of an earlier version was, for agents that worked on. They know only that address and its
    /// token. Answers whether they reach it. When they do not, [`Self::start`] starts it as on any other day.
    pub async fn start_again(&self, desk: &Desk, earlier: EarlierServer) -> bool {
        self.registered.set();
        let address = ToolServerAddress::from_settings(&desk.configs.load());
        let mut starting = self.server.start_again(earlier, address);
        let started = poll_fn(|context| {
            let _runtime = desk.runtime.enter();
            starting.as_mut().poll(context)
        });
        match started.await {
            Ok(()) => {
                self.tried.set();
                true
            }
            Err(error) => {
                tracing::warn!("[tools] the server has lost its place to another program: {error}");
                false
            }
        }
    }
}

/// The open project's file for agents names the address of the server.
fn sync_open_project(desk: &Desk, config: &ProjectMcpConfig) {
    if let (Some(id), Some(path)) = (desk.open_now.id(), desk.open_now.path()) {
        config.sync(&id, &path);
    }
}

impl ToolSide {
    /// Has to be called on the desk's thread. `config` writes a project's file for agents.
    pub fn new(
        desk: &Rc<Desk>,
        shared: &Shared,
        parts: &SharedParts<'_>,
        config: ProjectMcpConfig,
    ) -> Result<Self> {
        let sides = parts.sides;
        let errors: Arc<dyn ErrorReports> = Arc::new(Log);
        let reports = Arc::new(ToolReports::new(&errors));
        let (thread, work) = app_thread();
        let commands = command_parts(desk, shared, parts, &errors, &reports).into_app_of_project();
        let app = context_app(desk, shared, parts, &commands);
        tokio::task::spawn_local(work.serve(app.clone()));
        let contexts = ToolContexts {
            platform: Platform::current(),
            projects: Arc::new(shared.projects.clone()),
            databases: Arc::clone(&desk.databases),
            thread,
        };
        let engine = Arc::clone(&sides.search.engine);
        let tools = AppTools {
            contexts: contexts.clone(),
            settings: desk.configs.clone(),
            boards: desk.board_files.clone(),
            roots: Arc::new(FoldersOfReports),
            failure_log: Arc::new(Log),
            embedder: Arc::new(move || engine.embedder()),
        };
        let of_projects = contexts.clone();
        let resolvers = RequestResolvers {
            contexts,
            app: Arc::new(tools.clone()),
            reports: Arc::clone(&reports),
        };
        let (new_projects, adding) = desk_thread::app_thread();
        let adds = Rc::new(NewProjectsHere {
            creation: parts.projects.creation(desk, shared, sides.agents),
            config,
        });
        let adding = adding.serve(&adds);
        tokio::task::spawn_local(async move {
            adding.await;
            // It is served as long as somebody has it.
            drop(adds);
        });
        let registering = ToolsHere {
            tools,
            projects: shared.projects.clone(),
            worktrees: sides.git.worktrees.clone(),
            new_projects,
            hosts: desk.hosts.clone(),
            pushes: desk.pushes.clone(),
        };
        let itself = Arc::new(CoreItself {
            projects: shared.projects.clone(),
            worktrees: sides.git.worktrees.clone(),
            descriptors: crate::reports::descriptors(),
            clock: SystemMeasuringClock::default(),
            started: Instant::now(),
            processes: ProcessesOfTheApp::default(),
        });
        let platform = Platform::current();
        let steering = steering(desk, shared, parts);
        let live_app = steering.as_ref().map(|steering| steering.app.clone());
        let server_parts = AgentServerParts {
            projects: Arc::new(move |project_id| resolvers.of(project_id)),
            live_app: Arc::new(move || live_app.clone()),
            reports,
            usage: Arc::clone(&sides.git.usage_of_parts),
            clock: Arc::new(SystemClock),
            agents: Arc::new(sides.agents.list.clone()),
            registrations: Arc::new(Registrations::new(
                Arc::new(registering),
                Arc::new(SystemFiles),
                Arc::new(LocalDisk),
                platform,
            )),
            search: sides.search.tools.clone(),
            diagnostics: Arc::new(Diagnostics {
                files: Arc::new(SystemFiles),
                clock: Arc::new(SystemClock),
                app: itself.clone(),
                config_folder: desk.databases.paths().config_dir().display().to_string(),
                platform,
                time_zone: TimeZone::system(),
            }),
            browser: parts.browsers.parts.clone(),
            captures: CapturePlaces {
                shots: Arc::new(DiskShotFiles),
                files: Arc::new(SystemFiles),
                hosts: desk.hosts.project_hosts(),
                temp_folder: sides.git.temp_directory.clone(),
            },
            devtools: desk.developer.tools_of_agents(),
        };
        let registered = Registered::default();
        let failure = Arc::<McpServerStartFailure>::default();
        let server = AgentToolServer::new(
            server_parts,
            &desk.configs,
            &registered,
            Arc::clone(&failure),
        );
        let listening = Listening {
            server,
            tried: shared.tools_tried.clone(),
            registered,
        };
        Ok(Self {
            messages: Rc::new(messages(desk, shared, sides, &listening, failure)?),
            listening,
            steering,
            itself,
            contexts: of_projects,
            app,
            commands,
        })
    }
}

/// The tools that reach another agent.
fn steering(desk: &Desk, shared: &Shared, parts: &SharedParts<'_>) -> Option<SteeringSide> {
    let from = SteeringFrom {
        live: parts.live?,
        started: parts.sides.starts.live.as_ref()?,
        sides: parts.sides,
        designs: parts.sides.designs?,
        design_agent: parts.artifacts.gateway.clone()?,
        turn_ends: parts.turn_ends?,
    };
    Some(SteeringSide::new(desk, shared, &from))
}

/// What the page asks: whether an agent reaches the server.
fn messages(
    desk: &Desk,
    shared: &Shared,
    sides: &Sides<'_>,
    listening: &Listening,
    start_failure: Arc<McpServerStartFailure>,
) -> Result<McpServerMessages> {
    let http = SystemRelayHttp::new().map_err(|error| DeskError::Refusal(error.to_string()))?;
    let relays = sides.agents.relays.clone();
    let check = ConnectionCheck {
        http: Rc::new(http),
        distros: Arc::clone(&sides.agents.distros),
        // `OnlyGit` refuses it.
        run_wsl: system_wsl(Arc::clone(&sides.git.off_main)),
        start_relay: Arc::new(move |directory, events_path| relays.start(directory, events_path)),
        files: Arc::new(SystemFiles),
        temp_directory: sides.git.temp_directory.clone(),
        inherited_wslenv: inherited_wslenv(),
        platform: Platform::current(),
    };
    let (asked, pushes) = (Rc::clone(&listening.server), desk.pushes.clone());
    let tried = listening.tried.clone();
    let checks = AppConnectionChecks {
        check: Rc::new(check),
        start_tried: Rc::new(move || {
            let tried = tried.clone();
            Box::pin(async move { tried.wait().await })
        }),
        server: Rc::new(move || {
            let McpRelayServer { base_url, token } = asked.relay_server()?;
            Some(McpServerAddress { base_url, token })
        }),
        start_failure,
        agents: AgentRegistry::clone(&sides.agents.registry),
        platform: Platform::current(),
        announce: Rc::new(move |error| {
            let failure = McpConnectionFailure {
                error: error.to_owned(),
            };
            pushes.send_on(ipc::MCP_SERVER_CONNECTION_FAILED, &[json!(failure)]);
        }),
    };
    Ok(McpServerMessages::new(McpServerParts {
        settings: Rc::new(shared.settings.clone()),
        open: Rc::new(shared.projects.open.clone()),
        sessions: Rc::clone(&shared.agents.sessions),
        checks: Rc::new(checks),
        facts: Rc::new(Facts),
        background: Rc::new(OnTheDesk),
        reports: shared.reports.clone(),
    }))
}

/// What agents are told. Without agents it waits for them.
fn messages_to_agents(shared: &Shared, parts: &SharedParts<'_>) -> Rc<dyn AgentMessages> {
    let held = Rc::clone(&shared.messaging.held);
    match parts.turn_ends {
        Some(side) => Rc::new(AppMessages {
            held,
            moves: Rc::clone(&side.moves),
            owner: Rc::clone(&side.owner),
        }),
        None => Rc::new(WaitingMessages(held)),
    }
}

/// What the app does for its tasks when a tool asks.
fn task_services(
    shared: &Shared,
    parts: &SharedParts<'_>,
    reports: TaskReports,
) -> Rc<dyn TaskServices> {
    let Sides { git, starts, .. } = *parts.sides;
    let git = git.worktrees.git().clone();
    match starts.live.as_ref().zip(parts.turn_ends) {
        Some((live, side)) => Rc::new(AppTaskServices {
            starts: live.autos.clone(),
            automations: side.again.clone(),
            slots: Rc::clone(&shared.agents.slots),
            sessions: Rc::clone(&shared.agents.of_workflows),
            progress: Rc::clone(&starts.git.progress),
            reports,
            worktrees: Rc::new(git),
        }),
        None => Rc::new(AgentlessServices {
            starts: Rc::new(AppTaskStarts {
                git: starts.git.clone(),
                spawns: None,
            }),
            locks: shared.locks.clone(),
            reports,
            git,
        }),
    }
}

/// The app as a project's tools have it.
fn context_app(
    desk: &Rc<Desk>,
    shared: &Shared,
    parts: &SharedParts<'_>,
    commands: &AppOfProject,
) -> ContextApp {
    let Sides {
        git, board, search, ..
    } = *parts.sides;
    let index = Arc::new(search.calls.clone());
    let servers = GitLabServers(git.clients.gitlab.clone());
    ContextApp {
        platform: Platform::current(),
        projects: Arc::new(shared.projects.clone()),
        settings: Arc::new(shared.settings.clone()),
        files: Rc::new(files_of(desk)),
        announcements: Arc::new(shared.announcements.clone()),
        domains: Rc::new(ArtifactDomainReports::new(
            Arc::new(Log),
            crate::reports::claim_site,
        )),
        sessions: Rc::clone(&shared.agents.tool_slots),
        rows: Rc::new(AppRows {
            databases: Rc::new(shared.projects.clone()),
            stamps: Rc::new(SystemStamps),
        }),
        messages: messages_to_agents(shared, parts),
        approvals: Rc::clone(&shared.agents.approvals),
        running_agents: Rc::new(ChangedSettings {
            board: Rc::clone(&board.board),
            settings: Rc::clone(&board.settings),
        }),
        task_work: Rc::new(MovesOfAgents {
            moves: Rc::clone(parts.moves),
            diffs: Rc::clone(parts.diffs),
        }),
        task_services: task_services(
            shared,
            parts,
            TaskReports {
                repos: shared.repos(),
                settings: Rc::new(shared.settings.clone()),
                retrieval: index.clone(),
                remote_agents: Rc::new(AppAgents(Arc::clone(&parts.sides.agents.registry))),
                reports: shared.reports.clone(),
                timers: Rc::clone(&desk.timers),
                background: Rc::new(OnTheDesk),
            },
        ),
        task_ends: Rc::new(AppTaskEnds {
            cleanup: Rc::new(board.deletion.cleanup.clone()),
            worktrees: git.worktrees.clone(),
        }),
        task_artifacts: Rc::new(board.artifacts.clone()),
        task_locks: Arc::new(shared.locks.clone()),
        pull_requests: Rc::new(AppPullRequests {
            links: git.links.clone(),
            registry: Arc::clone(&git.pull_requests),
        }),
        retrieval: index,
        hosts: desk.hosts.project_hosts().access,
        background: Rc::new(OnTheDesk),
        commands: Rc::new(AfterBoardFiles {
            commands: AppCommands(Rc::clone(commands)),
            boards: desk.board_files.clone(),
        }),
        priority_levels: Some(priority_levels(
            Arc::clone(&desk.databases),
            desk.configs.clone(),
        )),
        issue_link_servers: Rc::new(move || servers.known()),
        port_forwards: {
            let hosts = desk.hosts.clone();
            Rc::new(move || Some(hosts.get()?.forwards.clone()))
        },
    }
}

/// What a command of a tool answers.
type Answered<T> = std::result::Result<T, ToolError>;

/// The commands of the tools. Many change a board's files themselves, on this thread, so each begins after what a page
/// asked of those files before it. A page can ask for nothing while a command reads a file and writes it again.
struct AfterBoardFiles {
    commands: AppCommands,
    boards: BoardConfigManager,
}

impl AfterBoardFiles {
    fn then<T: 'static>(&self, command: LocalBoxFuture<'static, T>) -> LocalBoxFuture<'static, T> {
        let boards = self.boards.clone();
        Box::pin(async move {
            boards.caught_up().await;
            command.await
        })
    }
}

impl ToolCommands for AfterBoardFiles {
    fn run(
        &self,
        project: ProjectContext,
        command: String,
        params: Map<String, Value>,
        facts: CallFacts,
    ) -> LocalBoxFuture<'static, Answered<CommandResponse>> {
        self.then(self.commands.run(project, command, params, facts))
    }

    fn describe_project_move(
        &self,
        source: ProjectContext,
        target: ProjectContext,
        asked: ProjectMove,
        asker: ProjectMoveAsker,
    ) -> LocalBoxFuture<'static, Answered<Option<ApprovalDeed>>> {
        let commands = &self.commands;
        self.then(commands.describe_project_move(source, target, asked, asker))
    }

    fn move_task_to_project(
        &self,
        source: ProjectContext,
        target: ProjectContext,
        asked: ProjectMove,
        may_end_work: bool,
    ) -> LocalBoxFuture<'static, Answered<CommandResponse>> {
        let commands = &self.commands;
        self.then(commands.move_task_to_project(source, target, asked, may_end_work))
    }
}

fn command_parts(
    desk: &Desk,
    shared: &Shared,
    parts: &SharedParts<'_>,
    errors: &Arc<dyn ErrorReports>,
    reports: &Arc<ToolReports>,
) -> CommandParts {
    let Sides {
        git,
        board,
        workflows,
        agents,
        ..
    } = *parts.sides;
    let accounts = Rc::clone(&parts.accounts.messages);
    let switcher: AccountSwitcherNow = Rc::new(move || accounts.task_switcher());
    let guide = Arc::clone(&parts.artifacts.guide);
    let projects = shared.projects.clone();
    let design_guide: Rc<dyn DesignGuide> = match parts.sides.designs {
        Some(designs) => Rc::new(design_guide(&designs.app, guide)),
        None => Rc::new(GuideForTools(guide)),
    };
    CommandParts {
        stamps: Rc::new(SystemStamps),
        failure_log: Rc::new(Log),
        databases: Rc::new(shared.projects.clone()),
        projects: Rc::new(move || projects.list()),
        agents: AppAgents(Arc::clone(&agents.registry)),
        accounts: Rc::new(AppAccounts(switcher)),
        dev_ports: Rc::new(PortsOfTasks {
            databases: Arc::clone(&desk.databases),
            listeners: Arc::clone(&desk.dev_ports),
        }),
        port_probe: Rc::new(LoopbackProbe),
        files: Rc::new(OwnAttachments(OwnFiles(
            desk.databases.paths().guard().clone(),
        ))),
        task_removal: TaskRemoval {
            global: Rc::new(Arc::clone(&desk.databases)),
            dev_ports: Arc::clone(&desk.dev_ports),
            home_links: Arc::clone(&desk.home_links),
        },
        workflows: Rc::clone(&workflows.workflows) as _,
        workflow_calls: Rc::clone(&workflows.workflows) as _,
        workflow_checks: Rc::clone(&workflows.workflows) as _,
        branches: Rc::new(git.worktrees.clone()),
        issue_links: Rc::new(issue_host(desk, git, board)),
        session_files: Rc::new(ThisDisk),
        usage: Rc::clone(&parts.conversations.stats) as _,
        artifacts: parts.artifacts.tools.clone(),
        artifact_rows: Arc::new(shared.projects.clone()),
        design_guide,
        reports: Rc::new(AppCommandReports::new(
            Arc::clone(errors),
            Arc::clone(reports),
        )),
    }
}

/// The settings and the board's files, with the saved prompts in them.
pub fn files_of(desk: &Desk) -> AppFiles {
    let pushes = desk.pushes.clone();
    AppFiles {
        settings: desk.configs.clone(),
        boards: desk.board_files.clone(),
        prompt_windows: Rc::new(move |project_path| {
            pushes.send_on(ipc::BOARD_CONFIG_PROMPTS_CHANGED, &[json!(project_path)]);
        }),
    }
}
