//! The Aider and Codex adapters, and what an agent is handed when it takes a task over from another.
//!
//! - [`aider`] and [`codex`] are one adapter each. A module is one file of the original, and the adapter itself is
//!   a struct with a method for each thing the app asks of it. The trait all adapters share comes with `agent-core`.
//! - [`handoff`] cleans what one agent showed in its terminal, and points the next agent at the conversation.
//! - [`launch`] holds the options a launch passes to either adapter.
//!
//! What the original keeps in a variable of a file, such as the capabilities it has read, is a struct here that
//! the adapter owns. [`Machine`] is what such a struct reads the computer through.
//!
//! A function that reads the disk blocks, as in `kangentic-agent-launch`. Async code runs it on tokio's threads
//! for blocking work.

pub mod aider;
pub mod codex;
pub mod handoff;
mod help;
mod json;
pub mod launch;
mod machine;
mod shared;

pub use machine::Machine;
