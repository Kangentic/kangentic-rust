//! `src/main/agent/adapters/codex/`

pub mod accounts;
pub mod adapter;
pub mod app_server_rpc;
pub mod capability_discovery;
pub mod command_builder;
pub mod command_injection_verifier;
pub mod config_toml;
pub mod detector;
pub mod help_features;
pub mod hook_manager;
pub mod hook_trust;
pub mod model_catalog;
pub mod model_command;
pub mod permissions;
pub mod program_status_parser;
pub mod project_relocation;
pub mod rate_limits;
pub mod session_history_parser;
pub mod startup_failure;
pub mod subagent_usage;
pub mod transcript_cleanup;
pub mod transcript_parser;
pub mod transcript_usage;
pub mod trust_manager;

pub use adapter::{CodexAdapter, CodexServices};
pub use transcript_cleanup::clean_codex_transcript;
