//! `src/main/agent/adapters/aider/`

mod adapter;
pub mod capability_discovery;
pub mod chat_history_markdown;
pub mod command_injection_verifier;
pub mod history_paths;
pub mod session_history_parser;
pub mod transcript_cleanup;
pub mod transcript_parser;

use kangentic_agent_adapters_shared::codex_aider::{help, shared};
pub use kangentic_agent_adapters_shared::codex_aider::{launch, machine::Machine};

pub use adapter::{AiderAdapter, AiderServices, aider_answer_usage, extract_aider_answer};
pub use transcript_cleanup::clean_aider_transcript;
