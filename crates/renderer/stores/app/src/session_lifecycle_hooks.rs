//! What the project store asks of the session store, which knows the project store:
//! `session-lifecycle-hooks.ts`.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;

use crate::Running;
use crate::window::Window;

type KillTransientSessions = Rc<dyn Fn(&str) -> Running<Result<(), CaughtError>>>;

/// The session store's part, once it has registered. A clone is the same one.
#[derive(Clone, Default)]
pub struct SessionLifecycleHooks(Rc<RefCell<Option<KillTransientSessions>>>);

impl SessionLifecycleHooks {
    pub fn register(
        &self,
        kill_transient_sessions: impl Fn(&str) -> Running<Result<(), CaughtError>> + 'static,
    ) {
        self.0.replace(Some(Rc::new(kill_transient_sessions)));
    }

    /// Ends the Command Terminals of a project that is going away. Nobody waits for it, and a failure is
    /// reported.
    pub fn kill_transient_session_for_project(&self, window: &Rc<dyn Window>, project_id: &str) {
        let Some(kill) = self.0.borrow().clone() else {
            return;
        };
        let (killed, reports) = (kill(project_id), Rc::clone(window));
        window.spawn(Box::pin(async move {
            if let Err(error) = killed.await {
                reports.report_failure("command_terminal", "project_cleanup", &error);
            }
        }));
    }
}
