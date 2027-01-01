//! `src/main/agent/handoff/`: what the next agent gets when it takes a task over.

mod session_history_reference;
mod transcript_cleanup;

pub use kangentic_agent_common::agent::prompt::handoff::{filter_noise_lines, finalize_transcript};
pub use session_history_reference::{
    SessionHistoryReferenceOptions, build_session_history_reference,
};
pub use transcript_cleanup::{CleanTranscript, TranscriptCleaners, clean_transcript_for_handoff};
