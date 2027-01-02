//! What an app that is replaced knows of a session whose agent works on, for the app that takes the session over.

use kangentic_activity_tracking::CarriedTelemetry;
use serde::{Deserialize, Serialize};

use crate::readers::status_file_reader::StatusFilePosition;

/// How far the files of the agent were read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarriedFiles {
    /// In the file that the hooks add to.
    pub events_read: u64,
    pub last_status: Option<String>,
    /// The status file gave a usage, and from then on the history is not read.
    pub has_received_status: bool,
    /// In the agent's own history. `None` while it was not read.
    pub history_read: Option<u64>,
}

impl CarriedFiles {
    #[must_use]
    pub fn new(status: Option<StatusFilePosition>, history_read: Option<u64>) -> Self {
        let read = Self {
            history_read,
            ..Self::default()
        };
        match status {
            Some(status) => Self {
                events_read: status.events_read,
                last_status: status.last_status,
                has_received_status: status.has_received_status,
                ..read
            },
            None => read,
        }
    }
}

/// What a start of a session would find out, or begin anew.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CarriedSession {
    pub started_at: String,
    pub files: CarriedFiles,
    pub telemetry: CarriedTelemetry,
}
