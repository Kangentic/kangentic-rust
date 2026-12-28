//! What Copilot, Kimi Code and Cursor share.

pub mod adapter;
pub mod cli;
pub mod events;
pub mod json;
pub mod machine;
pub mod text;
pub mod tool_counts;

pub use adapter::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, Limits, McpConnection,
    OnAnswerEvent, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow,
    RemoteTranscriptIndex, Retrieval, RunRelay, SessionIdSearch, SessionReading,
    SettingsChangeSpec, SpawnCommandOptions, StartRunRelay, SubagentSpawnLink,
    SubagentTranscriptSignature, SubagentUsageTurn, TranscriptSource,
};
pub use machine::{FileTimes, Machine};

use std::sync::{Mutex, MutexGuard, PoisonError};

/// The value behind the lock. No code here panics while it holds one, so a poisoned lock is still whole.
pub fn lock<Value>(mutex: &Mutex<Value>) -> MutexGuard<'_, Value> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does work that waits for the disk on a thread for that.
pub async fn blocking<Answer: Send + 'static>(
    work: impl FnOnce() -> Answer + Send + 'static,
) -> Answer {
    match tokio::task::spawn_blocking(work).await {
        Ok(answer) => answer,
        Err(failure) => std::panic::resume_unwind(failure.into_panic()),
    }
}
