//! The files a session's hooks write.

use kangentic_agent_common::Platform;
use serde::Serialize;

/// Where a session's status line and its events go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOutputPaths {
    pub status_output_path: String,
    pub events_output_path: String,
}

/// The files in the session's own folder.
#[must_use]
pub fn session_output_paths(platform: Platform, session_dir: &str) -> SessionOutputPaths {
    SessionOutputPaths {
        status_output_path: platform.join(&[session_dir, "status.json"]),
        events_output_path: platform.join(&[session_dir, "events.jsonl"]),
    }
}
