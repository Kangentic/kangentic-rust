//! The Antigravity adapter.
//!
//! - [`antigravity::AntigravityAdapter`] is Google's Antigravity CLI, `agy`.
//! - [`spawn`] is what the app hands the adapter. [`handoff::HandoffText`] is what it takes from a later crate.
//!
//! The adapter's functions that are not `async` read and write files, so they block: call them in
//! `spawn_blocking`.

pub mod antigravity;

use kangentic_agent_adapters_shared::antigravity_qwen::{cli, js, terminal_text};
pub use kangentic_agent_adapters_shared::antigravity_qwen::{handoff, spawn};
