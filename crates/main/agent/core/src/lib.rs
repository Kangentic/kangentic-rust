//! The agents the app knows, their conversations, and the server and hooks they connect through.
//!
//! - [`adapter`]: what the app asks of an agent, and each agent's answer.
//! - [`agent_ahead`]: asks the agent of the open project for its version before the first card needs it.
//! - [`registry`]: every agent by its name.
//! - [`agent_list`]: which agents a project can use, and what each can do.
//! - [`project_context`]: what the tools do in one project, and what follows when an agent changes its board.
//! - [`server`]: what agents call the app's tools through.
//! - [`server_start_failure`]: why the server agents connect to is not there.
//! - [`transcripts`]: what an agent and its user said, read from the agent's own files.
//! - [`hook`]: what an agent's CLI starts as a hook. `src/bin/agent-hook.rs` is the program.

pub mod adapter;
pub mod agent_ahead;
pub mod agent_list;
pub mod hook;
pub mod project_context;
pub mod registry;
pub mod server;
pub mod server_start_failure;
pub mod transcripts;

use std::sync::{Mutex, MutexGuard, PoisonError};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
