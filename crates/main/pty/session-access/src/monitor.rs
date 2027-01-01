//! The sessions that run, as the Agent Monitor lists them, and the processes that a finished task left, as the user stops
//! them. Nothing here decides anything.

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use kangentic_boards_shared::error::BoardError;
use kangentic_ipc_task_handlers::leftover_processes::{OnLateOutcome, ReportedProcesses};
use kangentic_ipc_task_handlers::monitor::MonitorMessages;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::TaskSessions;
use kangentic_monitor::{ManagedSession, MonitorSessions, SessionSignal};
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::registry::ManagedSessionSummary;
use kangentic_shared_types::{
    ActivityReason, ActivityState, LeftoverStopOutcome, OrUnknown, SessionEvent, SessionUsage,
};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::sync::oneshot;

use super::sessions::{LiveSessions, SessionsAfar};

/// When a row of the monitor may be another one: `schedulePush` of `monitor.ts`, for the events of the sessions.
pub fn hear_for_the_monitor(
    manager: &SessionManager,
    monitor: &MonitorMessages,
) -> Vec<Subscription> {
    let kinds = [
        EventKind::SessionChanged,
        EventKind::SessionRemoved,
        EventKind::Exit,
    ];
    let hear = |kind| {
        let monitor = monitor.clone();
        manager.events().on(kind, move |_| monitor.changed())
    };
    kinds.map(hear).into()
}

fn row(session: ManagedSessionSummary) -> ManagedSession {
    ManagedSession {
        id: session.id,
        task_id: session.task_id,
        project_id: session.project_id,
        status: session.status,
        started_at: session.started_at,
        start_blocked_reason: session.start_blocked_reason.map(OrUnknown::Known),
        suspended_by: session.suspended_by.map(OrUnknown::Known),
        start_slow: session.start_slow,
        agent_name: session.agent_name,
        isolated_swimlane_id: session.isolated_swimlane_id,
        transient: session.transient,
        workflow_id: session.workflow_id,
        shell_for: session.shell_for,
        design_agent_for: session.design_agent_for,
        command_terminal_slot: session.command_terminal_slot,
        command_terminal_branch: session.command_terminal_branch,
        command_terminal_label: session.command_terminal_label,
    }
}

#[async_trait]
impl MonitorSessions for SessionsAfar {
    fn list(&self) -> Vec<ManagedSession> {
        let sessions = self.ask(|manager| manager.list_managed_summaries());
        sessions.unwrap_or_default().into_iter().map(row).collect()
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.of(session_id, |manager, id| manager.shown_activity(id))
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        self.of(session_id, |manager, id| manager.activity_reason(id))
    }

    fn last_event(&self, session_id: &str) -> Option<SessionEvent> {
        self.of(session_id, |manager, id| manager.telemetry().last_event(id))
    }

    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        self.of(session_id, |manager, id| {
            manager.telemetry().usage_of_session(id)
        })
    }

    async fn output_peek(&self, session_id: &str) -> Result<Vec<String>, BoardError> {
        let (answer, answered) = oneshot::channel();
        let id = session_id.to_owned();
        self.0.tell(move |manager| {
            let peek = manager.output_peek(&id);
            tokio::task::spawn_local(async move {
                let lines = peek
                    .await
                    .map_err(|error| BoardError::Other(error.to_string()));
                // Nobody waits any more when this fails.
                let _ = answer.send(lines);
            });
        });
        answered.await.unwrap_or_else(|_| Ok(Vec::new()))
    }

    fn signals(&self) -> UnboundedReceiver<SessionSignal> {
        let (send, signals) = unbounded_channel();
        self.0.tell(move |manager| {
            let hear = |kind| {
                let send = send.clone();
                manager.events().on(kind, move |event| {
                    let signal = match event {
                        ManagerEvent::OutputSeen { session_id } => {
                            SessionSignal::OutputSeen(session_id.clone())
                        }
                        ManagerEvent::Exit { session_id, .. } => {
                            SessionSignal::Exited(session_id.clone())
                        }
                        _ => return,
                    };
                    // Fails once nobody listens, and then the task below ends this.
                    let _ = send.send(signal);
                })
            };
            let heard = [EventKind::OutputSeen, EventKind::Exit].map(hear);
            tokio::task::spawn_local(async move {
                send.closed().await;
                drop(heard);
            });
        });
        signals
    }
}

impl ReportedProcesses for LiveSessions {
    fn stop(
        &self,
        process: &ProcessIdentity,
        on_late: OnLateOutcome,
    ) -> LocalBoxFuture<'static, LeftoverStopOutcome> {
        let manager = &self.terminals.0;
        Box::pin(manager.stop_reported_process(process.pid, &process.start_key, Some(on_late)))
    }

    fn check(&self, processes: Vec<ProcessIdentity>) -> LocalBoxFuture<'static, Vec<Option<bool>>> {
        self.check_reported_processes(processes)
    }
}

#[cfg(test)]
mod tests {
    use kangentic_ipc_session_handlers::app_thread::app_thread;
    use kangentic_shared_types::{SessionStatus, ShellPaneOwner, StartBlockedReason, SuspendedBy};

    use super::*;

    /// The monitor ends when it hears that no more can come.
    #[tokio::test]
    async fn sessions_that_are_gone_end_what_listens_to_them() {
        let gone = SessionsAfar(app_thread().0);
        assert_eq!(gone.signals().recv().await, None);
    }

    #[tokio::test]
    async fn sessions_that_are_gone_leave_the_monitor_empty() {
        let gone = SessionsAfar(app_thread().0);
        assert!(MonitorSessions::list(&gone).is_empty());
        assert_eq!(MonitorSessions::activity(&gone, "s"), None);
        assert_eq!(gone.activity_reason("s"), None);
        assert_eq!(gone.last_event("s"), None);
        assert_eq!(gone.usage("s"), None);
        assert!(gone.output_peek("s").await.unwrap().is_empty());
    }

    /// A field in another's place would name the wrong task, branch or agent in the monitor.
    #[test]
    fn a_row_of_the_monitor_has_each_value_at_its_place() {
        let text = |text: &str| Some(text.to_owned());
        let summary = ManagedSessionSummary {
            id: "session".to_owned(),
            task_id: "task".to_owned(),
            project_id: "project".to_owned(),
            status: SessionStatus::Suspended,
            started_at: "2026-01-02T03:04:05.000Z".to_owned(),
            exit_code: None,
            start_blocked_reason: Some(StartBlockedReason::FolderMissing),
            suspended_by: Some(SuspendedBy::LowMemory),
            start_slow: Some(true),
            agent_name: text("agent"),
            isolated_swimlane_id: text("column"),
            transient: true,
            workflow_id: text("workflow"),
            shell_for: Some(ShellPaneOwner::Task {
                task_id: "of the shell".to_owned(),
            }),
            design_agent_for: text("drawn for"),
            command_terminal_slot: text("slot"),
            command_terminal_branch: text("branch"),
            command_terminal_label: text("label"),
        };
        // The two are one type in the original, but for the exit code, which the monitor does not ask for.
        let mut expected = serde_json::to_value(&summary).unwrap();
        expected.as_object_mut().unwrap().remove("exitCode");
        assert_eq!(serde_json::to_value(row(summary)).unwrap(), expected);
    }
}
