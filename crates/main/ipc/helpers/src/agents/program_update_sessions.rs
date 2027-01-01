//! `program-update-sessions.ts`: what an update of the program on a host asks about this app's sessions there.
//!
//! The answers are those of `kangentic_remote_hosts::hosting::program_update::UpdateSessions`, on this crate's one thread.
//! That trait is `Send + Sync`, so who owns the threads puts the two together.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::held_messages::HeldMessages;
use kangentic_automations::turn_end::TurnEndPasses;
use kangentic_remote_hosts::hosting::program_update::{
    HeldRemoteSession, HeldSessionKind, Restartability, SessionsByProject, SuspendOutcome,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::{
    is_command_terminal_session, is_design_agent_session, is_shell_pane_session,
    is_workflow_agent_session,
};
use kangentic_shared_types::Session;
use kangentic_transition_engine::messages::terminal_submit_scheduler::TerminalSubmitScheduler;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;

use crate::agents::idle_pause_lift::WorkflowHolds;
use crate::app::{Failure, Sessions};

/// `sessionManager`, for the sessions on a host.
pub trait HostedSessions: Sessions {
    /// `liveRemotePtys`: the ids of the sessions this app has the terminal of.
    fn live_on_host(&self, host_id: &str) -> Vec<String>;

    /// `quickSafePoint(sessionManager, sessionId) === 'idle'`: its turn is over and nothing is open.
    fn is_idle_at_safe_point(&self, session_id: &str) -> bool;

    /// `readPendingDraft`: what is typed and not sent, read from the terminal itself.
    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>>;
}

/// What is on its way to an agent.
pub trait PendingWork {
    /// `hasHeldDeliveryPending`
    fn has_held_message(&self, session_id: &str, task_id: Option<&str>) -> bool;

    /// `hasPendingMessageDelivery`
    fn has_message(&self, task_id: &str) -> bool;

    /// `terminalSubmitScheduler.hasPending`
    fn has_keystrokes(&self, task_id: &str) -> bool;

    /// `hasMoveFollowUp`
    fn has_move_follow_up(&self, task_id: &str) -> bool;

    /// `hasTurnEndGroup`
    fn has_turn_end_group(&self, task_id: &str) -> bool;

    /// The tasks of `getInFlightSpawnProgress`.
    fn starting(&self) -> Vec<String>;

    /// `isUnderWorkflowRecovery`
    fn is_under_recovery(&self, task_id: &str) -> bool;
}

/// The app's own parts, asked.
#[derive(Clone)]
pub struct AppWork {
    pub held: Rc<HeldMessages>,
    pub passes: Rc<TurnEndPasses>,
    pub keystrokes: Rc<TerminalSubmitScheduler>,
    pub starts: Rc<SpawnProgress>,
    pub workflows: Rc<dyn WorkflowHolds>,
}

impl PendingWork for AppWork {
    fn has_held_message(&self, session_id: &str, task_id: Option<&str>) -> bool {
        self.held.has_delivery_pending(session_id, task_id)
    }

    fn has_message(&self, task_id: &str) -> bool {
        self.passes.has_delivery(task_id)
    }

    fn has_keystrokes(&self, task_id: &str) -> bool {
        self.keystrokes.has_pending(task_id)
    }

    fn has_move_follow_up(&self, task_id: &str) -> bool {
        self.passes.has_follow_up(task_id)
    }

    fn has_turn_end_group(&self, task_id: &str) -> bool {
        self.passes.has_group(task_id)
    }

    fn starting(&self) -> Vec<String> {
        self.starts.in_flight().into_keys().collect()
    }

    fn is_under_recovery(&self, task_id: &str) -> bool {
        self.workflows.is_under_recovery(task_id)
    }
}

/// Asked again right before an agent is stopped.
pub type StillEligible = Rc<dyn Fn() -> Result<bool, Failure>>;

/// The same about the session that runs then.
pub type SessionStillEligible = Rc<dyn Fn(&Session) -> Result<bool, Failure>>;

/// The arguments of `pauseTaskSession`, which pauses it as the system does.
#[derive(Clone)]
pub struct SystemPause {
    pub task_id: String,
    pub project_id: String,
    /// Asked under the task's lock.
    pub still_eligible: SessionStillEligible,
}

/// `EndedCommandTerminalRestart`: a Command Terminal that ended, whose slot and conversation are kept.
pub trait EndedRestart {
    fn account_id(&self) -> Option<String>;

    /// Starts it again. The account is the one it had, when `None`.
    fn start_again(&self, account_id: Option<&str>)
    -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// It will not come back.
    fn give_up(&self);
}

/// The answer of `endCommandTerminalForRestart`.
pub enum RestartEnd {
    Ended(Rc<dyn EndedRestart>),
    /// A turn began meanwhile.
    Deferred,
    Failed,
}

/// How the app stops its sessions and brings them back.
pub trait SessionRestarts {
    /// `pauseTaskSession`, with `suspendedBy: 'system'`.
    fn pause_task(
        &self,
        pause: SystemPause,
    ) -> LocalBoxFuture<'static, Result<SuspendOutcome, Failure>>;

    /// `commandTerminalRestartability`
    fn restartability(&self, session_id: &str) -> Restartability;

    /// `endCommandTerminalForRestart`
    ///
    /// # Errors
    /// What `still_eligible` fails with.
    fn end_for_restart(
        &self,
        session_id: &str,
        still_eligible: StillEligible,
    ) -> Result<RestartEnd, Failure>;

    /// `endDesignAgentSession`
    fn end_design_agent(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `resumeSessionsAfterProgramUpdate`
    fn resume_sessions(
        &self,
        sessions: SessionsByProject,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// A Command Terminal that ended for the update.
#[derive(Clone)]
pub struct EndedTerminal(Rc<dyn EndedRestart>);

impl EndedTerminal {
    /// Starts it on the account it ran on, with nothing typed into it.
    pub fn start_again(&self) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let account_id = self.0.account_id().filter(|id| !id.is_empty());
        self.0.start_again(account_id.as_deref())
    }

    pub fn give_up(&self) {
        self.0.give_up();
    }
}

/// What became of a Command Terminal that had to end.
#[derive(Debug, Clone)]
pub enum TerminalEnd {
    Ended(EndedTerminal),
    Deferred,
    Failed,
}

fn kind_of(session: &Session) -> HeldSessionKind {
    // The next Design agent of the task goes on with the conversation, so it ends like a shell.
    if is_shell_pane_session(session) || is_design_agent_session(session) {
        HeldSessionKind::Shell
    } else if is_command_terminal_session(session) {
        HeldSessionKind::CommandTerminal
    } else if is_workflow_agent_session(session) {
        HeldSessionKind::Workflow
    } else {
        HeldSessionKind::Task
    }
}

/// `programUpdateSessionDeps`
#[derive(Clone)]
pub struct ProgramUpdateSessions {
    pub sessions: Rc<dyn HostedSessions>,
    pub work: Rc<dyn PendingWork>,
    pub restarts: Rc<dyn SessionRestarts>,
}

impl ProgramUpdateSessions {
    /// `heldSessions`
    #[must_use]
    pub fn held_sessions(&self, host_id: &str) -> Vec<HeldRemoteSession> {
        let live = self.sessions.live_on_host(host_id).into_iter();
        let sessions = live.filter_map(|session_id| self.sessions.get(&session_id));
        let held = sessions.map(|session| HeldRemoteSession {
            kind: kind_of(&session),
            session_id: session.id,
            task_id: Some(session.task_id),
            project_id: session.project_id,
        });
        held.collect()
    }

    /// `isAtSafePoint`: nothing is lost when the session stops now.
    #[must_use]
    pub fn is_at_safe_point(&self, held: &HeldRemoteSession) -> bool {
        if held.kind == HeldSessionKind::Shell {
            return true;
        }
        if !self.sessions.is_idle_at_safe_point(&held.session_id) {
            return false;
        }
        let task_id = held.task_id.as_deref();
        let task_id = task_id.filter(|_| held.kind == HeldSessionKind::Task);
        if self.work.has_held_message(&held.session_id, task_id) {
            return false;
        }
        let Some(task_id) = task_id.filter(|task_id| !task_id.is_empty()) else {
            return true;
        };
        let work = &self.work;
        !work.has_message(task_id)
            && !work.has_keystrokes(task_id)
            && !work.has_move_follow_up(task_id)
            && !work.has_turn_end_group(task_id)
            && !work.starting().iter().any(|starting| starting == task_id)
            && !work.is_under_recovery(task_id)
    }

    /// `hasStartInFlight`: of any task, on this computer too.
    #[must_use]
    pub fn has_start_in_flight(&self) -> bool {
        !self.work.starting().is_empty()
    }

    /// `hasFreshDraft`
    pub fn has_fresh_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        let draft = self.sessions.read_pending_draft(session_id);
        Box::pin(async { Ok(!js::trim(&draft.await?.unwrap_or_default()).is_empty()) })
    }

    /// `suspendTask`
    pub fn suspend_task(
        &self,
        held: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> LocalBoxFuture<'static, Result<SuspendOutcome, Failure>> {
        let Some(task_id) = held.task_id.clone().filter(|task_id| !task_id.is_empty()) else {
            return Box::pin(std::future::ready(Ok(SuspendOutcome::NotLive)));
        };
        let session_id = held.session_id.clone();
        self.restarts.pause_task(SystemPause {
            task_id,
            project_id: held.project_id.clone(),
            still_eligible: Rc::new(move |live| Ok(live.id == session_id && still_eligible()?)),
        })
    }

    /// `terminalRestartability`
    #[must_use]
    pub fn terminal_restartability(&self, held: &HeldRemoteSession) -> Restartability {
        self.restarts.restartability(&held.session_id)
    }

    /// `endUnusedTerminal`
    pub fn end_unused_terminal(&self, held: &HeldRemoteSession) {
        self.sessions.end_command_terminal(&held.session_id);
    }

    /// `endShell`: a shell pane, or a Design agent.
    pub fn end_shell(
        &self,
        held: &HeldRemoteSession,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let session = self.sessions.get(&held.session_id);
        if session.is_some_and(|session| is_design_agent_session(&session)) {
            return self.restarts.end_design_agent(&held.session_id);
        }
        self.sessions.end_shell_pane(&held.session_id)
    }

    /// `endTerminal`
    ///
    /// # Errors
    /// What `still_eligible` fails with.
    pub fn end_terminal(
        &self,
        held: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> Result<TerminalEnd, Failure> {
        let ended = self
            .restarts
            .end_for_restart(&held.session_id, still_eligible)?;
        Ok(match ended {
            RestartEnd::Ended(restart) => TerminalEnd::Ended(EndedTerminal(restart)),
            RestartEnd::Deferred => TerminalEnd::Deferred,
            RestartEnd::Failed => TerminalEnd::Failed,
        })
    }

    /// `resumeTasks`
    pub fn resume_tasks(
        &self,
        sessions: SessionsByProject,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.restarts.resume_sessions(sessions)
    }
}

impl fmt::Debug for AppWork {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AppWork").finish_non_exhaustive()
    }
}

impl fmt::Debug for EndedTerminal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EndedTerminal")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ProgramUpdateSessions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut sessions = formatter.debug_struct("ProgramUpdateSessions");
        sessions.finish_non_exhaustive()
    }
}
