//! `src/main/agent/adapters/opencode/`: OpenCode 1 and OpenCode 2. Kilo is a fork of the first, and its adapter uses
//! parts of this one.

mod adapter;
mod answer;
mod command;
mod discovery;
mod distro;
mod export;
mod history;
mod host;
mod inventory;
mod messages;
mod plugin;
mod reads;
mod relocation;
mod remote;
mod remote_v2;
mod run;
mod session_id;
mod status;
mod subagents;
mod submitted;
mod terminal;
mod transcript;
mod usage;
mod version;

pub use adapter::{ConfiguredModel, OpenCodeAdapter};
pub use answer::{
    OpenCodeRunFailure, extract_open_code_answer, open_code_answer_events, open_code_session_id,
};
pub use command::{
    OpenCodeCommandBuilder, OpenCodeCommandError, activity_plugin_root, activity_plugin_url,
    installs_activity_plugin, names_activity_plugin, open_code_kangentic_mcp_entry,
    open_code_model_from_command, open_code_v2_model_selection, runs_activity_plugin,
};
pub use discovery::{
    OpenCodeCatalogModel, OpenCodeDiscovery, OpenCodeModelInventory, open_code_v2_inventory,
    parse_open_code_catalog, parse_open_code_models,
};
pub use distro::{
    DistroOpenCodeSession, DistroSessions, distro_session_export_args, distro_session_list_args,
    is_open_code_session_id, parse_open_code_export, parse_open_code_session_list,
};
pub use export::{
    OpenCodeExportPart, open_code_export_from, open_code_export_tool_counts,
    open_code_export_tool_result_tokens, open_code_export_usage, read_open_code_export_file,
};
pub use history::{
    OpenCodeSessionStore, OpenCodeStore, SessionIdCapture, SessionRowPresence, open_code_data_home,
    open_code_db_path, open_code_schema_problems,
};
pub use inventory::OpenCodeModelInventoryCache;
pub use messages::{
    OpenCodeMessageRow, OpenCodePartRow, OpenCodeRemoteMessageEntry, OpenCodeV2MessageRow, OpenCodeV2PartRow,
    OpenCodeV2Parts, fold_open_code_v2_parts, group_open_code_v2_parts, map_open_code_remote_entries,
    map_open_code_rows, open_code_turn_usage, open_code_v2_created_ms, open_code_v2_message_entry,
    open_code_v2_row_entries,
};
pub use plugin::{
    LOAD_MARKER_CLOCK_SLACK_MS, LOAD_MARKER_DISTRO_CLOCK_SLACK_MS, OPENCODE_1_PLUGIN, OPENCODE_2_PLUGIN,
    OPENCODE_HOOK_EVENTS, PluginFile, build_hooks, packaged_plugin_script, read_plugin_load_evidence,
    remove_hooks, remove_leftover_plugin,
};
pub use reads::{OpenCodeParsedWindow, OpenCodeTranscriptInput};
pub use relocation::migrate_open_code_project_data;
pub use remote::{
    OPENCODE_REQUEST_TIMEOUT, OPENCODE_V2_USERNAME, RequestHeaders, ask_server,
    fetch_open_code_session_messages, open_code_auth_headers, open_code_server_major_version,
    open_code_v2_auth_headers, probe_open_code_server, trim_trailing_slash,
};
pub use remote_v2::{
    OpenCodeV2Paging, OpenCodeV2SessionMessages, create_open_code_v2_session,
    fetch_open_code_v2_session_messages, map_open_code_v2_messages, probe_open_code_v2_server,
};
pub use run::{open_code_answer_args, open_code_answer_config, open_code_session_delete_args};
pub use session_id::OpenCodeSessionIds;
pub use status::parse_open_code_status;
pub use subagents::{
    OPENCODE_V1_SUBAGENT_TOOL, OPENCODE_V2_SUBAGENT_TOOL, ParsedSubagentUsage, SubagentSpawnLink,
    SubagentTranscriptSignature, SubagentUsageTurn,
};
pub use submitted::{find_open_code_submitted_text, find_open_code_submitted_text_in_messages};
pub use terminal::{
    OPENCODE_1_STARTED_AS_2, clean_open_code_transcript, describe_open_code_startup_failure,
    identify_open_code_user_setup_failure,
};
pub use transcript::{OpenCodeMessageStore, OpenCodeTranscriptWindow, open_code_message_store};
pub use version::{
    OPENCODE_REMOTE_NEEDS_SERVER_FLAG, OPENCODE_REMOTE_SESSION_NOT_CREATED, OPENCODE_VERSION_UNREADABLE,
    is_open_code_v2, open_code_detector, open_code_has_archived_run, open_code_has_server_flag,
    open_code_major_version, open_code_spawn_wires_v2, open_code_supports_auto_approve,
    open_code_takes_new_session_id, parse_open_code_version,
};
