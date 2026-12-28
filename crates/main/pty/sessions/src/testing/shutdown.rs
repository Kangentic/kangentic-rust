//! A stand-in for `src/main/pty/shutdown/`, which another crate ports. The recordings ran the original's.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_pty_lifecycle::lifecycle::deferred_kill::{DeferredKill, is_young_session};
use kangentic_pty_lifecycle::lifecycle::pty_kill::safe_kill_pty;
use kangentic_pty_lifecycle::pty_handle::PtyHandle;
use kangentic_shared_types::ExitSequenceStep;

use crate::manager::{AllSessions, GracefulEnd, PtyKillReport, Shutdown};

const GRACE: Duration = Duration::from_millis(1500);

pub struct FakeShutdown {
    pub timers: Rc<Timers>,
    pub app: Arc<dyn ErrorReports>,
}

fn write_steps(timers: &Rc<Timers>, pty: &Rc<dyn PtyHandle>, steps: &[ExitSequenceStep]) {
    for (index, step) in steps.iter().enumerate() {
        match step {
            ExitSequenceStep::Keys(keys) => pty.write(keys),
            ExitSequenceStep::Pause(pause) => {
                let rest = steps[index + 1..].to_vec();
                if !rest.is_empty() {
                    let (pty, later) = (pty.clone(), timers.clone());
                    let delay = Duration::from_secs_f64(pause.delay_ms.get() / 1000.0);
                    timers.after(delay, move || write_steps(&later, &pty, &rest));
                }
                return;
            }
        }
    }
}

impl Shutdown for FakeShutdown {
    fn is_shutting_down(&self) -> bool {
        self.app.is_shutting_down()
    }

    fn exit_drain_deadline(&self) -> Duration {
        GRACE
    }

    fn write_exit_sequence(&self, pty: &Rc<dyn PtyHandle>, steps: &[ExitSequenceStep]) {
        write_steps(&self.timers, pty, steps);
    }

    fn end_gracefully(&self, end: GracefulEnd) -> LocalBoxFuture<'static, ()> {
        let exited = (!end.console_close_is_graceful).then(|| {
            write_steps(&self.timers, &end.pty, &end.exit_sequence);
            (end.await_exit)(GRACE)
        });
        Box::pin(async move {
            if let Some(exited) = exited
                && exited.await
            {
                return;
            }
            (end.clear_pty)();
            if safe_kill_pty(&*end.pty) {
                (end.await_exit)(GRACE).await;
            }
        })
    }

    fn end_all(&self, sessions: AllSessions<'_>) -> PtyKillReport {
        let mut report = PtyKillReport::default();
        let parked_pids = sessions.deferred_kills.pending_pids();
        let parked_count = sessions.deferred_kills.len();
        for session in sessions.rows.values() {
            let pty = session.pty.borrow().clone();
            let pid = pty.as_ref().and_then(|pty| pty.pid());
            let is_on_host = pty.is_some() && pid.is_none();
            if let (Some(pty), Some(pid)) = (pty, pid) {
                let is_graceful = session.console_close_is_graceful;
                pty.seal_user_input();
                session.pty.take();
                if !is_graceful {
                    write_steps(&self.timers, &pty, &session.exit_sequence);
                }
                let now = self.timers.now_ms();
                let is_young = is_young_session(
                    &session.started_at,
                    session.alt_screen_entered_at.get(),
                    now,
                );
                if sessions.allow_grace && !is_graceful && is_young {
                    sessions.deferred_kills.schedule(DeferredKill {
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
        sessions.deferred_kills.detach_all_listeners();
        if sessions.allow_grace {
            report.pids.extend(parked_pids);
            report.killed_count += parked_count;
            report.deferred_count += parked_count;
        } else {
            let flushed = sessions.deferred_kills.flush_all();
            report.pids.extend(flushed.pids);
            report.killed_count += flushed.count;
        }
        sessions.rows.clear();
        sessions.queue.clear();
        sessions.first_output.clear();
        report
    }
}
