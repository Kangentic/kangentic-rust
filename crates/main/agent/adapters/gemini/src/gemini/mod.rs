//! Gemini CLI.

mod accounts;
mod adapter;
mod answer_stream;
mod capabilities;
mod cleanup;
mod command;
mod conversation_gone;
mod home;
mod hooks;
mod model_name;
mod relocation;
mod session_history;
mod startup;
mod subagents;
mod transcript;
mod transcript_usage;
mod trust;

pub use accounts::{
    derive_gemini_account_settings, gemini_account_support, identify_gemini_home,
    parse_gemini_settings,
};
pub use adapter::GeminiAdapter;
pub use answer_stream::{extract_gemini_answer, gemini_answer_events, remove_gemini_chat};
pub use capabilities::{
    discover_gemini_capabilities, help_names_model_option, models_in_gemini_chats,
};
pub use cleanup::clean_gemini_transcript;
pub use command::{GEMINI_WSL_HOOK_COPY_NAME, GeminiCommandError};
pub use conversation_gone::prove_gemini_conversation_gone;
pub use home::{gemini_chats_directory, gemini_home_directory, gemini_project_directory_name};
pub use hooks::{
    GEMINI_HOOK_SHELL, GeminiHookCall, GeminiHooksError, build_gemini_hooks,
    gemini_background_command_spec, remove_gemini_hooks, strip_kangentic_entries,
};
pub use model_name::{gemini_model_display_name, model_from_gemini_command};
pub use relocation::migrate_gemini_project_data;
pub use session_history::{
    ChatFileSearch, GeminiSessions, gemini_host_chat_search, parse_gemini_session_history,
};
pub use startup::{identify_gemini_user_setup_failure, identify_rejected_home_settings};
pub use subagents::{parse_gemini_subagent_usage, stat_gemini_subagent_transcripts};
pub use transcript::{
    locate_gemini_transcript_file, parse_gemini_transcript, parse_gemini_transcript_window,
    read_gemini_transcript_page, reported_gemini_chat_file, resolve_gemini_transcript_file,
    turn_usage_from_tokens,
};
pub use transcript_usage::{GeminiUsageCursors, estimate_result_tokens};
pub use trust::GeminiTrust;
