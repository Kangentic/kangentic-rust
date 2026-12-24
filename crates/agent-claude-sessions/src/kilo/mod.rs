//! The Kilo adapter. Kilo is a fork of OpenCode 1 and keeps the same database, so most of what reads it is
//! `kangentic_agents_opencode_goose::opencode`.

mod adapter;
mod command;
mod detector;
mod events;
mod paths;
mod remote;
mod session_id;
mod startup_failure;
mod version;

use kangentic_agents_opencode_goose::handoff::HandoffText;
use kangentic_agents_opencode_goose::opencode::clean_open_code_transcript;

pub use adapter::{ExitStep, KiloAdapter, kilo_answer_args, kilo_answer_env};
pub use command::{
    KILO_DEFAULT_SERVER_USERNAME, KILO_REMOTE_SESSION_NOT_CREATED, KiloCommandError, KiloEnvironment,
    build_kilo_command, build_kilo_env, kilo_agent_for, kilo_server_username,
};
pub use detector::{kilo_detector, parse_kilo_version};
pub use events::{KILO_PLAN_FOLLOWUP_QUESTION_KEY, parse_kilo_event, parse_kilo_session_start};
pub use paths::KiloPaths;
pub use remote::{
    abandon_kilo_server_session, create_kilo_server_session, kilo_auth_headers, kilo_server_target,
    probe_kilo_server,
};
pub use session_id::is_kilo_session_id;
pub use startup_failure::{describe_kilo_startup_failure, kilo_names_missing_conversation};
pub use version::{KILO_MEASURED_VERSION, kilo_supports_auto_approve, kilo_version_parts};

/// `cleanKiloTranscript(rawTranscript)`
#[must_use]
pub fn clean_kilo_transcript(raw_transcript: &str, handoff: &dyn HandoffText) -> Option<String> {
    clean_open_code_transcript(raw_transcript, handoff)
}
