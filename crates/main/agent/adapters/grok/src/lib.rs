//! Grok Build.

mod accounts;
mod adapter;
mod capabilities;
mod cleanup;
mod command;
mod hooks;
mod mcp_config;
mod relocation;
mod session_history;
mod session_paths;
mod startup;
mod stream;
mod submission;
mod transcript;
mod trust;

pub use kangentic_agent_adapters_shared::gemini_grok::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, FileTimes, Limits, Machine,
    McpConnection, OnAnswerEvent, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow,
    Retrieval, RunRelay, SessionIdSearch, SessionReading, SettingsChangeSpec, SpawnCommandOptions,
    StartRunRelay, SubagentSpawnLink, SubagentTranscriptSignature, SubagentUsageTurn,
    TranscriptSource,
};
use kangentic_agent_adapters_shared::gemini_grok::{blocking, cli, disk, json, lock, text};

pub use accounts::{GrokAccounts, identify_grok_auth_file, parse_grok_billing};
pub use adapter::{GrokAdapter, grok_init_session_id, parse_grok_version};
pub use capabilities::GrokCapabilities;
pub use cleanup::clean_grok_transcript;
pub use command::GrokCommandError;
pub use hooks::{
    GROK_WSL_HOOK_COPY_NAME, GrokHookCall, GrokHooksError, build_grok_hooks,
    grok_background_command_spec, remove_grok_hooks_file, write_grok_hooks_file,
};
pub use mcp_config::{
    GrokMcpBlock, grok_config_path, remove_grok_mcp_config, write_grok_mcp_config,
};
pub use relocation::migrate_grok_project_data;
pub use session_history::{GrokModels, GrokSessionReading, PartialCost};
pub use session_paths::{
    grok_agent_host_transcript_path, grok_agent_host_usage_path, grok_chat_history_path,
    grok_home_directory, grok_session_directory, grok_sessions_directory_name,
    grok_transcript_read_path, grok_updates_path, locate_grok_transcript_file,
    locate_grok_updates_file,
};
pub use startup::identify_grok_user_setup_failure;
pub use stream::GrokTuiParser;
pub use submission::{extract_grok_user_turn, is_grok_command_submitted};
pub use transcript::{
    extract_text_content, grok_transcript_tool_counts, grok_transcript_usage,
    parse_grok_transcript, parse_grok_transcript_window, read_grok_transcript_page,
    unwrap_user_query,
};
pub use trust::{GrokTrust, normalize_for_compare};
