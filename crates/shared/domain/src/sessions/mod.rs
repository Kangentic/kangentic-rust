//! An agent's session: whether it is live, whom it belongs to, its place in the line and in its column.

mod owner;
mod queue_place;
mod resume;
mod run_order;

pub use owner::*;
pub use queue_place::*;
pub use resume::*;
pub use run_order::*;

use kangentic_shared_types::{
    Session, SessionSpawnStrategy, SessionStatus, SessionTarget, ShellPaneOwner,
};

/// What a session says about whom it belongs to. An empty id is the same as none.
pub trait SessionOwner {
    fn is_transient(&self) -> bool;
    fn workflow_id(&self) -> Option<&str>;
    fn shell_for(&self) -> Option<&ShellPaneOwner>;
    fn design_agent_for(&self) -> Option<&str>;
}

/// A session in a list of them.
pub trait SessionRow: SessionOwner {
    fn id(&self) -> &str;
    fn task_id(&self) -> &str;
    fn project_id(&self) -> &str;
    fn status(&self) -> SessionStatus;
    fn started_at(&self) -> &str;
    fn command_terminal_slot(&self) -> Option<&str>;
}

impl SessionOwner for Session {
    fn is_transient(&self) -> bool {
        self.transient.unwrap_or(false)
    }

    fn workflow_id(&self) -> Option<&str> {
        self.workflow_id.as_ref()?.as_deref()
    }

    fn shell_for(&self) -> Option<&ShellPaneOwner> {
        self.shell_for.as_ref()?.as_ref()
    }

    fn design_agent_for(&self) -> Option<&str> {
        self.design_agent_for.as_ref()?.as_deref()
    }
}

impl SessionRow for Session {
    fn id(&self) -> &str {
        &self.id
    }

    fn task_id(&self) -> &str {
        &self.task_id
    }

    fn project_id(&self) -> &str {
        &self.project_id
    }

    fn status(&self) -> SessionStatus {
        self.status
    }

    fn started_at(&self) -> &str {
        &self.started_at
    }

    fn command_terminal_slot(&self) -> Option<&str> {
        self.command_terminal_slot.as_ref()?.as_deref()
    }
}

/// Whether a session runs or waits to.
#[must_use]
pub const fn is_live_session_status(status: SessionStatus) -> bool {
    matches!(status, SessionStatus::Running | SessionStatus::Queued)
}

/// Which of a task's two sessions counts: the live one, else the one that started last.
#[must_use]
pub fn prefer_session_for_task<'a, Row: SessionRow>(first: &'a Row, second: &'a Row) -> &'a Row {
    let is_live = |row: &Row| is_live_session_status(row.status());
    let takes_second = if is_live(first) == is_live(second) {
        second.started_at() > first.started_at()
    } else {
        is_live(second)
    };
    if takes_second { second } else { first }
}

/// The strategy a column gets with another target, when its own is the usual one of the target before.
#[must_use]
pub fn snap_spawn_strategy_to_target(
    previous: SessionTarget,
    next: SessionTarget,
    current: SessionSpawnStrategy,
) -> SessionSpawnStrategy {
    if next == previous {
        return current;
    }
    match next {
        SessionTarget::Isolated => SessionSpawnStrategy::AlwaysSpawnNew,
        SessionTarget::Main => SessionSpawnStrategy::CreateOrResume,
    }
}

/// Whether the agent said how long its context is.
#[must_use]
pub fn is_context_window_known(context_window_size: f64) -> bool {
    context_window_size > 0.0
}

/// Whether it is known how full a context is: from its size, or because the agent gave only a percentage.
#[must_use]
pub fn is_context_occupancy_known(
    context_window_size: f64,
    used_tokens: f64,
    used_percentage: f64,
) -> bool {
    let has_used_tokens = used_tokens > 0.0;
    is_context_window_known(context_window_size)
        || (!has_used_tokens && used_percentage.is_finite() && used_percentage > 0.0)
}
