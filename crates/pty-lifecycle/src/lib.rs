//! How a terminal starts, is read and ends.
//!
//! - [`spawn`] builds what a terminal is started with and what is typed into it.
//! - [`write_queue`] and [`terminal_input_content`] are what goes into a running one.
//! - [`terminal_submit`] types and pastes for the app.
//! - [`lifecycle`] is what is kept for a session while its terminal runs, and [`turn_settled`] whether its
//!   agent is done.
//! - [`readers`] reads what the agent writes to its files.
//! - [`main_thread`] is what the parts with timers and files run on.
//! - [`pty_handle`] is a running terminal, which the terminal host provides.
//! - [`virtual_screen`] reads what a program drew.
//! - [`agent_parser`] is what this crate asks of an agent's adapter.
//!
//! The original reads `process.platform`. A function here takes a [`Platform`], and the app passes
//! [`Platform::current`].

pub mod agent_parser;
pub mod lifecycle;
pub mod main_thread;
pub mod pty_handle;
pub mod readers;
pub mod spawn;
pub mod terminal_input_content;
pub mod terminal_submit;
#[cfg(test)]
mod testing;
pub mod turn_settled;
pub mod virtual_screen;
pub mod write_queue;

pub use kangentic_agent_common::Platform;
