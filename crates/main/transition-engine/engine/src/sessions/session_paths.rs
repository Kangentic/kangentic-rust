//! The files a session's hooks write.

use kangentic_agent_common::Platform;
pub use kangentic_remote_hosts::sessions::rejoin_sessions::SessionOutputPaths;

/// The files in the session's own folder.
#[must_use]
pub fn session_output_paths(platform: Platform, session_dir: &str) -> SessionOutputPaths {
    SessionOutputPaths {
        status_output_path: platform.join(&[session_dir, "status.json"]),
        events_output_path: platform.join(&[session_dir, "events.jsonl"]),
    }
}
