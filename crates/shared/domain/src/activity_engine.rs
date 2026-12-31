//! Whether an agent waits for the user or works.

use kangentic_shared_types::ActivityState;

use kangentic_shared_types::text_enum;

text_enum! {
    /// The two buckets every activity falls in.
    pub enum ActivityDisposition {
        Idle = "idle",
        Active = "active",
    }
}

/// The one place that sorts an [`ActivityState`] into a bucket. Never compare with a single state instead.
#[must_use]
pub const fn disposition_of(state: ActivityState) -> ActivityDisposition {
    match state {
        ActivityState::Idle | ActivityState::Permission => ActivityDisposition::Idle,
        ActivityState::Thinking => ActivityDisposition::Active,
    }
}

/// Whether the agent waits for the user. A session with no known state does not.
#[must_use]
pub fn requires_user_interaction(state: Option<ActivityState>) -> bool {
    state.map(disposition_of) == Some(ActivityDisposition::Idle)
}

/// Whether the agent works. A session with no known state does not.
#[must_use]
pub fn is_active(state: Option<ActivityState>) -> bool {
    state.map(disposition_of) == Some(ActivityDisposition::Active)
}

/// In a command, it says that the command keeps running and does not mean the agent is at work.
pub const NO_ACTIVITY_HOLD_FLAG: &str = "--kangentic-no-activity-hold";

/// The tool an agent marks such a command with after it started.
pub const MARK_BACKGROUND_SERVICE_TOOL: &str = "kangentic_mark_background_service";
