//! The Kilo adapter. Kilo is a fork of OpenCode 1 and keeps the same database, so most of what reads it is
//! `kangentic_agent_opencode::opencode`.

mod adapter;
mod command;
mod detector;
mod events;
mod paths;
mod remote;
mod session_id;
mod startup_failure;
mod version;

pub use kangentic_agent_adapters_shared::claude_kilo_ollama::adapter::{
    ConfiguredModel, ExitStep, SpawnCommandOptions,
};
use kangentic_agent_adapters_shared::claude_kilo_ollama::{
    adapter::filled, going_on, held, is_truthy, json_object, pattern,
};

use kangentic_agent_common::agent::prompt::handoff::{filter_noise_lines, finalize_transcript};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_opencode::handoff::HandoffText;
use kangentic_agent_opencode::opencode::clean_open_code_transcript;

pub use adapter::{KiloAdapter, kilo_answer_args, kilo_answer_env};
pub use command::{
    KILO_DEFAULT_SERVER_USERNAME, KILO_REMOTE_SESSION_NOT_CREATED, KiloCommandError,
    KiloEnvironment, build_kilo_command, build_kilo_env, kilo_agent_for, kilo_server_username,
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
pub use version::{kilo_supports_auto_approve, kilo_version_parts};

/// The two functions that every agent's cleanup shares, for the one of OpenCode.
struct SharedCleanup;

impl HandoffText for SharedCleanup {
    fn filter_noise_lines<'text>(
        &self,
        lines: Vec<&'text str>,
        agent_patterns: &[JsRegex],
    ) -> Vec<&'text str> {
        filter_noise_lines(lines, agent_patterns)
    }

    fn finalize_transcript(&self, text: &str) -> Option<String> {
        finalize_transcript(text)
    }
}

/// `cleanKiloTranscript(rawTranscript)`
#[must_use]
pub fn clean_kilo_transcript(raw_transcript: &str) -> Option<String> {
    clean_open_code_transcript(raw_transcript, &SharedCleanup)
}
