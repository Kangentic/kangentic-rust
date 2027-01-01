//! What `registerAllIpc` itself hears from the sessions.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_ipc_task_handlers::projects::SessionsByProject;
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::RemoteCommandTerminals;
use kangentic_pty_sessions::events::{EventKind, Events, ManagerEvent, Subscription};
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{Project, Session, SessionStatus};
use kangentic_workflows::app::Projects;

use crate::app::{Background, Failure, HANDLER_STEP, Reports, Sessions};

/// How the start of the app comes to rest (`boot-settle.ts`).
pub trait BootSettle {
    /// `noteAgentStarting`
    fn note_agent_starting(&self);

    /// `whenBootSettled`
    fn settled(&self) -> LocalBoxFuture<'static, ()>;
}

/// Counts an agent as starting when its session first runs, and again when it first draws, until the start of the app
/// has settled. So that is not before the last agent that came back is up.
pub fn count_starting_agents(
    events: &Events,
    boot: &Rc<dyn BootSettle>,
    background: &dyn Background,
) {
    let started: RefCell<HashSet<String>> = RefCell::default();
    let counting = Rc::clone(boot);
    let changed = events.on(EventKind::SessionChanged, move |event| {
        let ManagerEvent::SessionChanged {
            session_id,
            session,
        } = event
        else {
            return;
        };
        if session.status == SessionStatus::Running
            && started.borrow_mut().insert(session_id.clone())
        {
            counting.note_agent_starting();
        }
    });
    let counting = Rc::clone(boot);
    let drew = events.on(EventKind::FirstOutput, move |_| {
        counting.note_agent_starting()
    });
    let settled = boot.settled();
    background.spawn(Box::pin(async move {
        settled.await;
        drop((changed, drew));
    }));
}

/// The rows of the Command Terminals that run on SSH hosts.
pub trait RemoteRows {
    /// `updateRemoteCommandTerminalConversation`
    ///
    /// # Errors
    /// When the row cannot be written, here and below.
    fn set_conversation(
        &self,
        project_id: &str,
        session_id: &str,
        agent_session_id: &str,
    ) -> Result<(), Failure>;

    /// `listRemoteCommandTerminals`: the conversation of each terminal on the project's host. One that said nothing yet
    /// has none.
    ///
    /// # Errors
    /// When the rows cannot be read.
    fn conversations(&self, project_id: &str) -> Result<Vec<Option<String>>, Failure>;

    /// `endRemoteCommandTerminal`
    ///
    /// # Errors
    /// See [`RemoteRows::set_conversation`].
    fn end(&self, project_id: &str, session_id: &str) -> Result<(), Failure>;

    /// `settleFailedRemoteCommandTerminal`, which begins with this call.
    fn settle_failed(&self, project: Project, session_id: String);
}

/// The real [`RemoteRows`].
pub struct RowsOfHosts {
    pub terminals: Rc<RemoteCommandTerminals>,
    pub background: Rc<dyn Background>,
}

impl RemoteRows for RowsOfHosts {
    fn set_conversation(
        &self,
        project_id: &str,
        session_id: &str,
        agent_session_id: &str,
    ) -> Result<(), Failure> {
        self.terminals
            .set_conversation(project_id, session_id, agent_session_id)
    }

    fn conversations(&self, project_id: &str) -> Result<Vec<Option<String>>, Failure> {
        let records = self.terminals.list(project_id)?;
        Ok(records
            .into_iter()
            .map(|record| record.agent_session_id)
            .collect())
    }

    fn end(&self, project_id: &str, session_id: &str) -> Result<(), Failure> {
        self.terminals.end(project_id, session_id)
    }

    fn settle_failed(&self, project: Project, session_id: String) {
        let terminals = Rc::clone(&self.terminals);
        crate::register_all::detached::detach(&*self.background, async move {
            terminals.settle_failed(&project, &session_id).await;
        });
    }
}

impl fmt::Debug for RowsOfHosts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RowsOfHosts")
            .finish_non_exhaustive()
    }
}

/// Keeps the row of a Command Terminal on a host right: which conversation it holds, and that it is over.
#[derive(Clone)]
pub struct RemoteTerminalRows {
    pub sessions: Rc<dyn Sessions>,
    pub projects: Rc<dyn Projects>,
    pub rows: Rc<dyn RemoteRows>,
    pub reports: Rc<dyn Reports>,
}

impl RemoteTerminalRows {
    /// Hears `agent-session-id` and `session-removed` until the answer is dropped.
    pub fn listen(self, events: &Events) -> [Subscription; 2] {
        let this = Rc::new(self);
        let rows = Rc::clone(&this);
        let named = events.on(EventKind::AgentSessionId, move |event| {
            if let ManagerEvent::AgentSessionId {
                session_id,
                project_id,
                agent_session_id,
                ..
            } = event
            {
                rows.conversation_known(session_id, project_id, agent_session_id);
            }
        });
        let removed = events.on(EventKind::SessionRemoved, move |event| {
            if let ManagerEvent::SessionRemoved {
                session_id,
                session,
            } = event
            {
                this.removed(session_id, session);
            }
        });
        [named, removed]
    }

    fn remote_project(&self, project_id: &str) -> Result<Option<Project>, Failure> {
        let project = self.projects.get(project_id)?;
        Ok(project.filter(|project| project.remote.is_some()))
    }

    fn conversation_known(&self, session_id: &str, project_id: &str, agent_session_id: &str) {
        let session = self.sessions.get(session_id);
        if !session.is_some_and(|session| is_command_terminal_session(&session)) {
            return;
        }
        let noted = self
            .remote_project(project_id)
            .and_then(|project| match project {
                Some(_) => self
                    .rows
                    .set_conversation(project_id, session_id, agent_session_id),
                None => Ok(()),
            });
        self.report("remote_conversation", noted);
    }

    fn removed(&self, session_id: &str, session: &Session) {
        if !is_command_terminal_session(session) {
            return;
        }
        // A start that was called off in the queue never got to the host. One that failed may only have lost the
        // host's answer, so the host is asked.
        let failed = session.exit_code.is_some_and(|code| code.get() == -1.0)
            && session.command_terminal_respawn != Some(true);
        let ended = self
            .remote_project(&session.project_id)
            .and_then(|project| match project {
                Some(project) if failed => {
                    self.rows.settle_failed(project, session_id.to_owned());
                    Ok(())
                }
                Some(_) => self.rows.end(&session.project_id, session_id),
                None => Ok(()),
            });
        self.report("remote_end", ended);
    }

    fn report(&self, step: &'static str, done: Result<(), Failure>) {
        if let Err(error) = done {
            let tags = [("area", "command_terminal"), ("step", step)];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
        }
    }
}

impl fmt::Debug for RemoteTerminalRows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemoteTerminalRows")
            .finish_non_exhaustive()
    }
}

/// What the terminal host took down when it was lost, by project.
#[derive(Debug)]
pub struct LostToHost<Terminal> {
    pub sessions: SessionsByProject,
    pub terminals: IndexMap<String, Vec<Terminal>>,
}

impl<Terminal> Default for LostToHost<Terminal> {
    fn default() -> Self {
        Self {
            sessions: SessionsByProject::default(),
            terminals: IndexMap::new(),
        }
    }
}

/// What the loss of the terminal host asks of the app. `Terminal` is what comes back of a Command Terminal.
pub trait HostRecovery {
    type Terminal: 'static;

    /// `getSessionProjectId`
    fn project_of(&self, session_id: &str) -> Option<String>;

    /// `claimLostCommandTerminal`
    fn claim_lost(&self, session: &Session) -> Option<Self::Terminal>;

    /// `recoverSessionsAfterPtyHostLoss`, which begins with this call.
    fn recover(&self, lost: LostToHost<Self::Terminal>);
}

/// Notes what the terminal host took down, and brings it back once there is a new one.
#[derive(Debug, Clone, Copy)]
pub struct HostLosses;

impl HostLosses {
    /// Hears the sessions until the answer is dropped. The history has to listen already: it lets go of the
    /// conversation that is claimed here.
    pub fn listen<Recovery: HostRecovery + 'static>(
        events: &Events,
        recovery: &Rc<Recovery>,
    ) -> [Subscription; 3] {
        let lost: Rc<RefCell<LostToHost<Recovery::Terminal>>> = Rc::default();
        let (app, noted) = (Rc::clone(recovery), Rc::clone(&lost));
        // The row of a Command Terminal goes when the end of its terminal is told, which is before `pty-host-lost`.
        let removed = events.on(EventKind::SessionRemoved, move |event| {
            let ManagerEvent::SessionRemoved { session, .. } = event else {
                return;
            };
            if let Some(terminal) = app.claim_lost(session) {
                let mut noted = noted.borrow_mut();
                let of_project = noted.terminals.entry(session.project_id.clone());
                of_project.or_default().push(terminal);
            }
        });
        let (app, noted) = (Rc::clone(recovery), Rc::clone(&lost));
        let gone = events.on(EventKind::HostLost, move |event| {
            let ManagerEvent::HostLost { session_ids } = event else {
                return;
            };
            for session_id in session_ids {
                if let Some(project_id) = app.project_of(session_id).filter(|id| !id.is_empty()) {
                    let mut noted = noted.borrow_mut();
                    let of_project = noted.sessions.entry(project_id).or_default();
                    of_project.insert(session_id.clone());
                }
            }
        });
        let app = Rc::clone(recovery);
        let back = events.on(EventKind::HostRestarted, move |_| {
            let lost = lost.take();
            if !lost.sessions.is_empty() || !lost.terminals.is_empty() {
                app.recover(lost);
            }
        });
        [removed, gone, back]
    }
}
