//! What each agent is doing, its background shells, and the usage totals: `src/main/activity-engine/` of
//! the original without its `engine/` folder, and `src/main/usage-stats/`.
//!
//! Nothing here reads a clock, starts a process or opens a file by itself. Each of those is a trait, and
//! the tests pass a fake.

pub mod background_shell;
mod command_detectors;
mod conversation_switch_gate;
mod engine;
mod events;
pub mod local_time;
mod plan_approval_gate;
mod plan_mode_trail;
mod pty_activity_tracker;
#[cfg(test)]
mod recordings;
mod timers;
pub mod usage_stats;
mod user_interrupt_coordinator;

pub use command_detectors::{CommandReader, PrCommandDetector, PushCommandDetector};
pub use conversation_switch_gate::{ConversationSwitchGate, StatusIdVerdict};
pub use engine::{ActivityEngine, EngineState};
pub use plan_approval_gate::{
    PLAN_APPROVAL_HOLD, PLAN_APPROVAL_MARKER_WINDOW, PlanApprovalGate, PlanApprovalHost, TOOL_APPROVAL_HOLD,
    TOOL_APPROVAL_MARKER_WINDOW, TOOL_APPROVAL_WAIT,
};
pub use plan_mode_trail::PlanModeTrail;
pub use pty_activity_tracker::{PtyActivityHost, PtyActivityTracker};
pub use timers::{Clock, SystemClock, TimerId, Timers};
pub use user_interrupt_coordinator::{InterruptHost, UserInterruptCoordinator, UserInterruptReason};
