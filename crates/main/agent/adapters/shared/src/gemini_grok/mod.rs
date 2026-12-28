//! What Gemini and Grok share. Much of it is what Copilot, Kimi Code and Cursor have.

pub mod adapter;
pub mod cli;
pub mod disk;
pub mod json;
pub mod text;

pub use super::copilot_kimi_cursor::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, FileTimes, Limits, Machine,
    McpConnection, OnAnswerEvent, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow,
    Retrieval, RunRelay, SessionIdSearch, SessionReading, SettingsChangeSpec, StartRunRelay,
    SubagentSpawnLink, SubagentTranscriptSignature, SubagentUsageTurn, TranscriptSource,
};
pub use adapter::SpawnCommandOptions;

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
