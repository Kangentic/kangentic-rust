//! What the Agent Monitor shows: a row for each agent of every project, its last lines of output, and a
//! task's details.
//!
//! It reads the databases, the running sessions and the settings of projects that may not be open. Those
//! belong to other parts of the app, which hand them in as [`MonitorProjects`], [`MonitorSessions`] and
//! [`ProjectSettings`].

mod peek_tracker;
mod snapshot;
mod task_detail;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../boards/shared/src/testing.rs"]
mod testing;
#[cfg(test)]
mod tests;

// The modules name these as `crate::error`.
use kangentic_boards_shared::{error, js, js_date, outside, shared};

use async_trait::async_trait;
use kangentic_shared_domain::sessions::SessionOwner;
use kangentic_shared_types::{
    ActivityReason, ActivityState, BoardName, OrUnknown, Project, SessionEvent, SessionRecord,
    SessionStatus, SessionUsage, ShellPaneOwner, StartBlockedReason, SuspendedBy, Swimlane, Task,
    Workflow,
};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedReceiver;

pub use peek_tracker::{MonitorPeekTracker, PeeksChanged, SAMPLE_INTERVAL};
pub use snapshot::{
    DESCRIPTION_MAX_UNITS, FINISHED_ROWS_MAX, FINISHED_WINDOW_MS, build_monitor_snapshot,
};
pub use task_detail::{ProjectSettings, build_task_detail_bundle, shortcuts_of};

use crate::error::BoardError;

/// The databases of every project.
pub trait MonitorProjects: Send + Sync {
    /// A project.
    ///
    /// # Errors
    ///
    /// When its database cannot be read. That holds for the others too.
    fn project(&self, project_id: &str) -> Result<Option<Project>, BoardError>;

    /// The columns of all its boards, in order.
    ///
    /// # Errors
    ///
    /// When its database cannot be read.
    fn columns(&self, project_id: &str) -> Result<Vec<Swimlane>, BoardError>;

    /// Its boards, in order.
    ///
    /// # Errors
    ///
    /// When its database cannot be read.
    fn boards(&self, project_id: &str) -> Result<Vec<BoardName>, BoardError>;

    /// One of its tasks.
    ///
    /// # Errors
    ///
    /// When its database cannot be read.
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, BoardError>;

    /// What was saved of a session, by any of its ids.
    ///
    /// # Errors
    ///
    /// When its database cannot be read.
    fn session_record(
        &self,
        project_id: &str,
        session_id: &str,
    ) -> Result<Option<SessionRecord>, BoardError>;

    /// One of its workflows. The project may be deleted by now, which is `None`, and never makes a new
    /// database for it.
    ///
    /// # Errors
    ///
    /// When its database cannot be read.
    fn workflow(&self, project_id: &str, workflow_id: &str)
    -> Result<Option<Workflow>, BoardError>;
}

/// `ManagedSessionSummary`: a session the app has now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedSession {
    /// Its id.
    pub id: String,
    /// The task it works on, or a made up id.
    pub task_id: String,
    /// The project.
    pub project_id: String,
    /// What it does.
    pub status: SessionStatus,
    /// When it started.
    pub started_at: String,
    /// Why it did not start.
    pub start_blocked_reason: Option<OrUnknown<StartBlockedReason>>,
    /// Who paused it.
    pub suspended_by: Option<OrUnknown<SuspendedBy>>,
    /// Its shell is slow to run the agent's command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_slow: Option<bool>,
    /// The agent that runs in it.
    pub agent_name: Option<String>,
    /// The column it runs for on its own.
    pub isolated_swimlane_id: Option<String>,
    /// Whether it belongs to no task.
    pub transient: bool,
    /// The workflow, for a workflow's own agent.
    pub workflow_id: Option<String>,
    /// Whose shell pane it is.
    pub shell_for: Option<ShellPaneOwner>,
    /// The task, for a Design agent.
    pub design_agent_for: Option<String>,
    /// The place of a Command Terminal.
    pub command_terminal_slot: Option<String>,
    /// The branch it is on.
    pub command_terminal_branch: Option<String>,
    /// The name it was given.
    pub command_terminal_label: Option<String>,
}

impl SessionOwner for ManagedSession {
    fn is_transient(&self) -> bool {
        self.transient
    }

    fn workflow_id(&self) -> Option<&str> {
        self.workflow_id.as_deref()
    }

    fn shell_for(&self) -> Option<&ShellPaneOwner> {
        self.shell_for.as_ref()
    }

    fn design_agent_for(&self) -> Option<&str> {
        self.design_agent_for.as_deref()
    }
}

/// Something a session did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionSignal {
    /// `output-seen`: the session of this id printed something.
    OutputSeen(String),
    /// `exit`: the session of this id ended.
    Exited(String),
}

/// The sessions the app has now.
#[async_trait]
pub trait MonitorSessions: Send + Sync {
    /// `listManagedSummaries`
    fn list(&self) -> Vec<ManagedSession>;

    /// What a session's agent does.
    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    /// Why it counts as doing that.
    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason>;

    /// The last thing it did.
    fn last_event(&self, session_id: &str) -> Option<SessionEvent>;

    /// What it used so far.
    fn usage(&self, session_id: &str) -> Option<SessionUsage>;

    /// The last lines on its screen.
    ///
    /// # Errors
    ///
    /// When the screen cannot be read.
    async fn output_peek(&self, session_id: &str) -> Result<Vec<String>, BoardError>;

    /// What sessions do from now on, until the receiver is dropped.
    fn signals(&self) -> UnboundedReceiver<SessionSignal>;
}
