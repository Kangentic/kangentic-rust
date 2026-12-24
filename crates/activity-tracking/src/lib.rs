//! What each agent is doing, its background shells, and the usage totals: `src/main/activity-engine/` of
//! the original without its `engine/` folder, and `src/main/usage-stats/`.
//!
//! Nothing here reads a clock, starts a process or opens a file by itself. Each of those is a trait, and
//! the tests pass a fake.

pub mod background_shell;
mod command_detectors;
mod conversation_switch_gate;
pub mod local_time;
mod plan_mode_trail;
#[cfg(test)]
mod recordings;
pub mod usage_stats;

pub use command_detectors::{CommandReader, PrCommandDetector, PushCommandDetector};
pub use conversation_switch_gate::{ConversationSwitchGate, StatusIdVerdict};
pub use plan_mode_trail::PlanModeTrail;
