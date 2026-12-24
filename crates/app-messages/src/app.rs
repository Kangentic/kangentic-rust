//! What this crate asks of the rest of the app. What `kangentic-app-services` and the crates below it already ask
//! of the same parts is taken from there, so this is the one place that names it.

use indexmap::IndexMap;
pub use kangentic_activity_tracking::Timers;
pub use kangentic_app_services::app::{
    AppState, Failure, FixedTags, HANDLER_STEP, MainWindow, OpenProject, Reports, SessionPathContext,
    Sessions,
};
use kangentic_pty_sessions::events::Events;
use kangentic_shared_types::{ActivityReason, ActivityState};
pub use kangentic_workflow_core::agent_app::Background;

/// `sessionManager`, for what tells the user that an agent waits.
pub trait WatchedSessions: Sessions {
    fn events(&self) -> &Events;

    /// `getActivityCache`
    fn activity(&self) -> IndexMap<String, ActivityState>;

    /// `getActivityReason`
    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason>;
}
