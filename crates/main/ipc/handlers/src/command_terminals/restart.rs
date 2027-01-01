//! A Command Terminal that ends to start again in its slot: on another login, or on a host's new program.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_accounts::moves::session_move::RestartOutcome;
use kangentic_ipc_task_lifecycle::agents::program_update_sessions::EndedRestart;
use kangentic_remote_hosts::hosting::program_update::Restartability;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{
    Session, SessionStatus, SpawnSessionInputRestoredGrid, SpawnTransientSessionInput,
};

use super::slots::{SlotReservation, slot_of};
use super::{CommandTerminalRestoreStart, CommandTerminals, StartCommandTerminalInput, code_or};
use crate::accounts::AgentMove;
use crate::app::Failure;
use crate::register_all::messages::link_failure;

/// `endCommandTerminalForRestart`'s answer.
#[derive(Debug, Clone)]
pub enum TerminalRestartEnd {
    Ended(EndedForRestart),
    /// Not now. It may be asked again.
    Deferred,
    /// It cannot start again in its slot with its conversation.
    Failed,
}

/// The terminal that came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedAgain {
    pub session_id: String,
    pub account_id: Option<String>,
}

/// How an ended terminal starts again. Each is left out by `None`.
#[derive(Debug, Clone, Default)]
pub struct StartAgainOptions {
    pub account_id: Option<String>,
    pub prompt: Option<String>,
    pub session_start_context: Option<String>,
}

/// `EndedCommandTerminalRestart`: a terminal that ended. Its slot and its conversation are held until it starts again
/// or gives up.
#[derive(Debug, Clone)]
pub struct EndedForRestart(Rc<Ended>);

struct Ended {
    terminals: Rc<CommandTerminals>,
    session: Session,
    slot: String,
    agent_session_id: String,
    grid: Option<SpawnSessionInputRestoredGrid>,
    reservation: SlotReservation,
    /// Ends with the old agent.
    exited: Shared<LocalBoxFuture<'static, ()>>,
    /// A start took the slot and the conversation, or they are given back.
    is_settled: Cell<bool>,
    /// The user stopped it meanwhile.
    is_stopped: Rc<Cell<bool>>,
}

impl fmt::Debug for Ended {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Ended")
            .field("session_id", &self.session.id)
            .field("slot", &self.slot)
            .field("is_settled", &self.is_settled)
            .field("is_stopped", &self.is_stopped)
            .finish_non_exhaustive()
    }
}

fn is_running_terminal(session: &Session) -> bool {
    is_command_terminal_session(session) && session.status == SessionStatus::Running
}

/// The conversation that the terminal's agent told of.
fn conversation_of(session: &Session) -> Option<&str> {
    let id = session.agent_session_id.as_deref();
    id.filter(|id| !id.is_empty())
}

impl EndedForRestart {
    /// Waits for the old agent, and starts the terminal in its slot with its conversation. `None` when it did not
    /// come back.
    pub async fn start_with(&self, options: StartAgainOptions) -> Option<StartedAgain> {
        self.0.start_with(options).await
    }
}

impl Ended {
    fn give_up(&self) {
        if self.is_settled.replace(true) {
            return;
        }
        self.terminals.moving.borrow_mut().remove(&self.session.id);
        self.reservation.release();
        let history = &self.terminals.parts.history;
        history.settle_resume(&self.session.project_id, &self.agent_session_id, None);
    }

    async fn start_with(&self, options: StartAgainOptions) -> Option<StartedAgain> {
        if self.is_settled.get() {
            return None;
        }
        let started = self.start_after_exit(options).await;
        let started = started.unwrap_or_else(|error| {
            // The start reported what nobody expected. The conversation stays in Earlier.
            tracing::warn!(
                "[COMMAND_TERMINAL] {} did not start again: {}",
                js::first_units(&self.agent_session_id, 8),
                code_or(&*error, || link_failure(&*error).name)
            );
            // A start that ran gave both back itself. One that did not leaves them held.
            self.is_settled.set(false);
            self.give_up();
            None
        });
        self.terminals.moving.borrow_mut().remove(&self.session.id);
        started
    }

    async fn start_after_exit(
        &self,
        options: StartAgainOptions,
    ) -> Result<Option<StartedAgain>, Failure> {
        self.exited.clone().await;
        if self.is_settled.get() {
            return Ok(None);
        }
        if self.is_stopped.get() {
            self.give_up();
            return Ok(None);
        }
        self.is_settled.set(true);
        let input = StartCommandTerminalInput {
            asked: SpawnTransientSessionInput {
                project_id: self.session.project_id.clone(),
                board_prompt_id: None,
                slot: Some(self.slot.clone()),
                branch: None,
                cols: None,
                rows: None,
                resume_agent_session_id: Some(self.agent_session_id.clone()),
            },
            unattended: false,
        };
        let has_text = |text: &String| !text.is_empty();
        let restore = CommandTerminalRestoreStart {
            process_tag: Some(self.session.task_id.clone()),
            grid: self.grid,
            account_id: options.account_id.filter(has_text),
            prompt: options.prompt.filter(has_text),
            session_start_context: options.session_start_context.filter(has_text),
            reservation: Some(self.reservation.clone()),
        };
        let started = self.terminals.start(input, Some(restore)).await?.session;
        if self.is_stopped.get() {
            self.terminals
                .parts
                .sessions
                .end_terminal(&started.id, false);
            return Ok(None);
        }
        Ok(Some(StartedAgain {
            session_id: started.id,
            account_id: started.account_id,
        }))
    }
}

/// An update of a host's program starts it again, on the login it had when none is named.
impl EndedRestart for EndedForRestart {
    fn account_id(&self) -> Option<String> {
        self.0.session.account_id.clone()
    }

    fn start_again(
        &self,
        account_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let ended = self.clone();
        let options = StartAgainOptions {
            account_id: account_id.map(str::to_owned),
            ..StartAgainOptions::default()
        };
        Box::pin(async move {
            ended.start_with(options).await;
            Ok(())
        })
    }

    fn give_up(&self) {
        self.0.give_up();
    }
}

impl CommandTerminals {
    /// `restartCommandTerminalOn`: ends the terminal, and starts it in its slot on the login.
    pub async fn restart_on(
        self: &Rc<Self>,
        session_id: &str,
        to: AgentMove,
    ) -> Result<RestartOutcome, Failure> {
        let still_safe = to.still_safe.clone();
        let ended = match self.end_for_restart(session_id, &|| Ok(still_safe()))? {
            TerminalRestartEnd::Ended(ended) => ended,
            TerminalRestartEnd::Deferred => return Ok(RestartOutcome::Deferred),
            TerminalRestartEnd::Failed => return Ok(RestartOutcome::Failed),
        };
        let options = StartAgainOptions {
            account_id: Some(to.account_id.clone()),
            prompt: to.prompt,
            session_start_context: to.session_start_context,
        };
        let started = ended.start_with(options).await;
        let moved =
            started.is_some_and(|started| started.account_id.as_ref() == Some(&to.account_id));
        Ok(if moved {
            RestartOutcome::Moved
        } else {
            RestartOutcome::Failed
        })
    }

    /// `commandTerminalRestartability`: whether the terminal can end and start again with its conversation. One that
    /// nobody typed into has none, so nothing is lost with it.
    #[must_use]
    pub fn restartability(&self, session_id: &str) -> Restartability {
        let session = self.parts.sessions.get(session_id);
        let Some(session) = session.filter(is_running_terminal) else {
            return Restartability::Unresumable;
        };
        if session.has_user_input != Some(true) {
            return Restartability::Unused;
        }
        match conversation_of(&session) {
            Some(id)
                if self.can_restart_in_slot(&session)
                    && self.parts.history.find(&session.project_id, id).is_some() =>
            {
                Restartability::Restart
            }
            _ => Restartability::Unresumable,
        }
    }

    /// `canRestartInSlot`
    fn can_restart_in_slot(&self, session: &Session) -> bool {
        let parts = &self.parts;
        let resumes_by_id = || {
            let name = parts.sessions.agent_name(&session.id)?;
            Some(parts.agents.get(&name)?.resumes_by_id())
        };
        slot_of(session).is_some() && resumes_by_id() == Some(true)
    }

    /// `endCommandTerminalForRestart`: ends the terminal, and holds its slot and its conversation. All that can say
    /// no is asked before the end, `still_safe` last.
    ///
    /// # Errors
    /// Whatever `still_safe` fails with, or when nobody can say which conversations the project's host holds.
    pub fn end_for_restart(
        self: &Rc<Self>,
        session_id: &str,
        still_safe: &dyn Fn() -> Result<bool, Failure>,
    ) -> Result<TerminalRestartEnd, Failure> {
        let parts = &self.parts;
        let session = parts.sessions.get(session_id);
        let Some(session) = session.filter(is_running_terminal) else {
            return Ok(TerminalRestartEnd::Failed);
        };
        if !self.can_restart_in_slot(&session) {
            return Ok(TerminalRestartEnd::Failed);
        }
        let conversation =
            conversation_of(&session).filter(|_| session.has_user_input == Some(true));
        let Some(agent_session_id) = conversation.map(str::to_owned) else {
            return Ok(TerminalRestartEnd::Deferred);
        };
        let slot = slot_of(&session).map(str::to_owned);
        let Some(slot) =
            slot.filter(|_| self.restartability(session_id) == Restartability::Restart)
        else {
            return Ok(TerminalRestartEnd::Failed);
        };
        if !still_safe()? {
            return Ok(TerminalRestartEnd::Deferred);
        }
        let grid = parts.sessions.last_desktop_grid(session_id);
        let grid = grid.or_else(|| parts.sessions.grid(session_id));
        let exited = parts.sessions.await_exit(session_id).shared();
        parts.browsers.mark_respawn(session_id);
        parts.sessions.end_terminal(session_id, true);
        parts.browsers.forget_respawn(session_id);

        // Nobody else may take the conversation or the slot while the old agent ends.
        let project_id = &session.project_id;
        let short_id = js::first_units(&agent_session_id, 8);
        if !parts.history.claim_resume(project_id, &agent_session_id)? {
            tracing::warn!(
                "[COMMAND_TERMINAL] {short_id} could not be claimed to restart it in its slot; it stays in Earlier"
            );
            return Ok(TerminalRestartEnd::Failed);
        }
        let reservation = match self.reserve_again(project_id, &slot) {
            Ok(reservation) => reservation,
            Err(error) => {
                parts
                    .history
                    .settle_resume(project_id, &agent_session_id, None);
                let reason = code_or(&*error, || "unknown".to_owned());
                tracing::warn!(
                    "[COMMAND_TERMINAL] {short_id} lost its slot while restarting: {reason}"
                );
                return Ok(TerminalRestartEnd::Failed);
            }
        };
        let is_stopped = Rc::new(Cell::new(false));
        self.moving
            .borrow_mut()
            .insert(session_id.to_owned(), is_stopped.clone());
        Ok(TerminalRestartEnd::Ended(EndedForRestart(Rc::new(Ended {
            terminals: self.clone(),
            session,
            slot,
            agent_session_id,
            grid,
            reservation,
            exited,
            is_settled: Cell::new(false),
            is_stopped,
        }))))
    }

    fn reserve_again(&self, project_id: &str, slot: &str) -> Result<SlotReservation, Failure> {
        let parts = &self.parts;
        let project = parts.repos.projects.get(project_id)?;
        let is_on_host = project.is_some_and(|project| project.remote.flatten().is_some());
        let on_host = if is_on_host {
            parts.remotes.slots(project_id)?
        } else {
            Default::default()
        };
        let sessions = parts.sessions.list();
        parts
            .slots
            .reserve(&sessions, project_id, Some(slot), on_host)
    }

    /// `stopCommandTerminalMove`: the user stopped a terminal that a restart had ended already, so it does not come
    /// back. False when no restart holds it.
    pub fn stop_move(&self, session_id: &str) -> bool {
        let moving = self.moving.borrow();
        let Some(is_stopped) = moving.get(session_id) else {
            return false;
        };
        is_stopped.set(true);
        true
    }
}
