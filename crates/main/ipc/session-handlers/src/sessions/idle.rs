//! An agent that idled for as long as the settings allow is paused.

use std::rc::Rc;

use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::{
    is_command_terminal_session, is_design_agent_session, is_shell_pane_session,
};
use kangentic_shared_types::{Number, Session, SuspendedBy, ipc};
use kangentic_workflows::service::service_app::PauseOutcome;
use serde_json::json;

use super::AppSessions;
use super::parts::PauseRequest;

/// Whether the session is no task's agent, and so never pauses for being idle.
fn is_beside_the_board(session: &Session) -> bool {
    let of_workflow = session
        .workflow_id
        .iter()
        .flatten()
        .any(|id| !id.is_empty());
    of_workflow
        || is_design_agent_session(session)
        || is_command_terminal_session(session)
        || is_shell_pane_session(session)
}

impl AppSessions {
    /// `idle-timeout`
    pub(super) fn idled(self: &Rc<Self>, session_id: &str, task_id: &str, minutes: f64) {
        if self.idle_pauses.borrow().contains(session_id) {
            return;
        }
        let parts = &self.parts;
        let session = parts.sessions.get(session_id);
        if session.as_ref().is_some_and(is_beside_the_board) {
            return;
        }
        let Some(project_id) = self.project_of(session_id) else {
            let suspended = parts.sessions.suspend(session_id, SuspendedBy::Auto);
            self.spawn(async move {
                if let Err(error) = suspended.await {
                    tracing::warn!("[idle-timeout] suspend failed: {error}");
                }
            });
            let project_id = parts.sessions.project_of(session_id);
            self.announce_idle(session_id, task_id, minutes, project_id.as_deref());
            return;
        };
        if parts.idle_tasks.is_under_recovery(task_id) {
            return;
        }
        // It goes on by itself once an account has room. A pause would end it, and nothing would resume it.
        if parts.idle_tasks.is_waiting_at_limit(session_id) {
            return;
        }
        self.idle_pauses.borrow_mut().insert(session_id.to_owned());
        let request = PauseRequest {
            project_id: Some(project_id.clone()),
            suspended_by: Some(SuspendedBy::Auto),
            still_eligible: Some(Box::new({
                let (app, session_id, task_id) =
                    (self.clone(), session_id.to_owned(), task_id.to_owned());
                move |live| live.id == session_id && app.is_still_idle(&session_id, &task_id)
            })),
            on_accepted: Some(Box::new({
                let (idle_tasks, task_id) = (parts.idle_tasks.clone(), task_id.to_owned());
                move || {
                    idle_tasks.cancel_typing(&task_id);
                    idle_tasks.supersede_deliveries(&task_id);
                    Ok(())
                }
            })),
        };
        let pausing = parts.pauses.pause(task_id, request);
        let (app, session_id, task_id) = (self.clone(), session_id.to_owned(), task_id.to_owned());
        self.spawn(async move {
            match pausing.await {
                Ok(PauseOutcome::Paused) => {
                    app.announce_idle(&session_id, &task_id, minutes, Some(&project_id));
                    app.parts
                        .idle_tasks
                        .start_parked_stop(&project_id, &task_id);
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::error!("[idle-timeout] pause failed: {error}");
                    app.report("idle_pause", &*error);
                }
            }
            app.idle_pauses.borrow_mut().remove(&session_id);
        });
    }

    /// Whether the agent still waits for the user, and the user does nothing with it.
    fn is_still_idle(&self, session_id: &str, task_id: &str) -> bool {
        let sessions = &self.parts.sessions;
        let draft = sessions.pending_draft(session_id).unwrap_or_default();
        !sessions.is_task_open(session_id)
            && requires_user_interaction(sessions.activity_of(session_id))
            && js::trim(&draft).is_empty()
            && !sessions.has_background_shells(session_id)
            && !self.parts.idle_tasks.is_under_recovery(task_id)
            && !self.parts.idle_tasks.is_waiting_at_limit(session_id)
    }

    fn announce_idle(
        &self,
        session_id: &str,
        task_id: &str,
        minutes: f64,
        project_id: Option<&str>,
    ) {
        let windows = &self.parts.windows;
        if !windows.is_closed() {
            let values = [
                json!(session_id),
                json!(task_id),
                json!(Number::new(minutes)),
                json!(project_id),
            ];
            windows.broadcast(ipc::SESSION_IDLE_TIMEOUT, &values);
        }
    }
}
