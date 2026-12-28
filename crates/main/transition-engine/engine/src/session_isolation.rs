//! Whether a column runs a task's main session or one of its own.

use kangentic_shared_types::{OrUnknown, SessionSpawnStrategy, SessionTarget, Swimlane};

/// Which session a column runs. The main one without a column.
#[must_use]
pub fn resolve_session_target(lane: Option<&Swimlane>) -> OrUnknown<SessionTarget> {
    lane.map_or_else(
        || SessionTarget::Main.into(),
        |lane| lane.session_target.clone(),
    )
}

/// The column whose own session a task runs there. `None` for the task's main session.
#[must_use]
pub fn resolve_isolated_swimlane_id(lane: Option<&Swimlane>) -> Option<&str> {
    lane.filter(|lane| lane.session_target == SessionTarget::Isolated)
        .map(|lane| lane.id.as_str())
}

/// Whether a card that enters gets a new session. The original has a default for a column that states no
/// strategy, and a stored column always states one.
#[must_use]
pub fn resolve_force_fresh(lane: Option<&Swimlane>) -> bool {
    lane.is_some_and(|lane| lane.session_spawn_strategy == SessionSpawnStrategy::AlwaysSpawnNew)
}
