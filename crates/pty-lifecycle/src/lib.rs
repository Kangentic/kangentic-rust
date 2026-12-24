//! How a terminal starts, is read and ends.
//!
//! - [`spawn`] builds what a terminal is started with and what is typed into it.
//! - [`write_queue`] and [`terminal_input_content`] are what goes into a running one.
//! - [`virtual_screen`] reads what a program drew.
//! - [`agent_parser`] is what this crate asks of an agent's adapter.
//!
//! The original reads `process.platform`. A function here takes a [`Platform`], and the app passes
//! [`Platform::current`].

pub mod agent_parser;
pub mod spawn;
pub mod terminal_input_content;
#[cfg(test)]
mod testing;
pub mod virtual_screen;
pub mod write_queue;

pub use kangentic_agent_common::Platform;
