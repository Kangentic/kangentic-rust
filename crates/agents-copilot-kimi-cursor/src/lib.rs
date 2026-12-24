//! The adapters for Copilot, Kimi Code and Cursor.
//!
//! A module in the folder of an agent is one file of the original. Those beside the folders hold what the three
//! agents share. An adapter has the members of the
//! original's `AgentAdapter` as constants and methods of its own. The task that owns that interface joins them.
//!
//! What the original keeps in a variable of a file, such as a config it has read, is a field of the adapter. The
//! app makes one of each adapter and shares it.
//!
//! A function that reads the disk blocks, as in `kangentic-agent-launch`. Async code runs it on tokio's threads
//! for blocking work, and the async functions here do so themselves.

mod adapter;
mod cli;
pub mod copilot;
pub mod cursor;
mod events;
mod folders;
mod json;
pub mod kimi;
mod machine;
mod text;
mod tool_counts;

pub use adapter::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, Limits, McpConnection, OnAnswerEvent,
    ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow, RemoteTranscriptIndex, Retrieval,
    RunRelay, SessionIdSearch, SessionReading, SettingsChangeSpec, SpawnCommandOptions, StartRunRelay,
    SubagentSpawnLink, SubagentTranscriptSignature, SubagentUsageTurn, TranscriptSource,
};
pub use machine::{FileTimes, Machine};

use std::sync::{Mutex, MutexGuard, PoisonError};

/// The value behind the lock. No code here panics while it holds one, so a poisoned lock is still whole.
pub(crate) fn lock<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does work that waits for the disk on a thread for that.
pub(crate) async fn blocking<Answer: Send + 'static>(
    work: impl FnOnce() -> Answer + Send + 'static,
) -> Answer {
    match tokio::task::spawn_blocking(work).await {
        Ok(answer) => answer,
        Err(failure) => std::panic::resume_unwind(failure.into_panic()),
    }
}
