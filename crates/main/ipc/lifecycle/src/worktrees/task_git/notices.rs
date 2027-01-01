//! What the user is told of a start: that it failed, that its base is old, that a conversation is gone.

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::rc::Rc;

use kangentic_activity_tracking::Timers;
use kangentic_shared_types::{ConversationExpiredNotice, LaunchStartPath, SpawnWarningKind, Task};

use crate::agents::spawn_failure::{
    LaunchReports, SpawnFailureStep, describe_spawn_failure, report_step,
};
use crate::app::{AppState, MainWindow, OpenProject};
use crate::projects::pending_conversation_expired::PendingConversationExpired;

/// How long the same warning of a project is not shown again.
const SPAWN_WARNING_COOLDOWN_MS: f64 = 60_000.0;

/// The app has one, because it remembers which warnings it gave.
pub struct SpawnNotices {
    pub state: Rc<dyn AppState>,
    pub window: Rc<dyn MainWindow>,
    pub open: Rc<dyn OpenProject>,
    pub launches: Rc<dyn LaunchReports>,
    pub timers: Rc<Timers>,
    pub expired: Rc<PendingConversationExpired>,
    /// When each warning was last given, by its project and its cooldown key.
    pub warned: RefCell<HashMap<String, f64>>,
}

/// A warning about a start that goes on.
#[derive(Debug, Clone, Copy)]
pub struct SpawnWarning<'a> {
    pub message: &'a str,
    pub project_id: Option<&'a str>,
    /// Two warnings of one project with the same key are the same one.
    pub cooldown_key: &'a str,
    pub kind: SpawnWarningKind,
}

impl SpawnNotices {
    fn project_or_open(&self, project_id: Option<&str>) -> Option<String> {
        project_id.map(str::to_owned).or_else(|| self.open.id())
    }

    /// `notifySpawnBlocked`: says on the task's card why its agent did not start.
    pub fn spawn_blocked(
        &self,
        task: &Task,
        step: SpawnFailureStep,
        error: &(dyn Error + 'static),
        project_id: Option<&str>,
        start_path: LaunchStartPath,
    ) {
        if self.state.is_shutting_down() {
            return;
        }
        if step != SpawnFailureStep::Agent {
            report_step(&*self.launches, task, step, error, start_path);
        }
        if self.window.is_destroyed() {
            return;
        }
        let text = describe_spawn_failure(step, error);
        let project_id = self.project_or_open(project_id);
        self.window
            .spawn_blocked(&task.id, &task.title, &text, project_id.as_deref());
    }

    /// `notifyConversationExpired`
    pub fn conversation_expired(&self, notice: &ConversationExpiredNotice) {
        if self.state.is_shutting_down() {
            return;
        }
        self.expired.queue(notice.clone());
        if !self.window.is_destroyed() {
            self.window.conversation_expired(notice);
        }
    }

    /// `notifySpawnWarning`
    pub fn spawn_warning(&self, task: &Task, warning: SpawnWarning<'_>) {
        if self.state.is_shutting_down() || self.window.is_destroyed() {
            return;
        }
        let project_id = self.project_or_open(warning.project_id);
        let project = project_id.as_deref().unwrap_or("ambient");
        let key = format!("{project}:{}", warning.cooldown_key);
        let now = self.timers.now_ms();
        let last_sent = self.warned.borrow().get(&key).copied();
        if last_sent.is_some_and(|last_sent| now - last_sent < SPAWN_WARNING_COOLDOWN_MS) {
            return;
        }
        self.warned.borrow_mut().insert(key, now);
        self.window.spawn_warning(
            &task.id,
            warning.message,
            project_id.as_deref(),
            warning.kind,
        );
    }
}

impl fmt::Debug for SpawnNotices {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SpawnNotices")
            .finish_non_exhaustive()
    }
}
