//! How sessions end when one is paused and when the app quits (`exit-sequence.ts`, `session-suspend.ts`,
//! `session-shutdown.ts`).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_pty_lifecycle::lifecycle::deferred_kill::{DeferredKill, is_young_session};
use kangentic_pty_lifecycle::lifecycle::pty_kill::safe_kill_pty;
use kangentic_pty_lifecycle::pty_handle::PtyHandle;
use kangentic_pty_sessions::manager::{AllSessions, GracefulEnd, PtyKillReport, Shutdown};
use kangentic_shared_types::ExitSequenceStep;

use super::ShutdownFlag;
use super::exit_drain::EXIT_DRAIN_DEADLINE;

/// How long an agent has to exit after its keys.
const GRACE: Duration = Duration::from_millis(1500);
/// How long the exit of a terminal that was ended is waited for.
const KILL_PROPAGATION: Duration = Duration::from_millis(1500);

/// The [`Shutdown`] of the app.
pub struct SessionShutdown {
    pub timers: Rc<Timers>,
    pub flag: Arc<ShutdownFlag>,
}

/// `writeExitSteps(write, steps)`: the keys up to the first pause now, and the others on timers. Keys for a terminal
/// that is gone reach nothing.
fn write_exit_steps(timers: &Rc<Timers>, pty: &Rc<dyn PtyHandle>, steps: &[ExitSequenceStep]) {
    let mut steps = steps.iter();
    while let Some(step) = steps.next() {
        let pause = match step {
            ExitSequenceStep::Keys(keys) => {
                pty.write(keys);
                continue;
            }
            ExitSequenceStep::Pause(pause) => pause,
        };
        let rest = steps.as_slice().to_vec();
        if !rest.is_empty() {
            let delay =
                Duration::try_from_secs_f64(pause.delay_ms.get() / 1000.0).unwrap_or_default();
            let (pty, later) = (pty.clone(), timers.clone());
            timers.after(delay, move || write_exit_steps(&later, &pty, &rest));
        }
        return;
    }
}

impl Shutdown for SessionShutdown {
    fn is_shutting_down(&self) -> bool {
        self.flag.is_set()
    }

    fn exit_drain_deadline(&self) -> Duration {
        EXIT_DRAIN_DEADLINE
    }

    fn write_exit_sequence(&self, pty: &Rc<dyn PtyHandle>, steps: &[ExitSequenceStep]) {
        write_exit_steps(&self.timers, pty, steps);
    }

    /// An agent that exits by itself when its console closes gets no keys: to one that works they would be an
    /// interrupt, and to an open question an answer.
    fn end_gracefully(&self, end: GracefulEnd) -> LocalBoxFuture<'static, ()> {
        let exited = (!end.console_close_is_graceful).then(|| {
            write_exit_steps(&self.timers, &end.pty, &end.exit_sequence);
            (end.await_exit)(GRACE)
        });
        Box::pin(async move {
            if let Some(exited) = exited
                && exited.await
            {
                return;
            }
            // Off the row first, so that nobody else ends the terminal a second time.
            (end.clear_pty)();
            if safe_kill_pty(&*end.pty) {
                (end.await_exit)(KILL_PROPAGATION).await;
            }
        })
    }

    /// Nothing here may wait, because the quit goes on right after it.
    fn end_all(&self, sessions: AllSessions<'_>) -> PtyKillReport {
        let AllSessions {
            deferred_kills,
            allow_grace,
            ..
        } = sessions;
        let mut report = PtyKillReport::default();
        // Read before this adds to them, or a terminal would count twice.
        let parked_pids = deferred_kills.pending_pids();
        let parked_count = deferred_kills.len();
        for session in sessions.rows.values() {
            let pty = session.pty.borrow().clone();
            let pid = pty.as_ref().and_then(|pty| pty.pid());
            // An agent on another computer goes on, and the next start takes it back. So its terminal stays open for
            // keys, and its files stay.
            let is_on_host = pty.is_some() && pid.is_none();
            if let (Some(pty), Some(pid)) = (pty, pid) {
                let is_typed_into = !session.console_close_is_graceful;
                pty.seal_user_input();
                session.pty.take();
                if is_typed_into {
                    write_exit_steps(&self.timers, &pty, &session.exit_sequence);
                }
                let entered_at = session.alt_screen_entered_at.get();
                if allow_grace
                    && is_typed_into
                    && is_young_session(&session.started_at, entered_at, self.timers.now_ms())
                {
                    deferred_kills.schedule(DeferredKill {
                        session_id: session.id.clone(),
                        task_id: None,
                        pty,
                        pid: Some(pid),
                        disposables: Vec::new(),
                    });
                    report.deferred_count += 1;
                } else {
                    safe_kill_pty(&*pty);
                }
                // A terminal whose process id nobody knows is ended all the same.
                report.killed_count += 1;
                report.pids.extend((pid > 0).then_some(pid));
            }
            for dispose in session.pty_disposables.take() {
                dispose();
            }
            if is_on_host {
                sessions.files.detach_preserving_files(&session.id);
            } else {
                sessions.files.detach_and_delete(&session.id);
            }
        }
        deferred_kills.detach_all_listeners();
        if allow_grace {
            report.pids.extend(parked_pids);
            report.killed_count += parked_count;
            report.deferred_count += parked_count;
        } else {
            let flushed = deferred_kills.flush_all();
            report.pids.extend(flushed.pids);
            report.killed_count += flushed.count;
        }
        sessions.rows.clear();
        sessions.queue.clear();
        sessions.first_output.clear();
        report
    }
}

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod tests;
