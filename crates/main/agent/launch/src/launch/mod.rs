//! How an agent starts: which options, on which server, and which conversation it can go back to.

mod capability;
mod discovery;
mod execution_target;
mod fallback_paths;
mod first_message_scan;
mod fresh_session;
mod git_for_windows;
mod options;
mod remote_files;
mod server_probe;
mod shim;
mod summarize_slots;
mod version_tag;

pub use capability::{
    ConversationResume, TurnMessageReading, WorkflowAgentFacts, can_be_workflow_agent,
    can_read_turn_user_messages, can_resume_conversation_by_id,
};
pub use discovery::{DiscoveryWarmup, SPAWN_DISCOVERY_SETTLE};
pub use execution_target::resolve_execution_target;
pub use fallback_paths::standard_unix_fallback_paths;
pub use first_message_scan::next_first_message_scan_delay_ms;
pub use fresh_session::{
    CreateSessionRequest, FreshAgentSessionId, FreshLaunch, FreshSessionAgent, SessionIdRead,
    resolve_fresh_agent_session_id,
};
pub use git_for_windows::{
    append_path_folder, git_for_windows_bin_candidates, path_key_of, windows_path_folders,
};
pub use options::resolve_launch_options;
pub use remote_files::{NO_REMOTE_FILES, RemoteFileDeclaration, is_plain_relative_path};
pub use server_probe::{
    no_server_url_status, password_required_status, probe_failure_status, server_http_error_status,
    unhealthy_server_status, wrong_password_status, wrong_username_or_password_status,
};
pub use shim::{
    ShimLaunch, ShimLaunchStrategy, ShimLauncher, execution_policy_allows_scripts, headless_cli_path,
    probe_execution_policy, shim_family_key, shim_sibling,
};
pub use summarize_slots::SummarizeSlots;
pub use version_tag::cli_version_tag;
