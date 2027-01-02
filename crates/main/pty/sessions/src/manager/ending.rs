//! Ending a session, pausing one, and waiting until its programs are gone.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_pty_host::client::RawScrollbackOptions;
use kangentic_pty_host::processes::exited_root_wait::AGENT_EXIT_REQUEST_TIMEOUT_MS;
use kangentic_pty_host::protocol::HostCommand;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::lifecycle::deferred_kill::{
    DeferredKill, KILL_GRACE_MS, is_young_session,
};
use kangentic_pty_lifecycle::lifecycle::pty_kill::safe_kill_pty;
use kangentic_shared_domain::sessions::is_shell_pane_session;
use kangentic_shared_types::{Number, SessionStatus, SuspendedBy};
use tokio::sync::oneshot;

use super::launches::milliseconds;
use super::{AllSessions, GracefulEnd, PtyKillReport, SessionManager};
use crate::events::{EventKind, ManagerEvent};
use crate::registry::ManagedSession;
use crate::reports::launch::facts::label_of;
use crate::turns::{Answer, begin, settled, within};

/// The longest wait for one terminal to exit.
const ROW_EXIT_TIMEOUT: Duration = Duration::from_secs(10);
const SUSPEND_SCROLLBACK_SCAN_TIMEOUT: Duration = Duration::from_secs(2);
/// How long before the app gives up on its terminals the host does.
const HOST_EXIT_MARGIN: Duration = Duration::from_millis(200);

impl SessionManager {
    /// `kill(sessionId)`: a young agent is asked to exit and gets a moment for it.
    pub fn kill(&self, session_id: &str) {
        self.end_terminal(session_id, false);
    }

    /// `kill(sessionId, { immediate: true })`
    pub fn kill_now(&self, session_id: &str) {
        self.end_terminal(session_id, true);
    }

    fn end_terminal(&self, session_id: &str, immediate: bool) {
        self.cancel_spawn_in_flight(session_id);
        let session = self.registry.get(session_id);
        if let Some(session) = &session {
            session.intentional_exit.set(true);
        }
        self.forget_grid(session_id);
        self.cancel_repaint_restore(session_id);
        self.forget_anchors(session_id);
        self.post(HostCommand::ReleaseBackpressure {
            session_ids: vec![session_id.to_owned()],
        });
        if let Some(session) = &session {
            self.end_pty_of(session, immediate);
        }
        let was_waiting = self.queue.remove(session_id);
        self.queued.borrow_mut().remove(session_id);
        if let Some(session) = session {
            let is_starting = session.status.get() == SessionStatus::Queued
                && self.in_flight_spawn(session_id).is_some();
            if was_waiting || is_starting {
                session.status.set(SessionStatus::Exited);
                session.exit_code.set(Some(-1));
                self.parts.holds.remove_adapter_hooks(&*session);
                self.emit(&ManagerEvent::Exit {
                    session_id: session_id.to_owned(),
                    exit_code: -1,
                    intentional: true,
                });
            }
        }
        self.queue.notify_slot_freed();
    }

    fn end_pty_of(&self, session: &Rc<ManagedSession>, immediate: bool) {
        let Some(pty) = session.pty.borrow().clone() else {
            return;
        };
        let pid = pty.pid();
        self.note_agent_before_end(session, pid);
        pty.seal_user_input();
        *session.pty.borrow_mut() = None;
        let gets_time = !immediate
            && !is_shell_pane_session(&**session)
            && !session.console_close_is_graceful
            && is_young_session(
                &session.started_at,
                session.alt_screen_entered_at.get(),
                self.now(),
            );
        if !gets_time {
            safe_kill_pty(&*pty);
            return;
        }
        self.parts
            .shutdown
            .write_exit_sequence(&pty, &session.exit_sequence);
        self.deferred_kills.schedule(DeferredKill {
            session_id: session.id.clone(),
            task_id: Some(session.task_id.clone()),
            pty,
            pid,
            disposables: session.pty_disposables.take(),
        });
    }

    /// `awaitExit(sessionId)`: done once the terminal is gone, and the agent too when its console closed on it.
    /// The row is looked up within the call, so it can be removed before the answer is waited for.
    pub fn await_exit(&self, session_id: &str) -> Answer<()> {
        let Some(manager) = self.this.upgrade() else {
            return settled(());
        };
        let session = self.registry.get(session_id);
        let shell_exit = match self.in_flight_spawn(session_id) {
            None => self.await_row_exit(session_id),
            Some(spawn) => {
                let settled = self.await_spawns_settled(vec![spawn]);
                let (manager, id) = (manager.clone(), session_id.to_owned());
                begin(&self.parts.main, async move {
                    settled.await;
                    manager.await_row_exit(&id).await;
                })
            }
        };
        let Some(session) = session.filter(|session| session.console_close_is_graceful) else {
            return shell_exit;
        };
        begin(&self.parts.main, async move {
            shell_exit.await;
            let tasks = vec![session.task_id.clone()];
            manager.await_agent_exit_of(tasks, "[SessionManager]").await;
        })
    }

    /// Waits for what the exited shells of these tasks left running.
    pub(super) async fn await_agent_exit_of(&self, task_ids: Vec<String>, prefix: &str) {
        let labels: Vec<String> = task_ids.iter().map(|id| label_of(id).to_owned()).collect();
        let transport = self.parts.host.transport();
        let timeout = Duration::from_millis(AGENT_EXIT_REQUEST_TIMEOUT_MS);
        match transport.await_agent_exit(task_ids, timeout).await {
            Ok(exit) if exit.still_running.is_empty() => {}
            Ok(exit) => tracing::warn!(
                "{prefix} {} process(es) the exited shell of task {} left were still running after {} ms: {}",
                exit.still_running.len(),
                labels.join(", "),
                exit.waited_ms,
                exit.still_running.join(", ")
            ),
            Err(error) => tracing::warn!("{prefix} agent exit wait failed (non-fatal): {error}"),
        }
    }

    /// Hears of the session's next exit, from this call on.
    fn next_exit(
        &self,
        session_id: &str,
        kinds: &[EventKind],
    ) -> impl Future<Output = ()> + 'static {
        let (send, exited) = oneshot::channel();
        let exit = Rc::new(Cell::new(Some(send)));
        let listening: Vec<_> = kinds
            .iter()
            .map(|kind| {
                let (id, exit) = (session_id.to_owned(), exit.clone());
                self.events.on(*kind, move |event| {
                    if event.first_session_id() == Some(&id)
                        && let Some(exit) = exit.take()
                    {
                        // Nobody waits any more when this fails.
                        let _ = exit.send(());
                    }
                })
            })
            .collect();
        async move {
            let _ = exited.await;
            drop(listening);
        }
    }

    /// `awaitSessionExit(this, sessionId, timeoutMs)`: whether it told of its exit in that time.
    pub(super) fn await_session_exit(&self, session_id: &str, timeout: Duration) -> Answer<bool> {
        let exit = self.next_exit(session_id, &[EventKind::Exit]);
        let main = self.parts.main.clone();
        begin(&self.parts.main, async move {
            within(&main, timeout, exit).await.is_some()
        })
    }

    pub(super) fn await_row_exit(&self, session_id: &str) -> Answer<()> {
        let session = self.registry.get(session_id);
        if session.is_none_or(|session| session.status.get() != SessionStatus::Running) {
            return settled(());
        }
        let exit = self.next_exit(session_id, &[EventKind::Exit, EventKind::HiddenSessionExit]);
        let (main, id) = (self.parts.main.clone(), session_id.to_owned());
        begin(&self.parts.main, async move {
            if within(&main, ROW_EXIT_TIMEOUT, exit).await.is_none() {
                tracing::warn!(
                    "[SessionManager] awaitExit safety timeout for session {} - process may still hold handles",
                    label_of(&id)
                );
            }
        })
    }

    /// `suspend(sessionId, { suspendedBy })`: pauses it. Its row stays, and its conversation can be resumed.
    pub fn suspend(
        self: &Rc<Self>,
        session_id: &str,
        suspended_by: Option<SuspendedBy>,
    ) -> Answer<()> {
        let (manager, id) = (self.clone(), session_id.to_owned());
        begin(&self.parts.main, async move {
            manager.run_suspend(&id, suspended_by).await;
        })
    }

    async fn run_suspend(self: &Rc<Self>, session_id: &str, suspended_by: Option<SuspendedBy>) {
        self.cancel_spawn_in_flight(session_id);
        let starting: Vec<_> = self.in_flight_spawn(session_id).into_iter().collect();
        let Some(session) = self.registry.get(session_id) else {
            self.await_spawns_settled(starting).await;
            return;
        };
        self.parts.holds.remove_adapter_hooks(&*session);
        self.session_files.detach_preserving_files(session_id);
        self.post(HostCommand::FinalizeTranscript {
            session_id: session_id.to_owned(),
        });
        self.telemetry.emit_session_end(session_id);
        self.telemetry.clear_session_tracking(session_id);
        self.forget_anchors(session_id);
        let was_suspended =
            session.status.replace(SessionStatus::Suspended) == SessionStatus::Suspended;
        if suspended_by.is_some() || !was_suspended {
            session.suspended_by.set(suspended_by);
        }
        self.session_changed(&session);
        self.post(HostCommand::ReleaseBackpressure {
            session_ids: vec![session_id.to_owned()],
        });
        let pty = session.pty.borrow().clone();
        if let Some(pty) = pty {
            self.note_agent_before_end(&session, pty.pid());
            let (row, manager, id) = (session.clone(), self.clone(), session_id.to_owned());
            let end = self.parts.shutdown.end_gracefully(GracefulEnd {
                pty,
                exit_sequence: session.exit_sequence.clone(),
                console_close_is_graceful: session.console_close_is_graceful,
                clear_pty: Box::new(move || {
                    let pty = row.pty.take();
                    if let Some(pty) = pty {
                        pty.seal_user_input();
                    }
                }),
                await_exit: Box::new(move |timeout| manager.await_session_exit(&id, timeout)),
            });
            end.await;
            if session.console_close_is_graceful {
                self.await_agent_exit_of(vec![session.task_id.clone()], "[SUSPEND]")
                    .await;
            }
        }
        if !self.telemetry.has_agent_session_id(session_id) {
            let options = RawScrollbackOptions {
                timeout: Some(SUSPEND_SCROLLBACK_SCAN_TIMEOUT),
                // The output before it holds the id of the task's earlier agent.
                own_output_only: true,
                ..RawScrollbackOptions::default()
            };
            let output = self.parts.host.raw_output(session_id, options).await;
            let agent = session
                .agent
                .as_deref()
                .map(|agent| agent as &dyn AgentParser);
            let quoted_session_ids = session.quoted_session_ids.borrow().clone();
            self.session_ids.scan_scrollback(
                session_id,
                agent,
                &output.unwrap_or_default(),
                &quoted_session_ids,
            );
        }
        self.session_changed(&session);
        self.queue.remove(session_id);
        self.queued.borrow_mut().remove(session_id);
        self.queue.notify_slot_freed();
        self.await_spawns_settled(starting).await;
    }

    /// `killAll({ allowGrace })`: the app quits.
    pub fn kill_all(&self, allow_grace: bool) -> PtyKillReport {
        let shutdown = &self.parts.shutdown;
        let ready_pids = self.ready.pids();
        self.ready.end_all();
        let agents_stay = self.set_leaving_apart();
        let mut report = shutdown.end_all(AllSessions {
            rows: &self.registry,
            queue: &self.queue,
            files: &self.session_files,
            first_output: &self.first_output,
            deferred_kills: &self.deferred_kills,
            allow_grace,
        });
        self.queued.borrow_mut().clear();
        let grace = if report.deferred_count > 0 {
            milliseconds(KILL_GRACE_MS)
        } else {
            Duration::ZERO
        };
        let host_wait = (shutdown.exit_drain_deadline() + grace).saturating_sub(HOST_EXIT_MARGIN);
        self.host_exit_wait.set(Some(host_wait));
        report.killed_count += ready_pids.len();
        report.pids.extend(ready_pids);
        if let Some(host_pid) = self.host_pid().filter(|_| !agents_stay) {
            report.pids.push(host_pid);
            report.killed_count += 1;
        }
        report
    }

    /// `currentTurnAnchor(sessionId)`: where in the transcript the turn that runs began.
    #[must_use]
    pub fn current_turn_anchor(&self, session_id: &str) -> Option<TranscriptAnchor> {
        self.open_turns.borrow().get(session_id)?.anchor.clone()
    }

    /// `workTurnStartedAt(sessionId)`
    #[must_use]
    pub fn work_turn_started_at(&self, session_id: &str) -> Option<Number> {
        self.work_turn_starts.borrow().get(session_id).copied()
    }
}
