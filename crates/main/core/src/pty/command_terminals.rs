//! The Command Terminals: their slots, the conversations they had, what they leave running, and their names. Only
//! where `may_start.rs` lets agents start.
//!
//! The rules are in `kangentic-ipc-handlers` and `kangentic-ipc-task-lifecycle`. Here their parts are made in the order of the
//! original, and hear the session manager.

use std::cell::{OnceCell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTargets};
use kangentic_agent_core::project_context::AppFiles;
use kangentic_agent_launch::board_prompts::{
    BOARD_PROMPT_SUBMIT_SOURCE, interpolate_prompt_without_task, resolve_saved_prompt_message,
};
use kangentic_automations::app::PasteErrors;
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, AgentSessions, PasteOptions, TerminalPaste,
};
use kangentic_automations::turn_end::{AgentMessages, OpeningPrompt};
use kangentic_automations::{AbortController, ChokepointReports};
use kangentic_database::SystemStamps;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_i18n::language;
use kangentic_ipc_handlers::app::Windows;
use kangentic_ipc_handlers::command_terminals::{
    AppGit, CliSearch, CommandTerminalParts, CommandTerminalSlots, CommandTerminals,
    LostCommandTerminal, OpeningPrompts, SavedPrompts, TerminalClis,
};
use kangentic_ipc_handlers::register_all::answers::{
    HistoryAnswers, HistoryPlaces, LeftoverAnswers, TaskReaps, TerminalIndex, TerminalReaps,
};
use kangentic_ipc_handlers::register_all::ipc_context::IpcContext;
use kangentic_ipc_handlers::register_all::listeners::{
    HostLosses, HostRecovery, LostToHost, RemoteRows, RemoteTerminalRows, RowsOfHosts,
};
use kangentic_ipc_handlers::sessions::sessions_in_app::{AppSessionManager, AppTerminalRestores};
use kangentic_ipc_task_handlers::projects::{HostedTerminals, ProjectMessages, TerminalRestores};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::LaunchReports;
use kangentic_ipc_task_lifecycle::app::SessionListener;
use kangentic_ipc_task_lifecycle::app::{
    AgentSessionReport, EventListener, Failure, SessionEvents, UsageListener,
};
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::AccountStops;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::ReapCaller;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_background_session::EndedCommandTerminals;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_browser::{
    CommandTerminalBrowserCleanup, CommandTerminalBrowserParts, SlotBrowsers,
};
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_history::{
    CommandTerminalHistory, CommandTerminalHistoryParts,
};
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_leftovers::{
    CommandTerminalLeftoverParts, CommandTerminalLeftoverReaper, ReapReportHold,
};
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::{
    RemoteCommandTerminalParts, RemoteCommandTerminals,
};
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::reports::task_reap::TaskReapReportHold;
use kangentic_retrieval_index::retrieval_service::RetrievalService;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{
    AutoCommandMode, BoardPromptSendResult, BoardPromptSendResultOutcome,
    CommandTerminalHistorySearchResult, Project, Session, SshHostConnectionState,
};
use kangentic_transition_engine::main_thread::Listening;
use kangentic_transition_engine::transition_engine::{StartCli, StartHosts};
use kangentic_workflows::agent::agent_app::Background as _;

use super::live::LiveAgents;
use crate::agent::agents::AgentSide;
use crate::agent::naming::TerminalNames;
use crate::agent::spawns::LiveStarts;
use crate::agent::tools::files_of;
use crate::browser::browsers::BrowserSide;
use crate::desk::Desk;
use crate::git::{GitSide, Writers};
use crate::remote::hosts::HostsLater;
use crate::shared::{AppProjects, OnTheDesk, Shared};
use crate::transition_engine::board::BoardSide;
use kangentic_pty_session_access::sessions::HeldReport;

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
            browsers: Rc::new(slot_browsers(live, from.browsers)),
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
            hosts: Rc::new(desk.hosts.clone()),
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
            clis: Rc::new(Clis {
                starts: Rc::clone(&starts.hosts),
                hosts: desk.hosts.clone(),
            }),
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
fn slot_browsers(live: &LiveAgents, browsers: &BrowserSide) -> SlotBrowsers {
    let parts = &browsers.parts;
    SlotBrowsers {
        shells: live.shells.clone(),
        registry: Arc::clone(&browsers.registry),
        lanes: Arc::clone(&browsers.lanes),
        reasons: Arc::clone(&browsers.reasons),
        passkeys: Arc::clone(&browsers.passkeys),
        viewports: Arc::clone(&parts.viewports),
        throttles: Arc::clone(&parts.throttles),
        addresses: Arc::clone(&browsers.app.addresses),
        layouts: Arc::clone(&browsers.app.layouts),
        drafts: Arc::clone(&browsers.app.drafts),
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
            if let ManagerEvent::SessionRemoved {
                session_id,
                session,
            } = event
            {
                listener(session_id, Some(session));
            }
        })
    }

    fn on_changed(&self, listener: SessionListener) -> Listening {
        self.on(EventKind::SessionChanged, move |event| {
            if let ManagerEvent::SessionChanged {
                session_id,
                session,
            } = event
            {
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
        Box::pin(async move {
            Ok(index
                .search_command_terminal_text(&project_id, &query)
                .await)
        })
    }
}

/// `resolveSpawnCli`, for a terminal.
struct Clis {
    starts: Rc<dyn StartHosts>,
    hosts: HostsLater,
}

impl TerminalClis for Clis {
    fn find<'a>(
        &'a self,
        search: CliSearch<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<StartCli>, Failure>> {
        let project = Some(search.project_path);
        Box::pin(async move {
            if search.require_remote
                && !self
                    .starts
                    .runs_on_host(project, search.cwd, search.agent)
                    .await?
            {
                let refusal = "The project host is not available. Reconnect it and try again.";
                return Err(RefusalError::new(refusal).into());
            }
            let found = self
                .starts
                .find_cli(project, search.cwd, search.agent, search.chosen);
            Ok(found.await?)
        })
    }

    fn link_state(&self, host_id: &str) -> Option<SshHostConnectionState> {
        self.hosts.link_state(host_id)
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
        let ours = session.filter(|session| {
            is_command_terminal_session(session) && !session.project_id.is_empty()
        });
        let Some(session) = ours else { return Ok(None) };
        let path = self.repos.context(Some(&session.project_id))?.project_path;
        let path = path.filter(|path| !path.is_empty());
        Ok(path.map(|path| (session, path)))
    }

    async fn paste(
        &self,
        session_id: Option<String>,
        prompt_id: Option<String>,
    ) -> Result<(), Failure> {
        let (session, project_path) = self
            .running(session_id.as_deref())?
            .ok_or_else(|| RefusalError::new("That Command Terminal is no longer running."))?;
        let message = resolve_saved_prompt_message(
            &self.files,
            &project_path,
            prompt_id.as_deref(),
            language(),
        )?;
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

    fn deliver(
        &self,
        task_id: &str,
        session_id: &str,
        prompt: &str,
    ) -> LocalBoxFuture<'static, bool> {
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
                tracing::error!(
                    "[pty-host] recovering sessions after the host restarted failed: {error}"
                );
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_agent_launch::board_prompts::PromptFilesHost as _;
    use kangentic_agent_launch::conversation::TranscriptAnchor;
    use kangentic_automations::AbortSignal;
    use kangentic_automations::turn_end::turn_app::{TurnCompletion, TurnWait, TurnWaits};
    use kangentic_run_guard::RunGuard;
    use kangentic_shared_types::{BoardPromptEntry, BoardPromptScope, OwnPromptEntry};
    use serde_json::json;
    use tempfile::TempDir;
    use tokio::runtime::Handle;
    use tokio::task::LocalSet;

    use super::*;
    use crate::agent::agent_parts::AgentParts;
    use kangentic_agent_no_agents::no_agents::NoAgents;
    use kangentic_window::desktop::PageNumbers;

    /// One Command Terminal, and what the state of its agent is.
    struct OneTerminal {
        session: Session,
        is_writable: bool,
        is_starting: bool,
    }

    impl OneTerminal {
        fn takes_input(&self) -> bool {
            self.is_writable && !self.is_starting
        }
    }

    /// The agent waits for its user, and its terminal is quiet.
    struct TurnIsOver;

    impl TurnWaits for TurnIsOver {
        fn completion(&self, _: &str, _: TurnWait) -> LocalBoxFuture<'static, TurnCompletion> {
            Box::pin(async { TurnCompletion::Completed })
        }

        fn paint_give_up_ms(&self) -> f64 {
            NoAgents.paint_give_up_ms()
        }
    }

    impl AgentSessions for OneTerminal {
        fn get(&self, session_id: &str) -> Option<Session> {
            Some(self.session.clone()).filter(|session| session.id == session_id)
        }

        fn find_live_by_task(&self, task_id: &str) -> Option<Session> {
            NoAgents.find_live_by_task(task_id)
        }

        fn is_writable(&self, _session_id: &str) -> bool {
            self.is_writable
        }

        fn is_agent_starting(&self, _session_id: &str) -> bool {
            self.is_starting
        }

        fn agent_name(&self, session_id: &str) -> Option<String> {
            NoAgents.agent_name(session_id)
        }

        fn command_folder(&self, session_id: &str) -> Option<String> {
            NoAgents.command_folder(session_id)
        }

        fn queues_paste_mid_turn(&self, session_id: &str) -> bool {
            NoAgents.queues_paste_mid_turn(session_id)
        }

        fn is_in_bracketed_paste_mode(&self, _session_id: &str) -> bool {
            self.takes_input()
        }

        fn agent_launched(
            &self,
            session_id: &str,
            timeout_ms: f64,
            signal: &AbortSignal,
        ) -> LocalBoxFuture<'static, bool> {
            NoAgents.agent_launched(session_id, timeout_ms, signal)
        }

        fn agent_ready(&self, _session_id: &str) -> LocalBoxFuture<'static, bool> {
            Box::pin(std::future::ready(self.takes_input()))
        }

        fn input_ready(
            &self,
            _session_id: &str,
            _timeout_ms: f64,
            _signal: &AbortSignal,
        ) -> LocalBoxFuture<'static, bool> {
            Box::pin(std::future::ready(self.takes_input()))
        }

        fn read_pending_draft(
            &self,
            session_id: &str,
        ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
            NoAgents.read_pending_draft(session_id)
        }

        fn current_turn_anchor(&self, session_id: &str) -> Option<TranscriptAnchor> {
            NoAgents.current_turn_anchor(session_id)
        }
    }

    /// Notes the text of each paste, and whether it is one paste of a person.
    #[derive(Default)]
    struct Pasted(RefCell<Vec<(String, bool, bool)>>);

    impl TerminalPaste for Pasted {
        fn submit(
            &self,
            _session_id: &str,
            content: &str,
            options: PasteOptions,
        ) -> LocalBoxFuture<'static, Result<(), Failure>> {
            let paste = (
                content.to_owned(),
                options.bracketed,
                options.is_from_person,
            );
            self.0.borrow_mut().push(paste);
            Box::pin(async { Ok(()) })
        }
    }

    /// A paste that nobody saw arrive, and the words for who sent it.
    struct GivesUp;

    impl TerminalPaste for GivesUp {
        fn submit(
            &self,
            _session_id: &str,
            _content: &str,
            _options: PasteOptions,
        ) -> LocalBoxFuture<'static, Result<(), Failure>> {
            Box::pin(async { Err(Failure::from("a word for the log")) })
        }
    }

    impl PasteErrors for GivesUp {
        fn user_facing_detail(&self, _error: &(dyn Error + 'static)) -> Option<String> {
            None
        }

        fn wrote_nothing(&self, _error: &(dyn Error + 'static)) -> bool {
            false
        }

        fn reached_permission_prompt(&self, _error: &(dyn Error + 'static)) -> bool {
            false
        }

        fn sender_message(&self, error: &(dyn Error + 'static)) -> Option<String> {
            (error.to_string() == "a word for the log").then(|| "Nobody saw it arrive.".to_owned())
        }
    }

    /// The terminal `t` of the test project, which has one saved prompt, `p`.
    struct Sending {
        prompts: Prompts,
        pasted: Rc<Pasted>,
        desk: Desk,
        _folder: TempDir,
    }

    impl Sending {
        async fn new(is_writable: bool, is_starting: bool) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let guard = RunGuard::new(folder.path()).unwrap();
            let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
            let made = async {
                let desk = Desk::new(&guard, Handle::current(), timers).unwrap();
                let agents = AgentParts::none(NoAgents);
                let repos = Shared::new(&desk, PageNumbers::default(), agents).repos();
                (desk, repos)
            };
            let (desk, repos) = LocalSet::new().run_until(made).await;
            let project = desk.first_project().unwrap().unwrap();
            let session = json!({
                "id": "t", "taskId": "t", "projectId": project.id, "pid": null, "status": "running", "shell": "bash",
                "cwd": project.path, "startedAt": "2026-01-01T00:00:00.000Z", "exitCode": null, "resuming": false,
                "agentSessionId": null,
                "transient": true,
            });
            let files = files_of(&desk);
            let prompt = BoardPromptEntry::OwnPromptEntry(OwnPromptEntry {
                id: "p".to_owned(),
                name: "Say it".to_owned(),
                message: "Look at {{title}}this.\nThen say it.".to_owned(),
                icon: None,
                is_as_edited: false,
            });
            files
                .save_prompts(&project.path, BoardPromptScope::Team, &[prompt])
                .unwrap();
            let pasted = Rc::new(Pasted::default());
            let prompts = Prompts {
                files,
                repos,
                sessions: Rc::new(OneTerminal {
                    session: serde_json::from_value(session).unwrap(),
                    is_writable,
                    is_starting,
                }),
                terminal: pasted.clone(),
                paste_errors: Rc::new(NoAgents),
            };
            Self {
                prompts,
                pasted,
                desk,
                _folder: folder,
            }
        }

        async fn refused(&self, session_id: &str, prompt_id: &str) -> String {
            let sent = self.prompts.send(Some(session_id), Some(prompt_id)).await;
            assert!(self.pasted.0.borrow().is_empty(), "nothing is pasted");
            sent.unwrap_err().to_string()
        }
    }

    #[tokio::test]
    async fn a_saved_prompt_is_one_paste_without_the_variables_of_a_task() {
        let sending = Sending::new(true, false).await;
        let sent = sending.prompts.send(Some("t"), Some("p")).await.unwrap();
        assert_eq!(sent.outcome, BoardPromptSendResultOutcome::Sent);
        let pasted = "Look at this.\nThen say it.".to_owned();
        assert_eq!(sending.pasted.0.take(), [(pasted, true, true)]);
    }

    /// A terminal that opens with a saved prompt gets its text here, and fills in the variables later.
    #[tokio::test]
    async fn the_text_of_a_saved_prompt_is_given_as_it_was_saved() {
        let sending = Sending::new(true, false).await;
        let prompts = &sending.prompts;
        let project_path = prompts.sessions.get("t").unwrap().cwd;
        let text = prompts.message(&project_path, "p").unwrap();
        assert_eq!(text, "Look at {{title}}this.\nThen say it.");
        let removed = prompts.message(&project_path, "gone").unwrap_err();
        let words = "That prompt is no longer saved in this project.";
        assert_eq!(removed.to_string(), words);
    }

    #[tokio::test]
    async fn a_saved_prompt_that_cannot_be_pasted_says_why() {
        let starting = "That Command Terminal is still starting. Try again in a moment.";
        for (is_writable, is_starting) in [(true, true), (false, false)] {
            let sending = Sending::new(is_writable, is_starting).await;
            assert_eq!(sending.refused("t", "p").await, starting);
        }
        let sending = Sending::new(true, false).await;
        let removed = "That prompt is no longer saved in this project.";
        assert_eq!(sending.refused("t", "gone").await, removed);
        let ended = "That Command Terminal is no longer running.";
        assert_eq!(sending.refused("other", "p").await, ended);
        // A task, a workflow and a shell of a task have terminals too, and this menu is of none of them.
        for another in [
            json!({ "transient": false }),
            json!({ "workflowId": "w" }),
            json!({ "shellFor": { "kind": "task", "taskId": "t" } }),
            json!({ "projectId": "" }),
        ] {
            let mut sending = Sending::new(true, false).await;
            let mut session = json!(sending.prompts.sessions.get("t").unwrap());
            for (key, value) in another.as_object().unwrap() {
                session[key] = value.clone();
            }
            sending.prompts.sessions = Rc::new(OneTerminal {
                session: serde_json::from_value(session).unwrap(),
                is_writable: true,
                is_starting: false,
            });
            assert_eq!(sending.refused("t", "p").await, ended, "{another}");
        }
    }

    #[tokio::test]
    async fn who_sent_a_prompt_that_nobody_saw_arrive_is_told_so() {
        let mut sending = Sending::new(true, false).await;
        sending.prompts.terminal = Rc::new(GivesUp);
        sending.prompts.paste_errors = Rc::new(GivesUp);
        let told = sending.refused("t", "p").await;
        assert_eq!(told, "Nobody saw it arrive.");
    }

    /// Whoever opens a terminal hears from this answer that its prompt is not in it.
    #[tokio::test]
    async fn a_first_prompt_counts_as_sent_only_when_it_was_pasted() {
        for (is_starting, expected) in [(false, true), (true, false)] {
            let sending = Sending::new(true, is_starting).await;
            let agents = AgentParts {
                typing: Rc::clone(&sending.prompts.sessions),
                waits: Rc::new(TurnIsOver),
                paste: sending.pasted.clone(),
                ..AgentParts::none(NoAgents)
            };
            let delivers = async {
                let shared = Shared::new(&sending.desk, PageNumbers::default(), agents);
                let openings = Openings(Rc::clone(&shared.messaging.messages));
                openings.deliver("t", "t", "A long first prompt").await
            };
            let is_sent = LocalSet::new().run_until(delivers).await;
            assert_eq!(is_sent, expected);
            let paste = ("A long first prompt".to_owned(), false, false);
            let pasted: Vec<_> = expected.then_some(paste).into_iter().collect();
            assert_eq!(sending.pasted.0.take(), pasted);
        }
    }
}
