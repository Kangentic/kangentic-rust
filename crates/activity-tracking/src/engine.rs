//! What this crate needs of the activity engine (`src/main/activity-engine/engine/`), which another task
//! ports.

use kangentic_shared_types::{ActivityState, SessionEvent};

/// What the engine knows of one session, as far as this crate reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineState {
    pub activity: ActivityState,
    pub turn_active: bool,
    pub pending_tool_count: u32,
    pub subagent_depth: u32,
}

/// Decides what each session is doing. A call may call back into its owner before it returns.
pub trait ActivityEngine {
    fn state(&self, session_id: &str) -> Option<EngineState>;

    fn process_event(&self, session_id: &str, event: &SessionEvent);

    /// Forgets the open tool calls and subagents of a turn the user stopped, and reports nothing.
    fn discard_interrupted_turn_work(&self, session_id: &str);
}
