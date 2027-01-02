//! What is kept for each session between its start and its end.
//!
//! [`agent_output_tracker`], [`first_output_tracker::FirstOutputTracker`] and [`resize_manager`] read every
//! chunk of output, so the terminal host owns them. They hold no timer and take the time as an argument. The
//! rest belongs to the session manager and runs on its [`Timers`](kangentic_activity_tracking::Timers).

pub mod adapter_lifecycle;
pub mod agent_output_tracker;
pub mod carried_session;
pub mod deferred_kill;
pub mod first_output_tracker;
pub mod pty_kill;
pub mod quoted_session_ids;
pub mod ready_shell;
pub mod resize_manager;
pub mod session_file_manager;
pub mod session_id_manager;
pub mod session_parts;
pub mod session_spawn_flow;
