//! The second half of the Claude adapter.
//!
//! Each module is one file of the original, under the folder of the agent. [`adapter`] is what the app hands the
//! adapter.
//!
//! A function that reads the disk blocks, as in `kangentic-agent-launch`. Async code runs it on tokio's threads
//! for blocking work.

pub mod claude;

pub use kangentic_agent_adapters_shared::claude_kilo_ollama::adapter;
use kangentic_agent_adapters_shared::claude_kilo_ollama::{
    blocking, going_on, held, is_truthy, json_object, pattern,
};
use kangentic_config::disk::node_message;
