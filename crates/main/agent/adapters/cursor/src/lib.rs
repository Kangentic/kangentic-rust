//! Cursor CLI.

mod adapter;
mod answer_stream;
mod answer_workspace;
mod capability_discovery;
mod command_builder;
mod hook_config;
mod project_file;
mod project_mcp_config;
mod session_paths;
mod stream;
mod transcript;

pub use kangentic_agent_adapters_shared::copilot_kimi_cursor::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, FileTimes, Limits, Machine,
    McpConnection, OnAnswerEvent, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow,
    RemoteTranscriptIndex, Retrieval, RunRelay, SessionIdSearch, SessionReading,
    SettingsChangeSpec, SpawnCommandOptions, StartRunRelay, SubagentSpawnLink,
    SubagentTranscriptSignature, SubagentUsageTurn, TranscriptSource,
};
use kangentic_agent_adapters_shared::copilot_kimi_cursor::{
    blocking, cli, events, json, lock, text,
};

pub use adapter::{ApplyUsage, CursorAdapter, CursorAttachment, parse_cursor_version};
pub use answer_stream::{CursorAnswerReducer, cursor_init_session_id, extract_cursor_answer};
pub use answer_workspace::{CursorMcpEntry, remove_cursor_chat, write_cursor_answer_workspace};
pub use capability_discovery::{
    CursorModelCatalog, CursorModels, parse_cursor_models_output, resolve_cursor_model_id,
};
pub use hook_config::{
    CursorWslHooks, cursor_session_id_from_hook, parse_cursor_hook_event,
    remove_cursor_project_hooks, write_cursor_project_hooks,
};
pub use project_mcp_config::{
    cursor_project_mcp_config_problem, remove_cursor_project_mcp_config,
    write_cursor_project_mcp_config,
};
pub use session_paths::{
    cursor_project_slug, cursor_transcript_file_path, locate_cursor_transcript_file,
    resolve_cursor_transcript_read_path,
};
pub use stream::CursorStreamParser;
pub use transcript::{
    cursor_assistant_blocks, cursor_displayed_user_text, cursor_minute_mark,
    cursor_timestamp_before, cursor_user_timestamp_ms, parse_cursor_clock, parse_cursor_transcript,
    read_cursor_transcript_page,
};
