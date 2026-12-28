//! The Claude adapter: the half that `kangentic-agent-claude` does not have. Each module is one file of the original,
//! and [`answers`] the runs of its adapter that have no terminal.

pub mod adapter;
pub mod answers;
pub mod capability_discovery;
pub mod command_builder;
pub mod conversation_gone;
pub mod detector;
pub mod history_view;
pub mod model_list_handshake;
pub mod model_picker_probe;
pub mod permission_rejection_transcript;
pub mod project_relocation;
pub mod queued_user_messages;
pub mod remote_trust;
pub mod resume_transcript;
pub mod session_history_parser;
mod settings_layers;
pub mod slash_command_verifier;
pub mod startup_failure;
pub mod subscription_fallback;
pub mod tool_results_written;
pub mod transcript_cleanup;
pub mod trust_manager;

pub use adapter::{ClaudeAdapter, ClaudeServices};
