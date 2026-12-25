//! What a paired phone can see and do.
//!
//! The crate lives on one thread, the app's, like the sessions and the board it reads. Work that waits is
//! handed to [`Background`](kangentic_workflow_core::agent_app::Background), and everything timed runs on one
//! [`Timers`](kangentic_activity_tracking::Timers).
//!
//! The relay, a pairing and the push notifications run on other threads. What they ask of this one goes
//! through [`home::Home`].

pub mod board_event_bus;
pub mod dev_quick_pair;
pub mod handlers;
pub mod home;
pub mod identity;
pub mod prompt_options_probe;
pub mod report;
pub mod request_spans;
pub mod roster_store;
pub mod session;

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
