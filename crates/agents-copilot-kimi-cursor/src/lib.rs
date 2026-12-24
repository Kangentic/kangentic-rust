//! The adapters for Copilot, Kimi Code and Cursor.
//!
//! Each module is one file of the original, under the folder of its agent. An adapter has the members of the
//! original's `AgentAdapter` as constants and methods of its own. The task that owns that interface joins them.
//!
//! What the original keeps in a variable of a file, such as a config it has read, is a field of the adapter. The
//! app makes one of each adapter and shares it.
//!
//! A function that reads the disk blocks, as in `kangentic-agent-launch`. Async code runs it on tokio's threads
//! for blocking work, and the async functions here do so themselves.

mod adapter;
mod json;
pub mod kimi;
mod machine;
mod text;

pub use adapter::{
    ActivityDetection, AgentServices, Limits, McpConnection, ParsedSubagentUsage, ParsedTranscript,
    ParsedTranscriptWindow, RemoteTranscriptIndex, SessionIdSearch, SessionReading, SpawnCommandOptions,
    SubagentSpawnLink, SubagentTranscriptSignature, SubagentUsageTurn, SummarizeError, TranscriptSource,
};
pub use machine::{CreationTimes, Machine};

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
