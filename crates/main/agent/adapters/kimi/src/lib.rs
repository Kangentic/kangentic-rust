//! Kimi Code.

mod adapter;
mod cached_file;
mod capability_discovery;
mod command_builder;
mod config_toml;
mod home;
mod login_evidence;
mod mcp_config;
mod session_history;
mod session_index;
mod subagents;
mod transcript;
mod transcript_cleanup;
mod transcript_usage;
mod wire;

pub use kangentic_agent_adapters_shared::copilot_kimi_cursor::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, FileTimes, Limits, Machine,
    McpConnection, OnAnswerEvent, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow,
    RemoteTranscriptIndex, Retrieval, RunRelay, SessionIdSearch, SessionReading,
    SettingsChangeSpec, SpawnCommandOptions, StartRunRelay, SubagentSpawnLink,
    SubagentTranscriptSignature, SubagentUsageTurn, TranscriptSource,
};
use kangentic_agent_adapters_shared::copilot_kimi_cursor::{
    blocking, cli, events, json, lock, machine, text, tool_counts,
};

pub use adapter::{KimiAdapter, last_assistant_text, parse_kimi_version};
pub use capability_discovery::{capabilities_from_config, help_text_has_model_flag};
pub use command_builder::kimi_permission_flags;
pub use config_toml::{KimiCodeConfig, KimiModelEntry, parse_kimi_code_config};
pub use home::{KimiHome, kimi_main_wire_path, kimi_work_dir_compare_key};
pub use mcp_config::{
    KIMI_WSL_HOOK_COPY_NAME, KimiMcpError, kimi_project_mcp_config_problem,
    remove_kimi_project_mcp_config, write_kimi_project_mcp_config,
};
pub use session_history::KimiHistoryParser;
pub use session_index::{
    KimiSession, KimiSessionIndexEntry, kimi_session_ids_in_folder, parse_kimi_session_index,
};
pub use subagents::{
    KIMI_SUBAGENT_TOOL, parse_kimi_subagent_usage, stat_kimi_subagent_transcripts,
};
pub use transcript::{
    parse_kimi_transcript, parse_kimi_transcript_window, read_kimi_transcript_page,
};
pub use transcript_cleanup::clean_kimi_transcript;
pub use transcript_usage::{kimi_transcript_tool_counts, kimi_transcript_usage};
pub use wire::{
    ModelByAlias, WireParseOptions, content_parts_text, parse_record_time, parse_wire_jsonl,
};
