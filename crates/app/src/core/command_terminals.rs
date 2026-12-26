//! The Command Terminals: their slots, the conversations they had, what they leave running, and their names. Only in the
//! test container, because only there an agent runs.
//!
//! The rules are in `kangentic-app-messages` and `kangentic-app-services`. Here their parts are made in the order of the
//! original, and hear the session manager.

use std::cell::{OnceCell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{CliPlace, CliTargets};
use kangentic_agent_core::project_context::AppFiles;
use kangentic_agent_launch::board_prompts::{
    BOARD_PROMPT_SUBMIT_SOURCE, interpolate_prompt_without_task, resolve_saved_prompt_message,
};
use kangentic_app_messages::app::Windows;
use kangentic_app_messages::command_terminals::{
    AppGit, CliSearch, CommandTerminalParts, CommandTerminalSlots, CommandTerminals, LostCommandTerminal,
    OpeningPrompts, SavedPrompts, TerminalClis,
};
use kangentic_app_messages::ipc_context::IpcContext;
use kangentic_app_messages::register_all::answers::{
    HistoryAnswers, HistoryPlaces, LeftoverAnswers, TaskReaps, TerminalIndex, TerminalReaps,
};
use kangentic_app_messages::register_all::listeners::{
    HostLosses, HostRecovery, LostToHost, RemoteRows, RemoteTerminalRows, RowsOfHosts,
};
use kangentic_app_messages::sessions_in_app::{AppSessionManager, AppTerminalRestores};
use kangentic_app_messages_tasks::projects::{HostedTerminals, ProjectMessages, TerminalRestores};
use kangentic_app_services::app::SessionListener;
use kangentic_app_services::app::{AgentSessionReport, EventListener, Failure, SessionEvents, UsageListener};
use kangentic_app_services::command_terminal_background_session::EndedCommandTerminals;
use kangentic_app_services::command_terminal_browser::{
    CommandTerminalBrowserCleanup, CommandTerminalBrowserParts, SlotBrowsers,
};
use kangentic_app_services::command_terminal_history::{CommandTerminalHistory, CommandTerminalHistoryParts};
use kangentic_app_services::command_terminal_leftovers::{
    CommandTerminalLeftoverParts, CommandTerminalLeftoverReaper, ReapReportHold,
};
use kangentic_app_services::project_repos::ProjectRepos;
use kangentic_app_services::remote_command_terminals::{
    RemoteCommandTerminalParts, RemoteCommandTerminals, TerminalHosts,
};
use kangentic_app_services::spawn_failure::LaunchReports;
use kangentic_app_services::task_cleanup::AccountStops;
use kangentic_app_services::task_cleanup::outside::ReapCaller;
use kangentic_automations::app::PasteErrors;
use kangentic_automations::turn_app::{AgentMessage, AgentSessions, PasteOptions, TerminalPaste};
use kangentic_automations::turn_end::{AgentMessages, OpeningPrompt};
use kangentic_automations::{AbortController, ChokepointReports};
use kangentic_browser_sessions::annotation_drafts::{self, AnnotationDrafts};
use kangentic_browser_sessions::state_files::{BrowserUrlStore, CommandTerminalBrowserStore};
use kangentic_database::SystemStamps;
use kangentic_i18n::language;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::reports::task_reap::TaskReapReportHold;
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::remote_launch::{LaunchAgent, RemoteLaunch};
use kangentic_remote_link::protocol::messages::HelperSessionRecord;
use kangentic_search_index::retrieval_service::RetrievalService;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{
    AutoCommandMode, BoardPromptSendResult, BoardPromptSendResultOutcome, CommandTerminalHistorySearchResult,
    Project, Session, SshHostConnectionState,
};
use kangentic_transitions::main_thread::Listening;
use kangentic_transitions::transition_engine::{StartCli, StartHosts};
use kangentic_workflow_core::agent_app::Background as _;

use super::agents::AgentSide;
use super::board::BoardSide;
use super::browsers::BrowserSide;
use super::desk::Desk;
use super::git::{GitSide, Writers};
use super::live::LiveAgents;
use super::live_sessions::HeldReport;
use super::naming::TerminalNames;
use super::no_agents::NoPanes;
use super::shared::{AppProjects, OnTheDesk, Shared};
use super::spawns::LiveStarts;
use super::tools::files_of;

/// What [`CommandTerminalSide::new`] is made of.
pub struct TerminalsFrom<'a> {
    pub context: &'a Rc<IpcContext>,
    pub live: &'a LiveAgents,
    pub started: &'a LiveStarts,
    pub launches: &'a Rc<dyn LaunchReports>,
    pub known: &'a AgentSide,
    pub git: &'a GitSide,
    pub board: &'a BoardSide,
    pub browsers: &'a BrowserSide,
    pub index: &'a Arc<RetrievalService>,
    /// The agent that gives the names.
    pub writers: &'a Writers,
}

/// Made once for the whole core.
pub struct CommandTerminalSide {
    pub terminals: Rc<CommandTerminals>,
    pub history: Rc<CommandTerminalHistory>,
    remotes: Rc<RemoteCommandTerminals>,
    leftovers: Rc<CommandTerminalLeftoverReaper>,
    names: TerminalNames,
    app: Rc<AppSessionManager>,
    projects: AppProjects,
    reports: Rc<ChokepointReports>,
    manager: Rc<SessionManager>,
    heard: Rc<RefCell<Vec<Subscription>>>,
}

impl CommandTerminalSide {
    /// Has to be called on the desk's thread, inside its `LocalSet`.
    pub fn new(desk: &Desk, shared: &Shared, from: &TerminalsFrom<'_>) -> Self {
        let live = from.live;
        let agents = Rc::new(live.agents.clone());
        let settings = Rc::new(shared.settings.clone());
        let events = Rc::new(ManagerEvents(Rc::clone(&live.side.manager)));
        // The history asks two parts that are made with it.
        let later = Rc::new(AfterHistory::default());
        let claiming = Rc::clone(&later);
        let history = CommandTerminalHistory::new(CommandTerminalHistoryParts {
            sessions: live.app.clone(),
            events: events.clone(),
            databases: Rc::new(shared.projects.clone()),
            stamps: Rc::new(SystemStamps),
            app: Rc::new(HistoryAnswers {
                agents: agents.clone(),
                places: Rc::new(Places(Arc::clone(&from.known.targets))),
                index: Rc::new(Index(Arc::clone(from.index))),
                windows: Rc::new(shared.window.clone()) as Rc<dyn Windows>,
                projects: Rc::new(shared.projects.clone()),
                remote: later.clone(),
                claim_restore: Rc::new(move |project_id| {
                    if let Some(terminals) = claiming.terminals.get().and_then(Weak::upgrade) {
                        terminals.claim_restore(project_id);
                    }
                }),
                reports: shared.reports.clone(),
            }),
            reports: shared.reports.clone(),
            background: Rc::new(OnTheDesk),
            timers: Rc::clone(&desk.timers),
            locale: Rc::new(language),
        });
        let slots = CommandTerminalSlots::new(settings.clone());
        let browsers = CommandTerminalBrowserCleanup::install(CommandTerminalBrowserParts {
            sessions: live.app.clone(),
            events: events.clone(),
            starts: slots.clone(),
            browsers: Rc::new(slot_browsers(desk, live, from.browsers)),
            window: Rc::new(shared.window.clone()),
            pop_outs: shared.pop_outs.clone(),
            repos: shared.repos(),
            app: Rc::new(shared.running.clone()),
            reports: shared.reports.clone(),
            background: Rc::new(OnTheDesk),
            timers: Rc::clone(&desk.timers),
        });
        let remotes = RemoteCommandTerminals::new(RemoteCommandTerminalParts {
            repos: shared.repos(),
            hosts: Rc::new(NoTerminalHosts),
            sessions: live.app.clone(),
            agents: agents.clone(),
            history: Rc::clone(&history),
            app: Rc::new(shared.running.clone()),
            reports: shared.reports.clone(),
            background: Rc::new(OnTheDesk),
            platform: Platform::current(),
        });
        // The core has one of these, so nobody has set them.
        let _ = later.remotes.set(Rc::downgrade(&remotes));

        let ended = EndedCommandTerminals {
            agents: agents.clone(),
            settings: settings.clone(),
            sessions: live.app.clone(),
            accounts: Rc::new(AccountStops(Arc::clone(&shared.agents.accounts))),
        };
        let cleanup = Rc::new(from.board.deletion.cleanup.clone());
        let reporter = Rc::clone(&live.side.reaps);
        let reaps = |caller| {
            let reporter = Rc::clone(&reporter);
            Rc::new(TerminalReaps {
                reaps: Rc::new(Rc::clone(&cleanup)) as Rc<dyn TaskReaps>,
                caller,
                holds: Rc::new(move || {
                    let held = HeldReport(TaskReapReportHold::new(Rc::clone(&reporter)));
                    Rc::new(held) as Rc<dyn ReapReportHold>
                }),
            })
        };
        let leftovers = CommandTerminalLeftoverReaper::new(CommandTerminalLeftoverParts {
            sessions: live.app.clone(),
            events,
            app: Rc::new(LeftoverAnswers {
                app: Rc::new(shared.running.clone()),
                reaps: reaps(ReapCaller::CommandTerminal),
                sessions: live.app.clone(),
                starts: slots.clone(),
                ended: Rc::new(ended.clone()),
            }),
            background: Rc::new(OnTheDesk),
            timers: Rc::clone(&desk.timers),
            locale: Rc::new(language),
        });

        let starts = &from.started.spawns.engines.starts;
        let terminals = CommandTerminals::new(CommandTerminalParts {
            repos: shared.repos(),
            sessions: live.app.clone(),
            agents,
            clis: Rc::new(Clis(Rc::clone(&starts.hosts))),
            hosts: Rc::clone(&starts.hosts),
            accounts: Rc::clone(&starts.accounts),
            background_stops: Rc::new(AccountStops(Arc::clone(&shared.agents.accounts))),
            ended,
            settings,
            git: Rc::new(AppGit(Arc::new(from.git.worktrees.git().clone()))),
            disk: starts.disk.clone(),
            shims: Arc::clone(&starts.shims),
            holds: Rc::clone(&starts.holds),
            is_slash_command: Rc::clone(&starts.is_slash_command),
            tool_server: from.context.clone(),
            prompts: Rc::new(Prompts {
                files: files_of(desk),
                repos: shared.repos(),
                sessions: Rc::clone(&shared.agents.typing),
                terminal: Rc::clone(&shared.agents.paste),
                paste_errors: Rc::clone(&shared.agents.paste_errors),
            }),
            openings: Rc::new(Openings(Rc::clone(&shared.messaging.messages))),
            remotes: Rc::clone(&remotes),
            history: Rc::clone(&history),
            browsers,
            slots,
            reaps: reaps(ReapCaller::LostCommandTerminal),
            launches: Rc::clone(from.launches),
            // The port counts no use of anything.
            feature_used: Rc::new(|_| {}),
            app: Rc::new(shared.running.clone()),
            reports: shared.reports.clone(),
            background: Rc::new(OnTheDesk),
            timers: Rc::clone(&desk.timers),
            locale: Rc::new(language),
        });
        let _ = later.terminals.set(Rc::downgrade(&terminals));
        Self {
            names: TerminalNames::new(desk, shared, live, from.writers),
            terminals,
            history,
            remotes,
            leftovers,
            app: live.app.clone(),
            projects: shared.projects.clone(),
            reports: shared.reports.clone(),
            manager: Rc::clone(&live.side.manager),
            heard: Rc::default(),
        }
    }

    /// What opens again with a project.
    pub fn restores(&self) -> Rc<dyn TerminalRestores> {
        Rc::new(AppTerminalRestores {
            terminals: Rc::clone(&self.terminals),
            background: Rc::new(OnTheDesk),
        })
    }

    pub fn hosted(&self) -> Rc<dyn HostedTerminals> {
        Rc::new(Rc::clone(&self.remotes))
    }

    /// Hears the prompts that a terminal is named after.
    pub fn hear_names(&self) {
        let heard = self.names.hear(&self.manager);
        self.heard.borrow_mut().extend(heard);
    }

    pub fn start_leftovers(&self) {
        self.leftovers.start();
    }

    pub fn start_history(&self) {
        self.history.start();
    }

    /// Hears what the rows of the terminals on hosts are kept by.
    pub fn hear_rows(&self) {
        let rows = RemoteTerminalRows {
            sessions: self.app.clone(),
            projects: Rc::new(self.projects.clone()),
            rows: Rc::new(RowsOfHosts {
                terminals: Rc::clone(&self.remotes),
                background: Rc::new(OnTheDesk),
            }),
            reports: self.reports.clone(),
        };
        let heard = rows.listen(self.manager.events());
        self.heard.borrow_mut().extend(heard);
    }

    /// Hears that the program with the terminals ended. The history has to hear the sessions before this does.
    pub fn hear_host_losses(&self, projects: &Rc<ProjectMessages>) {
        let recovery = Rc::new(Recovery {
            manager: Rc::clone(&self.manager),
            terminals: Rc::clone(&self.terminals),
            projects: Rc::clone(projects),
        });
        let heard = HostLosses::listen(self.manager.events(), &recovery);
        self.heard.borrow_mut().extend(heard);
    }

    /// Stops hearing. What the terminals left running stays, as in the original.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let (heard, names) = (Rc::clone(&self.heard), self.names.clone());
        let (leftovers, history) = (Rc::clone(&self.leftovers), Rc::clone(&self.history));
        move || {
            drop(heard.take());
            names.dispose();
            leftovers.dispose();
            history.dispose();
        }
    }
}

/// The panes of a slot's browser, which end with its terminal.
fn slot_browsers(desk: &Desk, live: &LiveAgents, browsers: &BrowserSide) -> SlotBrowsers {
    let parts = &browsers.parts;
    SlotBrowsers {
        shells: live.shells.clone(),
        registry: Arc::clone(&browsers.registry),
        lanes: Arc::clone(&browsers.lanes),
        reasons: Arc::clone(&browsers.reasons),
        viewports: Arc::clone(&parts.viewports),
        throttles: Arc::clone(&parts.throttles),
        addresses: Arc::new(BrowserUrlStore::new(Arc::new(NoPanes))),
        layouts: Arc::new(CommandTerminalBrowserStore::new(Arc::new(NoPanes))),
        drafts: Arc::new(AnnotationDrafts::new(
            Arc::new(annotation_drafts::LocalDisk),
            desk.runtime.clone(),
        )),
    }
}

/// `sessionManager.on`, for the services.
struct ManagerEvents(Rc<SessionManager>);

impl ManagerEvents {
    fn on(&self, kind: EventKind, listener: impl Fn(&ManagerEvent) + 'static) -> Listening {
        Box::new(self.0.events().on(kind, listener))
    }
}

impl SessionEvents for ManagerEvents {
    fn on_removed(&self, listener: SessionListener) -> Listening {
        self.on(EventKind::SessionRemoved, move |event| {
            if let ManagerEvent::SessionRemoved { session_id, session } = event {
                listener(session_id, Some(session));
            }
        })
    }

    fn on_changed(&self, listener: SessionListener) -> Listening {
        self.on(EventKind::SessionChanged, move |event| {
            if let ManagerEvent::SessionChanged { session_id, session } = event {
                listener(session_id, Some(session));
            }
        })
    }

    fn on_agent_session_id(&self, listener: Rc<dyn Fn(AgentSessionReport<'_>)>) -> Listening {
        self.on(EventKind::AgentSessionId, move |event| {
            if let ManagerEvent::AgentSessionId {
                session_id,
                task_id,
                project_id,
                agent_session_id,
            } = event
            {
                listener(AgentSessionReport {
                    session_id,
                    task_id,
                    project_id,
                    agent_session_id,
                });
            }
        })
    }

    fn on_event(&self, listener: EventListener) -> Listening {
        self.on(EventKind::Event, move |event| {
            if let ManagerEvent::Event { session_id, event } = event {
                listener(session_id, event);
            }
        })
    }

    fn on_usage(&self, listener: UsageListener) -> Listening {
        self.on(EventKind::Usage, move |event| {
            if let ManagerEvent::Usage { session_id, usage } = event {
                listener(session_id, usage);
            }
        })
    }
}

/// What the history asks, and is made after it. It does not keep them, because both have the history.
#[derive(Default)]
struct AfterHistory {
    remotes: OnceCell<Weak<RemoteCommandTerminals>>,
    terminals: OnceCell<Weak<CommandTerminals>>,
}

impl AfterHistory {
    fn rows(&self) -> Option<RowsOfHosts> {
        Some(RowsOfHosts {
            terminals: self.remotes.get()?.upgrade()?,
            background: Rc::new(OnTheDesk),
        })
    }
}

impl RemoteRows for AfterHistory {
    fn set_conversation(
        &self,
        project_id: &str,
        session_id: &str,
        agent_session_id: &str,
    ) -> Result<(), Failure> {
        self.rows().map_or(Ok(()), |rows| {
            rows.set_conversation(project_id, session_id, agent_session_id)
        })
    }

    fn conversations(&self, project_id: &str) -> Result<Vec<Option<String>>, Failure> {
        self.rows()
            .map_or_else(|| Ok(Vec::new()), |rows| rows.conversations(project_id))
    }

    fn end(&self, project_id: &str, session_id: &str) -> Result<(), Failure> {
        self.rows()
            .map_or(Ok(()), |rows| rows.end(project_id, session_id))
    }

    fn settle_failed(&self, project: Project, session_id: String) {
        if let Some(rows) = self.rows() {
            rows.settle_failed(project, session_id);
        }
    }
}

/// Whether the disk of a place may be read with nobody asking.
struct Places(Arc<CliTargets>);

impl HistoryPlaces for Places {
    fn may_read(&self, place: Option<CliPlace>) -> LocalBoxFuture<'static, bool> {
        let targets = Arc::clone(&self.0);
        Box::pin(async move { targets.may_read_place_unattended(place.as_ref()).await })
    }
}

/// The text of the conversations, in the search index.
struct Index(Arc<RetrievalService>);

impl TerminalIndex for Index {
    fn schedule(&self, project_id: &str, agent_session_id: &str) {
        self.0
            .schedule_command_terminal_index(project_id, agent_session_id);
    }

    fn search(
        &self,
        project_id: &str,
        query: &str,
    ) -> LocalBoxFuture<'static, Result<CommandTerminalHistorySearchResult, Failure>> {
        let index = Arc::clone(&self.0);
        let (project_id, query) = (project_id.to_owned(), query.to_owned());
        Box::pin(async move { Ok(index.search_command_terminal_text(&project_id, &query).await) })
    }
}

/// `resolveSpawnCli`, for a terminal.
struct Clis(Rc<dyn StartHosts>);

impl TerminalClis for Clis {
    fn find<'a>(&'a self, search: CliSearch<'a>) -> LocalBoxFuture<'a, Result<Option<StartCli>, Failure>> {
        let project = Some(search.project_path);
        Box::pin(async move {
            if search.require_remote && !self.0.runs_on_host(project, search.cwd, search.agent).await? {
                let refusal = "The project host is not available. Reconnect it and try again.";
                return Err(RefusalError::new(refusal).into());
            }
            let found = self.0.find_cli(project, search.cwd, search.agent, search.chosen);
            Ok(found.await?)
        })
    }

    /// The core connects to no host.
    fn link_state(&self, _host_id: &str) -> Option<SshHostConnectionState> {
        None
    }
}

/// The core connects to no host, so none has a terminal of ours.
struct NoTerminalHosts;

impl TerminalHosts for NoTerminalHosts {
    fn is_connected(&self, _host_id: &str) -> bool {
        false
    }

    fn sessions(
        &self,
        _host_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<HelperSessionRecord>, HostError>> {
        Box::pin(async { Err(HostError::new("the core is connected to no host")) })
    }

    fn resolve_launch<'a>(
        &'a self,
        _project_path: &'a str,
        _cwd: &'a str,
        _agent: LaunchAgent<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<RemoteLaunch>, HostError>> {
        Box::pin(async { Ok(None) })
    }
}

/// `sendBoardPromptToCommandTerminal`. The one of `agent-launch` is the same for a host with threads of its own.
#[derive(Clone)]
struct Prompts {
    files: AppFiles,
    repos: ProjectRepos,
    sessions: Rc<dyn AgentSessions>,
    terminal: Rc<dyn TerminalPaste>,
    paste_errors: Rc<dyn PasteErrors>,
}

impl Prompts {
    /// The session with the folder of its own project. The page may be in a window of its own, so the open project says
    /// nothing.
    fn running(&self, session_id: Option<&str>) -> Result<Option<(Session, String)>, Failure> {
        let session = session_id.and_then(|id| self.sessions.get(id));
        let ours =
            session.filter(|session| is_command_terminal_session(session) && !session.project_id.is_empty());
        let Some(session) = ours else { return Ok(None) };
        let path = self.repos.context(Some(&session.project_id))?.project_path;
        let path = path.filter(|path| !path.is_empty());
        Ok(path.map(|path| (session, path)))
    }

    async fn paste(&self, session_id: Option<String>, prompt_id: Option<String>) -> Result<(), Failure> {
        let (session, project_path) = self
            .running(session_id.as_deref())?
            .ok_or_else(|| RefusalError::new("That Command Terminal is no longer running."))?;
        let message =
            resolve_saved_prompt_message(&self.files, &project_path, prompt_id.as_deref(), language())?;
        // A terminal has no task to hold the prompt for.
        if !self.sessions.is_writable(&session.id) || self.sessions.is_agent_starting(&session.id) {
            let refusal = "That Command Terminal is still starting. Try again in a moment.";
            return Err(RefusalError::new(refusal).into());
        }
        // The person picked the prompt from a menu, so it is their message.
        let options = PasteOptions {
            source: BOARD_PROMPT_SUBMIT_SOURCE.to_owned(),
            bracketed: true,
            is_from_person: true,
            ..PasteOptions::default()
        };
        let message = interpolate_prompt_without_task(&message);
        let pasted = self.terminal.submit(&session.id, &message, options).await;
        pasted.map_err(|error| {
            let told = self.paste_errors.sender_message(&*error);
            told.map_or(error, |told| RefusalError::new(told).into())
        })
    }
}

impl SavedPrompts for Prompts {
    fn message(&self, project_path: &str, prompt_id: &str) -> Result<String, Failure> {
        Ok(resolve_saved_prompt_message(
            &self.files,
            project_path,
            Some(prompt_id),
            language(),
        )?)
    }

    fn send(
        &self,
        session_id: Option<&str>,
        prompt_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<BoardPromptSendResult, Failure>> {
        let this = self.clone();
        let (session_id, prompt_id) = (session_id.map(str::to_owned), prompt_id.map(str::to_owned));
        Box::pin(async move {
            this.paste(session_id, prompt_id).await?;
            Ok(BoardPromptSendResult {
                outcome: BoardPromptSendResultOutcome::Sent,
            })
        })
    }
}

/// The first prompt of a terminal, when it is too long for the command.
struct Openings(Rc<AgentMessages>);

impl OpeningPrompts for Openings {
    fn queued_started(&self, session_id: &str) -> LocalBoxFuture<'static, bool> {
        let (messages, session_id) = (Rc::clone(&self.0), session_id.to_owned());
        Box::pin(async move { messages.queued_session_started(&session_id, None).await })
    }

    fn deliver(&self, task_id: &str, session_id: &str, prompt: &str) -> LocalBoxFuture<'static, bool> {
        let messages = Rc::clone(&self.0);
        let opening = OpeningPrompt {
            message: AgentMessage {
                task_id: task_id.to_owned(),
                session_id: session_id.to_owned(),
                message: prompt.to_owned(),
                mode: AutoCommandMode::Immediate,
                verifier: None,
                freshly_spawned: true,
            },
            // Nobody calls it off.
            signal: AbortController::new().signal().clone(),
            is_single_submit: true,
        };
        Box::pin(async move { messages.deliver_opening_prompt(opening).await.is_none() })
    }
}

/// `recoverSessionsAfterPtyHostLoss`, and the terminals that ended with that program.
struct Recovery {
    manager: Rc<SessionManager>,
    terminals: Rc<CommandTerminals>,
    projects: Rc<ProjectMessages>,
}

impl HostRecovery for Recovery {
    type Terminal = LostCommandTerminal;

    fn project_of(&self, session_id: &str) -> Option<String> {
        self.manager.sessions().session_project_id(session_id)
    }

    fn claim_lost(&self, session: &Session) -> Option<LostCommandTerminal> {
        self.terminals.claim_lost(Some(session))
    }

    fn recover(&self, lost: LostToHost<LostCommandTerminal>) {
        let (projects, terminals) = (Rc::clone(&self.projects), Rc::clone(&self.terminals));
        OnTheDesk.spawn(Box::pin(async move {
            let restore = async |project_id: &str, lost: Vec<LostCommandTerminal>| {
                terminals.restore_lost(project_id, &lost).await;
                Ok(())
            };
            let recovered = projects
                .recover_after_host_loss(&lost.sessions, lost.terminals, restore)
                .await;
            if let Err(error) = recovered {
                tracing::error!("[pty-host] recovering sessions after the host restarted failed: {error}");
            }
        }));
    }
}
