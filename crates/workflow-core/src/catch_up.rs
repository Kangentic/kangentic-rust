//! Runs the turn-end pass a paused session missed: `workflow-catch-up.ts`.

use std::rc::Rc;

use kangentic_shared_types::{ActivityState, Session};

use crate::workflows::Workflows;

/// Who resumed a session: `SessionResumedPayload.resumedBy`, as far as workflows send it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumedBy {
    User,
}

/// A session that is back at an idle prompt: `SessionResumedPayload` of the session manager.
#[derive(Debug, Clone, PartialEq)]
pub struct ResumedSession {
    pub session_id: String,
    pub task_id: String,
    pub project_id: String,
    pub agent_session_id: Option<String>,
    pub isolated_swimlane_id: Option<String>,
    pub work_serial: f64,
    pub resumed_by: ResumedBy,
}

/// Runs the pass for a session.
pub type CatchUp = Rc<dyn Fn(ResumedSession)>;

impl Workflows {
    /// `setWorkflowCatchUp`
    pub fn set_catch_up(&self, runner: Option<CatchUp>) {
        *self.catch_up.borrow_mut() = runner;
    }

    /// `requestWorkflowCatchUp`: only for a session that is idle now.
    pub fn request_catch_up(&self, session: &Session) {
        if self.app.sessions.activity(&session.id) != Some(ActivityState::Idle) {
            return;
        }
        let Some(work_serial) = self.app.sessions.current_work_serial(&session.id) else {
            return;
        };
        let runner = self.catch_up.borrow().clone();
        if let Some(runner) = runner {
            runner(ResumedSession {
                session_id: session.id.clone(),
                task_id: session.task_id.clone(),
                project_id: session.project_id.clone(),
                agent_session_id: session.agent_session_id.clone(),
                isolated_swimlane_id: session.isolated_swimlane_id.clone().flatten(),
                work_serial,
                resumed_by: ResumedBy::User,
            });
        }
    }
}
