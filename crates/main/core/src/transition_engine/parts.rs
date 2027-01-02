//! The parts of the app that the core has, and the step of the start at which each begins to answer. The order of the
//! steps is `start_all` of `kangentic-ipc-handlers`, as in the original.
//!
//! Whoever joins the rest of the app adds a part here, or hands these to `MakeParts` of `kangentic-startup`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use jiff::Timestamp;
use kangentic_accounts::service::config_changed::AccountsConfigChanges;
use kangentic_artifacts::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_automations::stop_script::StopScripts;
use kangentic_boards_shared::outside::Http;
use kangentic_design_serve::DesignServes;
use kangentic_git_worktrees::create::spare_worktree::SpareWorktreePool;
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::WorktreeCopyClient;
use kangentic_ipc_handlers::register_all::ipc_context::IpcContext;
use kangentic_ipc_handlers::register_all::messages::{
    accounts, agent_commands, agents, analytics, artifacts, backlog, board, board_connections,
    clipboard, command_terminals, design_guide, dialogs, git_actions, git_diff, handoffs,
    leftover_processes, mcp_server, monitor, notifications, paused_tasks, phone_settings, pop_outs,
    project_boards, project_git, projects, search, sessions, settings, shell, shell_panes,
    task_archive, task_branch, task_crud, task_details, task_moves, task_settings, transcription,
    transcripts, usage_stats, windows, workflow_starts, workflows,
};
use kangentic_ipc_handlers::register_all::renderer_reports::UsageCounts;
use kangentic_ipc_handlers::register_all::{AppParts, Step, start_all};
use kangentic_ipc_handlers::sessions::session_metrics::SessionMetrics;
use kangentic_ipc_session_handlers::shell_pane::ShellPaneMessages;
use kangentic_ipc_session_handlers::system::settings::WantedMobileBridge;
use kangentic_ipc_task_handlers::app::PageEvent;
use kangentic_ipc_task_handlers::pop_out::PopOutMessages;
use kangentic_ipc_task_handlers::projects::ProjectMessages;
use kangentic_ipc_task_handlers::search::AnswerSessions;
use kangentic_ipc_task_handlers::task_move::TaskMover;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::removed_worktrees::RemovedWorktrees;
use kangentic_pop_out::PopOutWindowManager;
use kangentic_retrieval_index::worker::retrieval_client::RetrievalClient;
use kangentic_shared_types::AppConfig;
use kangentic_startup::running::outside::ToolServer as _;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_workflows::Workflows;
use kangentic_workflows::agent::agent_app::{Background as _, Settings as _};

use super::board::BoardSide;
use kangentic_boards_registry::sign_in_keep_alive::SignInKeepAlive;

use super::moves::mover;
use super::task_side::TaskSide;
use crate::accounts::AccountSide;
use crate::agent::agents::AgentSide;
use crate::agent::conversations::{ConversationSide, summaries};
use crate::agent::intervals::IntervalSide;
use crate::agent::owner_words::approvals;
use crate::agent::plan_approvals::{PlanSide, WriterLater};
use crate::agent::spawns::{StartSide, StartsFrom};
use crate::agent::starting::Starting;
use crate::agent::tools::{Listening, SharedParts, ToolSide};
use crate::agent::turn_ends::TurnEndSide;
use crate::artifacts::ArtifactSide;
use crate::artifacts::design_agents::{DesignAgentSide, DesignAgentsFrom};
use crate::browser::browsers::{BrowserMessagesSide, BrowserSide, BrowserUpkeep};
use crate::desk::{Desk, Result};
use crate::developer::DeveloperFrom;
use crate::diagnostics::DiagnosticSide;
use crate::dictation::DictationSide;
use crate::git::pull_requests;
use crate::git::removed_worktrees::tell_the_agents;
use crate::git::{GitHandlers, GitSide, NoUsage, ServiceClients};
use crate::ipc::background_answers::BackgroundAnswers;
use crate::ipc::session_messages::{SessionMessagesSide, SessionsFrom};
use crate::outside::Log;
use crate::projects::{ProjectSide, tools_file};
use crate::pty::command_terminals::{CommandTerminalSide, TerminalsFrom};
use crate::pty::live::LiveAgents;
use crate::remote::hosts::{self, HostSide, HostsFrom, PartsForHosts};
use crate::remote::phones::{PhoneSide, PhonesFrom};
use crate::retrieval::search::SearchSide;
use crate::shared::{AppSettings, OnTheDesk, Shared};
use crate::startup::passes::{PassesFrom, agent_passes};
use crate::startup::services::{HOSTS, PHONES, SEARCH_INDEX, SIGN_INS, TERMINAL_HOST, WORKFLOWS};
use crate::startup::system::SystemSide;
use crate::startup::upkeep::UpkeepSide;
use crate::thread::Registry;
use crate::window::desktop_side::DesktopSide;
use crate::window::pop_outs::messages;
use crate::workflows::workflow_agents::WorkflowAgentsFrom;
use crate::workflows::{WorkflowSide, WorkflowsFrom};
use kangentic_browser_window_panes::outside::DraftsOfPanes;

/// The parts that others are made of.
pub struct Sides<'a> {
    pub git: &'a GitSide,
    pub agents: &'a AgentSide,
    pub board: &'a BoardSide,
    pub search: &'a SearchSide,
    pub starts: &'a StartSide,
    pub workflows: &'a WorkflowSide,
    /// Only with agents, so only where `may_start.rs` lets them start.
    pub terminals: Option<&'a CommandTerminalSide>,
    pub live: Option<&'a LiveAgents>,
    pub designs: Option<&'a DesignAgentSide>,
}

/// What the core goes on with once its parts answer.
pub struct Started {
    pub registry: Registry,
    /// Opens a project.
    pub projects: ProjectMessages,
    /// The server for agents. It waits until the first project is open.
    pub tools: Listening,
    /// What the sessions have used, which the end writes down once more.
    pub metrics: Rc<SessionMetrics>,
    /// The same of the Design agents.
    pub design_usage: Option<Arc<DesignAgentUsage>>,
    pub workflows: Rc<Workflows>,
    pub http: Arc<dyn Http>,
    /// Asks the search worker.
    pub retrieval: RetrievalClient,
    pub answer_sessions: Arc<AnswerSessions>,
    /// What the start and the end do with the browser.
    pub browsers: BrowserUpkeep,
    /// The worktrees that are made ahead of time, whose builds the end stops.
    pub spares: SpareWorktreePool,
    /// The starts that are on their way.
    pub progress: Rc<SpawnProgress>,
    /// The agents whose CLIs remember worktrees.
    pub removed_worktrees: Option<Rc<RemovedWorktrees>>,
    /// Only with agents, so only where `may_start.rs` lets them start.
    pub stop_scripts: Option<Rc<StopScripts>>,
}

/// Made and not started.
pub struct PartsOfCore {
    settings: AppSettings,
    git: GitHandlers,
    spares: SpareWorktreePool,
    clients: ServiceClients,
    board: BoardSide,
    search: SearchSide,
    workflows: WorkflowSide,
    moves: Rc<TaskMover>,
    projects: ProjectSide,
    tasks: TaskSide,
    artifacts: ArtifactSide,
    conversations: ConversationSide,
    dictation: DictationSide,
    system: SystemSide,
    desktop: DesktopSide,
    pop_outs: (Rc<PopOutMessages>, Rc<PopOutWindowManager>),
    accounts: AccountSide,
    diagnostics: DiagnosticSide,
    tools: ToolSide,
    browser_messages: BrowserMessagesSide,
    browsers: BrowserSide,
    shells: Option<Rc<ShellPaneMessages>>,
    hosts: Option<Rc<HostSide>>,
    phones: Option<PhoneSide>,
    terminal_host: Option<Rc<dyn Fn()>>,
    /// Only with agents, so only where `may_start.rs` lets them start.
    terminals: Option<CommandTerminalSide>,
    sessions: Option<SessionMessagesSide>,
    turn_ends: Option<TurnEndSide>,
    intervals: Option<IntervalSide>,
    plans: Option<PlanSide>,
    designs: Option<DesignAgentSide>,
    upkeep: Option<UpkeepSide>,
    progress: Rc<SpawnProgress>,
    copies: Arc<WorktreeCopyClient>,
    removed_worktrees: Option<Rc<RemovedWorktrees>>,
    stop_scripts: Option<Rc<StopScripts>>,
    registry: RefCell<Registry>,
}

impl PartsOfCore {
    /// Makes the parts. `context` is the app's window, its open project and its tool server.
    pub fn new(
        desk: &Rc<Desk>,
        shared: &mut Shared,
        context: &Rc<IpcContext>,
        (starting, agents): (&Starting, &AgentSide),
        live: Option<&LiveAgents>,
    ) -> Result<Self> {
        let plans_later = WriterLater::default();
        shared.agents.plan_approvals = Rc::new(plans_later.clone());
        let git = GitSide::new(desk, shared, starting)?;
        let browsers = BrowserSide::new(desk, shared, &git.usage_of_parts);
        shared.agents.browser_holds = Rc::new(browsers.of_sessions(desk));
        shared.agents.task_browsers = Rc::new(browsers.of_tasks());
        if let Some(live) = live {
            live.git_is_made(&git);
        }
        let reaches_others = starting.reaches_others();
        let hosts = live.filter(|_| reaches_others).map(|live| {
            HostSide::new(
                desk,
                &HostsFrom {
                    live,
                    agents: &agents.list,
                    transcripts: &agents.on_hosts,
                    worktrees: &git.worktrees,
                    http: &git.clients.services.http,
                    reports: &shared.reports,
                },
            )
        });
        let hosts = hosts.transpose()?;
        let answers = BackgroundAnswers::new(&agents.registry, &shared.agents.accounts);
        shared.agents.answerers = Rc::new(answers.clone());
        shared.agents.background_accounts = Rc::new(answers.clone());
        let writers = git.writers(desk, shared);
        let of_search = answers.for_search(&writers.calls, context);
        let search = SearchSide::new(desk, shared, starting, (&git, agents), of_search)?;
        let index = Arc::new(search.calls.clone());
        let starts = StartSide::new(
            desk,
            shared,
            &StartsFrom {
                context,
                starting,
                known: agents,
                git: &git,
                browsers: &browsers,
                writers: &writers,
                index: index.clone(),
                live,
            },
        )?;
        let designs = live.zip(starts.live.as_ref()).map(|(live, started)| {
            DesignAgentSide::new(
                desk,
                shared,
                &DesignAgentsFrom {
                    context,
                    live,
                    started,
                    known: agents,
                    git: &git,
                    index: index.clone(),
                },
            )
        });
        if let Some(designs) = &designs {
            shared.agents.design_agents = Rc::new(Arc::clone(&designs.agents));
            shared.agents.approvals = Rc::new(approvals(&designs.app));
        }
        // Without agents nobody looks at a build, so none is ever started.
        let serves = designs.as_ref().map(|designs| designs.serves.clone());
        let serves = serves.unwrap_or_else(|| DesignServes::new(Arc::new(Log)));
        let board = BoardSide::new(
            desk,
            shared,
            &git,
            &starts,
            index.clone(),
            (serves, DraftsOfPanes(Arc::clone(&browsers.app.drafts))),
            (starting, live.map(|live| live.afar.clone())),
        )?;
        let of_agents = live
            .zip(starts.live.as_ref())
            .map(|(live, started)| WorkflowAgentsFrom {
                context,
                live,
                starts: &starts,
                started,
                known: agents,
                board: &board,
                index: index.clone(),
            });
        let workflows = WorkflowSide::new(
            desk,
            shared,
            &WorkflowsFrom {
                git: &git,
                known: agents,
                board: &board,
                launches: &starts.launches,
                agents: of_agents,
            },
        );
        let moves = Rc::new(mover(desk, shared, &git, &starts, &board, &workflows));
        workflows.after.mover_is_made(&moves);
        if let Some((live, started)) = live.zip(starts.live.as_ref()) {
            shared.agents.passes = agent_passes(
                shared,
                &PassesFrom {
                    context,
                    live,
                    started,
                    registry: &agents.registry,
                    hosts: &desk.hosts,
                    git: &git,
                    index: index.clone(),
                    moves: &moves,
                    workflows: &workflows,
                },
            );
        }
        let plans = live.zip(starts.live.as_ref()).map(|(live, started)| {
            let profiles = &started.spawns.profiles;
            let from = (&agents.registry, profiles);
            PlanSide::new(desk, shared, live, from, &workflows.workflows, plans_later)
        });
        if let Some(designs) = &designs {
            designs.connect(&workflows.workflows, &browsers);
        }
        let terminals = live.zip(starts.live.as_ref()).map(|(live, started)| {
            CommandTerminalSide::new(
                desk,
                shared,
                &TerminalsFrom {
                    context,
                    live,
                    started,
                    launches: &starts.launches,
                    known: agents,
                    git: &git,
                    board: &board,
                    browsers: &browsers,
                    index: &search.index,
                    writers: &writers,
                },
            )
        });
        if let Some(terminals) = &terminals {
            shared.agents.terminal_restores = terminals.restores();
            shared.agents.hosted_terminals = terminals.hosted();
        }
        let shared = &*shared;
        let sides = Sides {
            git: &git,
            agents,
            board: &board,
            search: &search,
            starts: &starts,
            workflows: &workflows,
            terminals: terminals.as_ref(),
            live,
            designs: designs.as_ref(),
        };
        let projects = ProjectSide::new(desk, shared, context, &sides);
        let tasks = TaskSide::new(desk, shared, &sides);
        let artifacts = ArtifactSide::new(shared, &git, &board, designs.as_ref(), &browsers);
        if let Some((designs, live)) = designs.as_ref().zip(live) {
            designs.hear_for_artifacts(live, shared, (&artifacts.publisher, &artifacts.answers));
        }
        let accounts_changed = Arc::<AccountsConfigChanges>::default();
        let system = SystemSide::new(
            desk,
            shared,
            &sides,
            &writers,
            &projects.work,
            tools_file(shared, context),
            &accounts_changed,
        );
        let desktop = DesktopSide::new(desk, shared, live, &workflows.workflows);
        // Before the parts there is nobody to hear it.
        if let Some(news) = desk.window_news.take() {
            OnTheDesk.spawn(Box::pin(shared.desktop.clone().hear(news)));
        }
        let diagnostics = DiagnosticSide::new(desk, shared, &sides, &browsers);
        let pages = (&board.serves, &diagnostics.details);
        let browser_messages = BrowserMessagesSide::new(desk, shared, &browsers, pages);
        let accounts = AccountSide::new(desk, shared, &sides, (starting, live), accounts_changed);
        let limit_wait = accounts.messages.limit_wait();
        workflows.workflows.set_limit_wait(Some(limit_wait));
        // The core makes them once.
        let _ = shared
            .agents
            .accounts
            .set(accounts.messages.service().clone());
        let conversations = ConversationSide::new(shared, agents, index.clone());
        let running = live.zip(starts.live.as_ref()).zip(terminals.as_ref());
        let sessions = running.map(|((live, started), terminals)| {
            SessionMessagesSide::new(
                desk,
                shared,
                &SessionsFrom {
                    live,
                    started,
                    sides: &sides,
                    moves: &moves,
                    artifacts: &artifacts,
                    history: &terminals.history,
                    index: index.clone(),
                },
            )
        });
        let turn_ends = live.zip(starts.live.as_ref()).map(|(live, started)| {
            TurnEndSide::new(desk, shared, live, started, (&moves, &workflows))
        });
        if let Some((designs, turn_ends)) = designs.as_ref().zip(turn_ends.as_ref()) {
            designs.turn_ends_are_made(&turn_ends.owner);
        }
        let handlers = git.handlers(desk, shared, &writers, index.clone());
        let removed_worktrees = live.map(|_| tell_the_agents(desk, shared, &git, agents));
        let shared_parts = SharedParts {
            sides: &sides,
            projects: &projects,
            artifacts: &artifacts,
            conversations: &conversations,
            accounts: &accounts,
            browsers: &browsers,
            diffs: &handlers.diffs,
            moves: &moves,
            turn_ends: turn_ends.as_ref(),
            live,
        };
        let tools = ToolSide::new(desk, shared, &shared_parts, tools_file(shared, context))?;
        desk.developer.parts_are_made(&DeveloperFrom {
            desk,
            shared,
            starting,
            sides: &sides,
            live,
            artifacts: &artifacts,
            browsers: &browsers,
            details: &diagnostics.details,
            tools: &tools,
        });
        if let Some((((hosts, live), terminals), designs)) = hosts
            .as_ref()
            .zip(live)
            .zip(terminals.as_ref())
            .zip(designs.as_ref())
        {
            hosts.parts_are_made(
                shared,
                &PartsForHosts {
                    live,
                    reconcile: &board.settings.reconcile,
                    projects: &projects,
                    terminals,
                    designs,
                    progress: &starts.git.progress,
                },
            );
        }
        let running = live.zip(starts.live.as_ref()).zip(terminals.as_ref());
        let phones = running
            .filter(|_| reaches_others)
            .map(|((live, started), terminals)| {
                let from = PhonesFrom {
                    live,
                    started,
                    sides: &sides,
                    handlers: &handlers,
                    moves: &moves,
                    terminals,
                    tools: &tools,
                    index: index.clone(),
                };
                PhoneSide::new(desk, shared, &from)
            });
        Ok(Self {
            tools,
            browser_messages,
            browsers,
            hosts,
            phones,
            shells: live.map(|live| {
                Rc::new(ShellPaneMessages {
                    shells: Rc::new(live.shells.clone()),
                })
            }),
            terminal_host: live.map(|live| Rc::clone(&live.side.begin)),
            settings: shared.settings.clone(),
            workflows,
            moves,
            terminals,
            sessions,
            turn_ends,
            plans,
            intervals: live.map(|live| IntervalSide::new(shared, live)),
            upkeep: live.map(|live| {
                let usage = designs.as_ref().map(|designs| Arc::clone(&designs.usage));
                UpkeepSide::new(
                    desk,
                    shared,
                    live,
                    (&diagnostics.details, &board.metrics, usage),
                )
            }),
            designs,
            projects,
            tasks,
            artifacts,
            conversations,
            dictation: DictationSide::new(desk, shared, starting, live)?,
            system,
            desktop,
            pop_outs: (messages(shared), Rc::clone(&shared.pop_outs)),
            accounts,
            diagnostics,
            board,
            spares: git.spares.clone(),
            git: handlers,
            clients: git.clients,
            search,
            progress: starts.git.progress,
            copies: git.copies,
            removed_worktrees,
            stop_scripts: starts.live.map(|started| started.stop_scripts),
            registry: RefCell::default(),
        })
    }

    /// Starts them in their order.
    pub fn start(self) -> Started {
        start_all(&self, crate::dev::IS_DEV);
        // `registerAllIpc` answers these itself, in no step.
        analytics(
            &mut *self.registry.borrow_mut(),
            &(Rc::new(NoUsage) as Rc<dyn UsageCounts>),
        );
        let mut registry = self.registry.into_inner();
        let clients = self.clients;
        let http = Arc::clone(&clients.services.http);
        // The original does it in `index.ts`, once the window is there.
        let boards = Arc::clone(&self.board.boards);
        let renewals = SignInKeepAlive::new(boards, clients.reports.clone());
        let ends = renewals.clone();
        registry.at_the_end(move || ends.stop());
        let copies = self.copies;
        registry.at_the_end(move || copies.dispose());
        registry.after_the_board(SIGN_INS, move || {
            clients.warm();
            // Its first pass comes later, and asks nobody for whom there is no sign-in.
            renewals.start();
        });
        Started {
            projects: ProjectMessages::clone(&self.projects.messages),
            registry,
            tools: self.tools.listening,
            metrics: self.board.metrics,
            design_usage: self.designs.map(|designs| designs.usage),
            workflows: self.workflows.workflows,
            http,
            retrieval: self.search.calls,
            answer_sessions: self.search.sessions,
            browsers: self.browsers.upkeep,
            spares: self.spares,
            progress: self.progress,
            removed_worktrees: self.removed_worktrees,
            stop_scripts: self.stop_scripts,
        }
    }
}

impl AppParts for PartsOfCore {
    fn settings(&self) -> AppConfig {
        self.settings.global().as_ref().clone()
    }

    /// A step that is not here starts nothing by itself: `WorkflowHangCheck`, for one, begins with `WorkflowEngine`.
    fn start(&self, step: Step) {
        let to = &mut *self.registry.borrow_mut();
        match step {
            Step::TerminalHost => {
                if let Some(host) = self.terminal_host.clone() {
                    to.after_the_board(TERMINAL_HOST, move || host());
                }
            }
            Step::ActivityIntervals => {
                if let Some(side) = &self.intervals {
                    side.hear();
                    to.at_the_end(side.ending());
                }
            }
            Step::PlanApprovals => {
                if let Some(side) = &self.plans {
                    side.start();
                    to.at_the_end(side.ending());
                }
            }
            Step::TerminalNamer => {
                if let Some(side) = &self.terminals {
                    side.hear_names();
                    to.at_the_end(side.ending());
                }
            }
            Step::TerminalLeftovers => {
                if let Some(side) = &self.terminals {
                    side.start_leftovers();
                }
            }
            Step::TerminalHistory => {
                if let Some(side) = &self.terminals {
                    side.start_history();
                }
            }
            Step::RemoteTerminalRows => {
                if let Some(side) = &self.terminals {
                    side.hear_rows();
                }
            }
            Step::HostLosses => {
                if let Some(side) = &self.terminals {
                    side.hear_host_losses(&self.projects.messages);
                }
            }
            // Its one message, about the terminals that open again, is among these.
            Step::CommandTerminals => {
                if let Some(side) = &self.terminals {
                    command_terminals(to, &side.terminals);
                }
            }
            Step::Accounts => {
                accounts(to, &self.accounts.messages);
                to.at_the_end(self.accounts.ending());
            }
            Step::Projects => projects(to, &self.projects.messages),
            Step::PausedTasks => {
                paused_tasks(to, &self.projects.paused);
                // 0.74.0 has no step for the boards, and a later version registers them here.
                project_boards(to, &self.projects.boards);
                if let Some(side) = &self.upkeep {
                    to.at_the_end(side.count_paused(&self.projects.paused));
                    to.at_the_end(side.count_boards(&self.projects.boards));
                }
            }
            Step::TaskCrud => task_crud(to, &self.tasks.crud),
            Step::TaskArchive => task_archive(to, &self.tasks.archive),
            Step::TaskMove => task_moves(to, &self.moves),
            Step::TaskBranch => task_branch(to, &self.tasks.branch),
            Step::TaskSettings => task_settings(to, &self.board.settings),
            Step::Sessions => {
                pull_requests::answer(to, &self.git.pull_requests);
                if let Some(side) = &self.sessions {
                    sessions(to, &side.messages);
                    to.when_a_page_leaves(side.page_left());
                    to.at_the_end(side.ending());
                } else {
                    summaries(to, &self.conversations.transcripts);
                }
            }
            Step::TurnEndAutomations => {
                if let Some(side) = &self.turn_ends {
                    side.hear_turns();
                }
            }
            Step::HeldMessages => {
                if let Some(side) = &self.turn_ends {
                    side.hear_for_held_messages();
                    to.at_the_end(side.ending());
                }
            }
            Step::SshHosts => {
                if let Some(side) = &self.hosts {
                    hosts::answer(to, side);
                }
            }
            Step::ConnectHosts => {
                if let Some(side) = &self.hosts {
                    to.after_the_board(HOSTS, side.connect(self.tools.listening.tried.clone()));
                    to.at_the_end(side.ending());
                }
            }
            Step::PhoneLink {
                is_enabled: enabled,
                relay_url,
            } => {
                if let Some(side) = &self.phones {
                    side.wants(WantedMobileBridge { enabled, relay_url });
                    to.after_the_board(PHONES, side.begin());
                    to.at_the_end(side.ending());
                }
            }
            Step::PhoneSettings => {
                if let Some(side) = &self.phones {
                    phone_settings(to, &side.messages);
                }
            }
            Step::ShellPanes => {
                if let Some(shells) = &self.shells {
                    shell_panes(to, shells);
                }
            }
            Step::Board => board(to, &self.board.board),
            Step::Backlog => {
                board_connections(to, &self.board.connections);
                backlog(to, &self.board.backlog);
            }
            Step::GitDiff => {
                git_diff(to, &self.git.diffs);
                let diffs = Rc::clone(&self.git.diffs);
                to.when_a_page_leaves(move |page| diffs.page_left(page));
            }
            Step::GitActions => git_actions(to, &self.git.actions),
            Step::Search => search(to, &self.search.messages),
            Step::LocalArtifacts => {
                artifacts(to, &self.artifacts.messages);
                design_guide(
                    to,
                    &Rc::new(Arc::clone(&self.artifacts.guide)),
                    Timestamp::now,
                );
                to.when_a_page_leaves(self.artifacts.page_left());
                to.at_the_end(self.artifacts.ending());
                if let Some(designs) = &self.designs {
                    designs.hear();
                    to.at_the_end(designs.ending());
                }
            }
            Step::Browser => self.browser_messages.register(to),
            Step::LeftoverProcesses => leftover_processes(to, &self.diagnostics.leftovers),
            Step::McpServer => {
                mcp_server(to, &self.tools.messages);
                let server = Rc::clone(&self.tools.listening.server);
                if let Some(steering) = &self.tools.steering {
                    steering.hear(&server);
                    to.at_the_end(steering.ending());
                }
                if let Some(side) = &self.upkeep {
                    to.at_the_end(side.check_connections(&self.tools.messages));
                }
                to.at_the_end(move || server.close());
            }
            Step::Monitor => {
                monitor(to, &self.diagnostics.monitor);
                if let Some(side) = &self.upkeep {
                    to.at_the_end(side.tell_the_monitor(&self.diagnostics.monitor));
                }
            }
            Step::TaskDetails => {
                task_details(to, &self.diagnostics.details);
                to.when_a_page_leaves(self.diagnostics.page_left());
            }
            Step::TaskWindowLookup => {
                if let Some(side) = &self.upkeep {
                    side.look_at_windows();
                }
            }
            Step::MetricsSnapshots => {
                if let Some(side) = &self.upkeep {
                    to.at_the_end(side.write_usage());
                }
            }
            // The hang check of `Step::WorkflowHangCheck` begins with it.
            Step::WorkflowEngine => {
                if let Some(running) = &self.workflows.running {
                    to.after_the_board(WORKFLOWS, running.start());
                    to.at_the_end(running.ending());
                }
            }
            Step::Workflows => {
                workflows(to, &self.workflows.messages);
                if let Some(running) = &self.workflows.running {
                    workflow_starts(to, &self.workflows.messages);
                    running.hear_agents();
                }
            }
            Step::Transcripts => transcripts(to, &self.conversations.transcripts),
            Step::Transcription => {
                transcription(to, &self.dictation.messages, self.dictation.window_of());
                to.when_a_page_leaves(self.dictation.page_left());
                to.at_the_end(self.dictation.ending());
            }
            Step::UsageStats => usage_stats(to, &self.conversations.usage),
            Step::System => {
                settings(to, &self.system.settings);
                agents(to, &self.system.agents);
                agent_commands(to, &self.system.commands);
                shell(to, &self.system.shell);
                project_git(to, &self.git.project);
                handoffs(to, &self.system.handoffs);
                dialogs(to, &self.desktop.dialogs);
                windows(to, &self.desktop.windows);
                notifications(to, &self.desktop.notifications);
                clipboard(to, &self.desktop.clipboard);
            }
            Step::DesktopNotifier => {
                self.desktop.start_notices();
                to.at_the_end(self.desktop.ending());
            }
            Step::AppBadge => self.desktop.start_badge(),
            Step::PopOuts => {
                let (messages, windows) = &self.pop_outs;
                pop_outs(to, messages);
                let gone = Rc::clone(messages);
                to.when_a_page_leaves(move |page| gone.page_event(page, PageEvent::Destroyed));
                let windows = Rc::clone(windows);
                to.at_the_end(move || windows.destroy_all());
            }
            Step::SearchIndex => {
                let index = Arc::clone(&self.search.index);
                to.after_the_board(SEARCH_INDEX, move || index.attach());
                to.at_the_end(self.search.ending());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub mod for_tests {
    use kangentic_ipc_handlers::register_all::ipc_context::Registration;
    use kangentic_ipc_handlers::sessions::session_reconcile::SessionReconcile;
    use kangentic_run_guard::RunGuard;

    use super::*;
    use crate::agent::agent_parts::AgentParts;
    use kangentic_agent_no_agents::no_agents::NoAgents;
    use kangentic_window::desktop::PageNumbers;

    /// The restarts of a core without agents, and what it shares.
    pub fn restarts(desk: &Rc<Desk>, guard: &RunGuard) -> (Shared, SessionReconcile) {
        let folder = desk.databases.paths().config_dir().to_owned();
        let starting = Starting::new(guard, &folder).unwrap();
        let known = AgentSide::new(&starting, &folder, Arc::new(desk.boot.anywhere())).unwrap();
        let mut shared = Shared::new(desk, PageNumbers::default(), AgentParts::none(NoAgents));
        let window = Rc::new(shared.window.clone());
        let mut made = None;
        Registration::default().register(window, None, |context| {
            let parts = PartsOfCore::new(desk, &mut shared, context, (&starting, &known), None);
            made = Some(parts.unwrap().board.settings.reconcile.clone());
        });
        (shared, made.unwrap())
    }
}
