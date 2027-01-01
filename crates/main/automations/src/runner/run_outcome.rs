//! `automation-run-outcome.ts`: tells the main window about a run that failed, once a minute for each row.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use kangentic_activity_tracking::Timers;
use kangentic_shared_types::{AutomationRunFailure, StopScriptFailedEvent};

const FAILURE_COOLDOWN_MS: f64 = 60_000.0;

/// The app's main window, when there is one.
pub trait FailureWindow {
    /// `isDestroyed`
    fn is_destroyed(&self) -> bool;

    /// Sends `automation:runFailed`.
    fn automation_run_failed(&self, failure: &AutomationRunFailure);

    /// Sends `IPC.STOP_SCRIPT_FAILED`.
    fn stop_script_failed(&self, event: &StopScriptFailedEvent);
}

pub struct AutomationFailureNotices {
    timers: Rc<Timers>,
    /// When each row was last told of, by project and row.
    sent: RefCell<HashMap<String, f64>>,
}

impl AutomationFailureNotices {
    #[must_use]
    pub fn new(timers: Rc<Timers>) -> Self {
        Self {
            timers,
            sent: RefCell::default(),
        }
    }

    /// `notifyAutomationFailure`: whether the window was told.
    pub fn notify(
        &self,
        window: Option<&dyn FailureWindow>,
        project_id: Option<&str>,
        failure: &AutomationRunFailure,
    ) -> bool {
        let Some(window) = window.filter(|window| !window.is_destroyed()) else {
            return false;
        };
        let key = format!(
            "{}:{}",
            project_id.unwrap_or("ambient"),
            failure.automation_id
        );
        let now = self.timers.now_ms();
        let last_sent = self.sent.borrow().get(&key).copied();
        if last_sent.is_some_and(|last_sent| now - last_sent < FAILURE_COOLDOWN_MS) {
            return false;
        }
        self.sent.borrow_mut().insert(key, now);
        window.automation_run_failed(failure);
        true
    }
}

impl fmt::Debug for AutomationFailureNotices {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AutomationFailureNotices")
            .finish_non_exhaustive()
    }
}
