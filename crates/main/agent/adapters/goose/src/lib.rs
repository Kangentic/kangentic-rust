//! `src/main/agent/adapters/goose/`: Goose, the agent of Block.

mod adapter;
mod export;
mod hooks;
mod messages;
mod relay;
mod session_store;
mod terminal;
mod transcript;

pub use kangentic_agent_adapters_shared::opencode_goose::{
    handoff, paging::TranscriptTail, spawn, store,
};
use kangentic_agent_adapters_shared::opencode_goose::{js, paging};

pub use adapter::{GooseAdapter, GooseSessionAttachment, GooseTranscriptInput};
pub use export::{GooseExport, parse_goose_export, read_goose_export_file};
pub use hooks::{
    GOOSE_EVENTS_PATH_ENV, GOOSE_PLUGIN_NAME, GOOSE_WSL_HOOK_COPY_NAME, GooseHookAction,
    GooseHookError, GooseHookRule, GooseHookTransport, GooseHooksFile, build_goose_hooks,
    goose_plugin_directory, goose_windows_hook_path, remove_goose_hooks, write_goose_hooks,
};
pub use messages::{
    GooseMessageRow, MapGooseRowsOptions, ToolCallTally, goose_timestamp_ms, map_goose_rows,
    tally_tool_rows,
};
pub use relay::{goose_configured_names, resumed_relay_name};
pub use session_store::{
    GooseDatabaseStamp, GooseSavedExtension, GooseSessionRow, GooseStore, find_goose_session,
    goose_config_path, goose_data_directory, goose_sessions_database_path,
};
pub use terminal::{
    clean_goose_transcript, goose_detector, goose_program_status_parser, parse_goose_version,
};
