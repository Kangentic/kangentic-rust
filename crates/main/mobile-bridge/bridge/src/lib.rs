//! What a paired phone can see and do.
//!
//! The crate lives on one thread, the app's, like the sessions and the board it reads. Work that waits is
//! handed to [`Background`](kangentic_workflows::agent::agent_app::Background), and everything timed runs on one
//! [`Timers`](kangentic_activity_tracking::Timers).
//!
//! The relay, a pairing and the push notifications run on other threads. What they ask of this one goes
//! through an [`AppThread`](kangentic_ipc_session_handlers::app_thread::AppThread).

pub mod app;
pub mod board_event_bus;
pub mod capability_router;
pub mod desktop;
pub mod desktop_actions;
pub mod dev_quick_pair;
pub mod handlers;
pub mod identity;
pub mod listeners;
pub mod phone_sessions;
pub mod phone_tasks;
pub mod prompt_options_probe;
pub mod queue_place_feed;
pub mod report;
pub mod request_spans;
pub mod roster_store;
pub mod service;
pub mod session;
pub mod session_lifecycle_feed;
pub mod spawn_progress_feed;
pub mod transcripts;

#[cfg(test)]
#[path = "../../../agent/core/tests/agents/stand_in.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod stand_in;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
