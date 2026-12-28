//! Shows a workflow anew when the state of one of its tasks' sessions changes:
//! `workflow-session-refresh.ts`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_types::{Session, SessionStatus};

use crate::error::Result;
use crate::workflows::Workflows;

/// Hears of each session that changed or was removed.
#[derive(Debug)]
pub struct SessionRefresh {
    workflows: Rc<Workflows>,
    /// The status and who paused it, by session id.
    last_shape: RefCell<HashMap<String, (SessionStatus, String)>>,
}

impl SessionRefresh {
    /// `registerWorkflowSessionRefresh`. The caller sends it the session manager's events, and drops it to
    /// stop.
    #[must_use]
    pub fn new(workflows: Rc<Workflows>) -> Self {
        Self {
            workflows,
            last_shape: RefCell::default(),
        }
    }

    /// The event `session-changed`. Only a new status, or another one who paused it, counts.
    pub fn session_changed(&self, session_id: &str, session: &Session) {
        let paused_by = session.suspended_by.as_ref().and_then(Option::as_ref);
        let paused_by = paused_by.map(|paused_by| paused_by.as_str().to_owned());
        let shape = (session.status, paused_by.unwrap_or_default());
        let last = self
            .last_shape
            .borrow_mut()
            .insert(session_id.to_owned(), shape.clone());
        if last.as_ref() != Some(&shape) {
            self.notify_for(session);
        }
    }

    /// The event `session-removed`.
    pub fn session_removed(&self, session_id: &str, session: &Session) {
        self.last_shape.borrow_mut().remove(session_id);
        self.notify_for(session);
    }

    fn notify_for(&self, session: &Session) {
        if session.transient == Some(true) || session.task_id.is_empty() {
            return;
        }
        if let Err(error) = self.read_and_notify(session) {
            self.workflows.report(&error, "session_refresh_read");
        }
    }

    fn read_and_notify(&self, session: &Session) -> Result<()> {
        let Some(database) = self.workflows.existing_database(&session.project_id)? else {
            return Ok(());
        };
        let task = self
            .workflows
            .tasks_in(&database)
            .get_by_id(&session.task_id)?;
        self.workflows
            .notify_workflow_of_task(task.as_ref(), Some(&session.project_id));
        Ok(())
    }
}
