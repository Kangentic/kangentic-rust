//! The OpenCode adapter.
//!
//! - [`opencode`] is the adapter.
//! - [`spawn`] is what the app hands an adapter.
//! - [`store`] opens the database a CLI keeps for itself. [`handoff`] is what the handoff's crate gives.
//!
//! Everything that reads a file or a database blocks. Async code runs it on tokio's threads for that.

pub mod opencode;

pub use kangentic_agent_adapters_shared::opencode_goose::{
    handoff, paging::TranscriptTail, spawn, store,
};
use kangentic_agent_adapters_shared::opencode_goose::{js, paging};
