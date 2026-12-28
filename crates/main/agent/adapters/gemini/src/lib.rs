//! The adapters for Gemini and Grok.
//!
//! Each module is one file of the original, under the folder of its agent. An adapter has the members of the
//! original's `AgentAdapter` as constants and methods of its own. The task that owns that interface joins them.
//!
//! What the original keeps in a variable of a file, such as the chats it has read, is a field of the adapter. The
//! app makes one of each adapter and shares it.
//!
//! A function that reads the disk blocks, as in `kangentic-agent-launch`. Async code runs it on tokio's threads
//! for blocking work, and the async functions here do so themselves.

mod adapter;
mod cli;
mod disk;
pub mod gemini;
pub mod grok;
mod json;
mod text;

pub use adapter::SpawnCommandOptions;
pub use kangentic_agent_adapters_shared::copilot_kimi_cursor::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, FileTimes, Limits, Machine, McpConnection,
    OnAnswerEvent, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow, Retrieval, RunRelay,
    SessionIdSearch, SessionReading, SettingsChangeSpec, StartRunRelay, SubagentSpawnLink,
    SubagentTranscriptSignature, SubagentUsageTurn, TranscriptSource,
};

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
