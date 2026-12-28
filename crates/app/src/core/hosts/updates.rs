//! What an update of the program on a host asks of this app's sessions. The update runs on threads of its own, and the
//! sessions belong to the desk, so each question goes there and back.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_artifacts::artifacts::design_agent::DesignAgents;
use kangentic_ipc_handlers::command_terminals::CommandTerminals;
use kangentic_ipc_helpers::app::Failure;
use kangentic_ipc_helpers::program_update_sessions::{
    self as desk, HostedSessions, ProgramUpdateSessions, RestartEnd, SessionRestarts, SystemPause,
};
use kangentic_ipc_session_handlers::app_thread::AppThread;
use kangentic_ipc_task_handlers::projects::ProjectMessages;
use kangentic_ipc_task_handlers::session_pause::{PauseOptions, SessionPauses};
use kangentic_pty_sessions::events::EventKind;
use kangentic_pty_sessions::typing::safe_point::{QuickSafePoint, quick_safe_point};
use kangentic_remote_hosts::error::Result;
use kangentic_remote_hosts::program_update::{
    EndedTerminal, HeldRemoteSession, Release, Restartability, SessionsByProject, StillEligible,
    SuspendOutcome, TerminalEnd, UpdateSessions,
};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::RemoteSessionRoute;
use kangentic_shared_types::SuspendedBy;
use kangentic_workflows::service_app::PauseOutcome;
use tokio::sync::oneshot;

use super::{app_is_gone, host_error};
use crate::core::live_sessions::{LiveSessions, SessionsAfar};

/// The desk's end.
pub struct UpdatesOnDesk {
    pub sessions: ProgramUpdateSessions,
    /// The terminals that ended for an update, until each came back or never will.
    ended: RefCell<HashMap<u64, desk::EndedTerminal>>,
    next: Cell<u64>,
}

impl UpdatesOnDesk {
    pub fn new(sessions: ProgramUpdateSessions) -> Self {
        Self {
            sessions,
            ended: RefCell::default(),
            next: Cell::default(),
        }
    }
}

/// The other end, for the threads of the hosts.
pub struct UpdatesAfar {
    pub desk: AppThread<UpdatesOnDesk>,
    pub sessions: SessionsAfar,
}

/// Work that begins with this call, on the desk's thread.
fn begin<App: 'static, Answer: Send + 'static>(
    app: &AppThread<App>,
    work: impl FnOnce(&Rc<App>) -> LocalBoxFuture<'static, std::result::Result<Answer, Failure>>
    + Send
    + 'static,
) -> Later<Result<Answer>> {
    let (tell, told) = oneshot::channel();
    app.tell(move |app| {
        let work = work(app);
        tokio::task::spawn_local(async move {
            // Whoever asked may be gone.
            let _ = tell.send(work.await.map_err(host_error));
        });
    });
    Box::pin(async move { told.await.unwrap_or_else(|_| Err(app_is_gone())) })
}

fn on_desk(still_eligible: StillEligible) -> desk::StillEligible {
    Rc::new(move || still_eligible().map_err(Failure::from))
}

struct TerminalAfar {
    desk: AppThread<UpdatesOnDesk>,
    number: u64,
}

impl EndedTerminal for TerminalAfar {
    fn start_again(&self) -> Later<Result<()>> {
        let number = self.number;
        begin(&self.desk, move |updates| {
            let ended = updates.ended.borrow_mut().remove(&number);
            match ended {
                Some(ended) => ended.start_again(),
                None => Box::pin(std::future::ready(Ok(()))),
            }
        })
    }

    fn give_up(&self) {
        let number = self.number;
        self.desk.tell(move |updates| {
            let ended = updates.ended.borrow_mut().remove(&number);
            if let Some(ended) = ended {
                ended.give_up();
            }
        });
    }
}

impl UpdateSessions for UpdatesAfar {
    fn live_remote_ptys(&self, host_id: &str) -> Vec<RemoteSessionRoute> {
        live_remote_ptys(&self.sessions, host_id)
    }

    fn held_sessions(&self, host_id: &str) -> Vec<HeldRemoteSession> {
        let host_id = host_id.to_owned();
        let held = self
            .desk
            .ask(move |updates| updates.sessions.held_sessions(&host_id));
        held.unwrap_or_default()
    }

    fn is_at_safe_point(&self, session: &HeldRemoteSession) -> Result<bool> {
        let session = session.clone();
        let asked = self
            .desk
            .ask(move |updates| updates.sessions.is_at_safe_point(&session));
        asked.ok_or_else(app_is_gone)
    }

    /// Without the desk nothing may be stopped, so it answers as if one were on its way.
    fn has_start_in_flight(&self) -> bool {
        let asked = self
            .desk
            .ask(|updates| updates.sessions.has_start_in_flight());
        asked.unwrap_or(true)
    }

    fn has_fresh_draft(&self, session_id: &str) -> Later<Result<bool>> {
        let session_id = session_id.to_owned();
        begin(&self.desk, move |updates| {
            updates.sessions.has_fresh_draft(&session_id)
        })
    }

    fn suspend_task(
        &self,
        session: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> Later<Result<SuspendOutcome>> {
        let session = session.clone();
        begin(&self.desk, move |updates| {
            updates
                .sessions
                .suspend_task(&session, on_desk(still_eligible))
        })
    }

    fn terminal_restartability(&self, session: &HeldRemoteSession) -> Restartability {
        let session = session.clone();
        let asked = self
            .desk
            .ask(move |updates| updates.sessions.terminal_restartability(&session));
        asked.unwrap_or(Restartability::Unresumable)
    }

    fn end_terminal(
        &self,
        session: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> Result<TerminalEnd> {
        let session = session.clone();
        let asked = self.desk.ask(move |updates| {
            let end = updates
                .sessions
                .end_terminal(&session, on_desk(still_eligible))
                .map_err(host_error)?;
            Ok(match end {
                desk::TerminalEnd::Ended(ended) => {
                    let number = updates.next.replace(updates.next.get() + 1);
                    updates.ended.borrow_mut().insert(number, ended);
                    Some(Some(number))
                }
                desk::TerminalEnd::Deferred => Some(None),
                desk::TerminalEnd::Failed => None,
            })
        });
        Ok(match asked.unwrap_or_else(|| Err(app_is_gone()))? {
            Some(Some(number)) => TerminalEnd::Ended(Arc::new(TerminalAfar {
                desk: self.desk.clone(),
                number,
            })),
            Some(None) => TerminalEnd::Deferred,
            None => TerminalEnd::Failed,
        })
    }

    fn end_unused_terminal(&self, session: &HeldRemoteSession) {
        let session = session.clone();
        self.desk
            .ask(move |updates| updates.sessions.end_unused_terminal(&session));
    }

    fn end_shell(&self, session: &HeldRemoteSession) -> Later<Result<()>> {
        let session = session.clone();
        begin(&self.desk, move |updates| {
            updates.sessions.end_shell(&session)
        })
    }

    fn resume_tasks(&self, sessions: SessionsByProject) -> Later<Result<()>> {
        begin(&self.desk, move |updates| {
            updates.sessions.resume_tasks(sessions)
        })
    }

    /// `SAFE_POINT_EVENTS`. The listener looks at the sessions again, so it is called once per burst of events, from
    /// a turn of its own.
    fn on_session_change(&self, listener: Arc<dyn Fn() + Send + Sync>) -> Release {
        let (stop, stopped) = oneshot::channel::<()>();
        self.sessions.0.tell(move |manager| {
            let changed = Rc::new(tokio::sync::Notify::new());
            let kinds = [
                EventKind::Activity,
                EventKind::TurnEnded,
                EventKind::Event,
                EventKind::SessionChanged,
                EventKind::SessionRemoved,
            ];
            let listening = kinds.map(|kind| {
                let changed = Rc::clone(&changed);
                manager.events().on(kind, move |_| changed.notify_one())
            });
            tokio::task::spawn_local(async move {
                let telling = async {
                    loop {
                        changed.notified().await;
                        listener();
                    }
                };
                tokio::select! {
                    () = telling => {}
                    _ = stopped => {}
                }
                drop(listening);
            });
        });
        Box::new(move || {
            // The sessions are gone when nobody hears it.
            let _ = stop.send(());
        })
    }
}

/// `sessionManager.liveRemotePtys(hostId)`
pub fn live_remote_ptys(sessions: &SessionsAfar, host_id: &str) -> Vec<RemoteSessionRoute> {
    let host_id = host_id.to_owned();
    let routes = sessions.ask(move |manager| manager.host().live_remote_ptys(&host_id));
    routes.unwrap_or_default()
}

impl HostedSessions for LiveSessions {
    fn live_on_host(&self, host_id: &str) -> Vec<String> {
        let routes = self
            .terminals
            .0
            .host()
            .live_remote_ptys(host_id)
            .into_iter();
        routes.map(|route| route.session_id).collect()
    }

    fn is_idle_at_safe_point(&self, session_id: &str) -> bool {
        quick_safe_point(&*self.terminals.0, session_id) == Some(QuickSafePoint::Idle)
    }

    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, std::result::Result<Option<String>, Failure>> {
        let draft = self.terminals.0.read_pending_draft(session_id);
        Box::pin(async move { Ok(draft.await) })
    }
}

/// How the app stops its sessions and brings them back.
pub struct Restarts {
    pub pauses: Rc<SessionPauses>,
    pub terminals: Rc<CommandTerminals>,
    pub design_agents: Arc<DesignAgents>,
    pub projects: Rc<ProjectMessages>,
}

impl SessionRestarts for Restarts {
    fn pause_task(
        &self,
        pause: SystemPause,
    ) -> LocalBoxFuture<'static, std::result::Result<SuspendOutcome, Failure>> {
        let pauses = Rc::clone(&self.pauses);
        Box::pin(async move {
            // A question that fails pauses nothing, and its failure is the answer.
            let failed = RefCell::new(None);
            let options = PauseOptions {
                project_id: Some(&pause.project_id),
                on_accepted: None,
                suspended_by: Some(SuspendedBy::System),
                still_eligible: Some(Box::new(|session| {
                    (pause.still_eligible)(session).unwrap_or_else(|error| {
                        failed.replace(Some(error));
                        false
                    })
                })),
            };
            let outcome = pauses.pause(&pause.task_id, options).await?;
            if let Some(error) = failed.take() {
                return Err(error);
            }
            Ok(match outcome {
                PauseOutcome::Paused => SuspendOutcome::Paused,
                PauseOutcome::NotLive => SuspendOutcome::NotLive,
                PauseOutcome::Declined => SuspendOutcome::Declined,
            })
        })
    }

    fn restartability(&self, session_id: &str) -> Restartability {
        self.terminals.restartability(session_id)
    }

    fn end_for_restart(
        &self,
        session_id: &str,
        still_eligible: desk::StillEligible,
    ) -> std::result::Result<RestartEnd, Failure> {
        let ended = self
            .terminals
            .end_for_restart(session_id, &*still_eligible)?;
        Ok(ended.into())
    }

    fn end_design_agent(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, std::result::Result<(), Failure>> {
        let ending = self.design_agents.end_session(session_id);
        Box::pin(async move { Ok(ending.await?) })
    }

    fn resume_sessions(
        &self,
        sessions: SessionsByProject,
    ) -> LocalBoxFuture<'static, std::result::Result<(), Failure>> {
        let projects = Rc::clone(&self.projects);
        let sessions = sessions.into_iter();
        let sessions = sessions
            .map(|(project_id, ids)| (project_id, ids.into_iter().collect()))
            .collect();
        Box::pin(async move { projects.resume_after_program_update(&sessions).await })
    }
}
