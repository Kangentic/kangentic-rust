//! A shell that is slow to run the line that starts its agent. It keeps its terminal for four minutes, or for two once
//! its output shows that it stopped.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_pty_host::processes::agent_presence::{
    AgentProcessPresence, agent_process_presence_of, is_launched_program_under,
};
use kangentic_pty_lifecycle::lifecycle::agent_output_tracker::AGENT_START_CEILING_MS;

use super::{AGENT_PROCESS_POLL, milliseconds, runs, shell_pid_of, start_bound_ms};
use crate::manager::SessionManager;
use crate::registry::ManagedSession;
use crate::reports::launch::facts::{label_of, typed_line_unseen};
use crate::reports::output_class::{ShellLineState, shell_line_state_of};

/// A shell that looks stopped has to print nothing for this long before the wait for it ends. PowerShell draws its
/// prompt seconds before it reads the line that waits for it.
const STOPPED_QUIET_MS: f64 = 60_000.0;
/// Early enough for what it reads to be there when two minutes are over.
const FIRST_LOOK_MS: f64 = AGENT_START_CEILING_MS - 10_000.0;
pub(super) const LOOK_INTERVAL_MS: f64 = 5_000.0;

/// The looks at one start. It keeps the moment of the last output that was read, so that none is read twice.
struct UnrunLine {
    session: Rc<ManagedSession>,
    read_through: Cell<Option<f64>>,
}

impl SessionManager {
    /// `isLaunchLinePending(sessionId)`: the shell may still run the typed line, so an empty terminal is a slow
    /// shell's as much as that of an agent that exited.
    #[must_use]
    pub fn is_launch_line_pending(&self, session_id: &str) -> bool {
        self.registry.get(session_id).is_some_and(|session| {
            let is_waiting = session.agent.is_some()
                && runs(&session)
                && typed_line_unseen(&session)
                && session.launch_failure_identified_at.get().is_none();
            let elapsed = self.launch_elapsed_ms(&session);
            is_waiting && elapsed.is_some_and(|elapsed| elapsed < start_bound_ms(&session))
        })
    }

    /// `awaitLateLaunchLine(sessionId, signal)`: waits while the line is pending. True once it ran or the agent
    /// showed itself. Whoever gives up drops this.
    pub fn await_late_launch_line(
        self: &Rc<Self>,
        session_id: &str,
    ) -> impl Future<Output = bool> + 'static {
        let (manager, id) = (self.clone(), session_id.to_owned());
        async move {
            while manager.is_launch_line_pending(&id) {
                manager.parts.main.sleep(AGENT_PROCESS_POLL).await;
            }
            let session = manager.registry.get(&id);
            session.is_some_and(|session| runs(&session) && !typed_line_unseen(&session))
        }
    }

    /// `armUnrunLineLook(sessionId)`: looks at a shell that has not run the line, until it does or the wait is over.
    pub(in crate::manager) fn arm_unrun_line_look(&self, session_id: &str) {
        let session = self.registry.get(session_id);
        let session =
            session.filter(|session| session.agent.is_some() && typed_line_unseen(session));
        let Some(session) = session else {
            return;
        };
        let elapsed = self.launch_elapsed_ms(&session).unwrap_or(0.0);
        let line = UnrunLine {
            session,
            read_through: Cell::default(),
        };
        self.look_at_unrun_line_after(line, FIRST_LOOK_MS - elapsed);
    }

    fn look_at_unrun_line_after(&self, line: UnrunLine, delay_ms: f64) {
        self.after(milliseconds(delay_ms), move |manager| {
            let looking = manager.clone();
            manager.parts.main.spawn(async move {
                if let Some(again_in) = looking.look_at_unrun_line(&line).await {
                    looking.look_at_unrun_line_after(line, again_in);
                }
            });
        });
    }

    fn may_still_run(&self, session: &Rc<ManagedSession>) -> bool {
        self.is_current(session) && self.is_launch_line_pending(&session.id)
    }

    /// Gives the time to the next look, and none when there is nothing more to wait for.
    async fn look_at_unrun_line(&self, line: &UnrunLine) -> Option<f64> {
        let session = &line.session;
        if self.may_still_run(session) && !self.is_on_host_with_link_down(session) {
            self.read_quiet_output(line).await;
        }
        let elapsed = self.launch_elapsed_ms(session).unwrap_or(0.0);
        let is_past_ceiling = elapsed >= AGENT_START_CEILING_MS;
        let is_waited_on = || self.may_still_run(session) && !session.line_wait_over.get();
        let is_slow =
            is_past_ceiling && is_waited_on() && !self.is_launched_agent_up(session).await;
        // Asked again, because the line can run and the session can end meanwhile.
        if !is_waited_on() {
            self.set_start_slow(session, false);
            return None;
        }
        if is_past_ceiling {
            self.set_start_slow(session, is_slow);
        }
        let elapsed = self.launch_elapsed_ms(session).unwrap_or(0.0);
        let next = LOOK_INTERVAL_MS.min(start_bound_ms(session) - elapsed);
        let last_output_at = session.last_output_at.get().unwrap_or(0.0);
        let quiet_in = last_output_at + STOPPED_QUIET_MS - self.now();
        Some(if quiet_in > 0.0 {
            next.min(quiet_in)
        } else {
            next
        })
    }

    /// Reads what the shell printed once it is quiet, and ends the wait for one that stopped. A read that fails is
    /// made again at the next look.
    async fn read_quiet_output(&self, line: &UnrunLine) {
        let session = &line.session;
        let last_output_at = session.last_output_at.get();
        let is_quiet = last_output_at.is_some_and(|at| self.now() - at >= STOPPED_QUIET_MS);
        if !is_quiet || last_output_at == line.read_through.get() {
            return;
        }
        let raw = match self.launch_output(&session.id).await {
            Ok(raw) => raw,
            Err(error) => {
                tracing::warn!(
                    "[START_BOUND] Unrun line look failed for {}: {error}",
                    label_of(&session.id)
                );
                return;
            }
        };
        // What was printed during the read is not in it.
        if session.last_output_at.get() != last_output_at {
            return;
        }
        line.read_through.set(last_output_at);
        let state = shell_line_state_of(&raw, session.typed_line_echo.as_deref());
        if state == ShellLineState::Stopped && typed_line_unseen(session) {
            session.line_wait_over.set(true);
        }
    }

    /// `isLaunchedAgentUp(session)`: the agent runs, and only the shell's clear was not recognized. False where
    /// nobody can see it.
    async fn is_launched_agent_up(&self, session: &ManagedSession) -> bool {
        let shell_pid = shell_pid_of(session).filter(|_| self.can_tree_judge(session));
        let Some(shell_pid) = shell_pid else {
            return false;
        };
        let rows = self.list_processes().await;
        is_launched_program_under(&rows, shell_pid, session.agent_cli_path.as_deref())
    }

    /// `setStartSlow(session, startSlow)`
    pub(in crate::manager) fn set_start_slow(&self, session: &Rc<ManagedSession>, is_slow: bool) {
        if session.start_slow.replace(is_slow) == is_slow {
            return;
        }
        // A row that ended or left says nothing of its start, and a push would bring it back.
        if runs(session) && self.is_current(session) {
            self.session_changed(session);
        }
    }

    /// `isShellWithoutAgent(session)`: keys typed now would go into the shell. Only the launched program itself ends
    /// that early, because a profile starts programs too.
    pub(in crate::manager) async fn is_shell_without_agent(
        &self,
        session: &ManagedSession,
    ) -> bool {
        if session.agent.is_none() || !typed_line_unseen(session) {
            return false;
        }
        let shell_pid = shell_pid_of(session);
        let rows = match shell_pid {
            Some(_) if self.can_tree_judge(session) => self.list_processes().await,
            _ => vec![],
        };
        // The line can run during the listing.
        if !typed_line_unseen(session) {
            return false;
        }
        let presence = shell_pid.map(|shell_pid| agent_process_presence_of(&rows, shell_pid));
        if presence == Some(AgentProcessPresence::Absent) {
            return true;
        }
        let program = session.agent_cli_path.as_deref();
        let is_up = shell_pid.is_some_and(|pid| is_launched_program_under(&rows, pid, program));
        self.is_launch_line_pending(&session.id) && !is_up
    }
}
