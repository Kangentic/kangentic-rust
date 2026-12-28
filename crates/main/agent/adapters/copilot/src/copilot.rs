//! GitHub Copilot CLI.

mod adapter;
mod answer_stream;
mod capability_discovery;
mod command_builder;
mod home;
mod hooks;
mod project_relocation;
mod session_state;
mod stream;
mod submission;
mod transcript;

pub use adapter::{COPILOT_REMOTE_SESSION_FILES, CopilotAdapter, parse_copilot_version};
pub use answer_stream::{CopilotAnswerReducer, extract_copilot_answer};
pub use command_builder::{CopilotCommandError, copilot_model_flag_value};
pub use home::copilot_home_directory;
pub use hooks::{
    COPILOT_HOOK_SHELL, CopilotHookEntry, CopilotHookEvent, CopilotSessionHooks,
    build_copilot_hooks, copilot_background_command_spec, copilot_hook_events,
    remove_copilot_session_config, write_copilot_session_config,
};
pub use project_relocation::migrate_copilot_project_data;
pub use session_state::{
    SESSION_CONFIG_DIR_NAME, is_session_folder_name, kangentic_session_folders,
    locate_copilot_events_file, seed_resumed_session_state,
};
pub use stream::{CopilotStreamParser, prettify_model_id};
pub use submission::{
    copilot_history_confirms, copilot_history_path, read_recent_copilot_commands,
};
pub use transcript::{
    copilot_transcript_tool_counts, copilot_transcript_usage, parse_copilot_transcript,
    read_copilot_transcript_page,
};
