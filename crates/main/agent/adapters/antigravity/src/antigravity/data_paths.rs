//! `data-paths.ts`: where agy keeps what it saves.

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_home_dir};

/// agy's own folder in the home of the user it runs as.
#[derive(Debug, Clone)]
pub struct AntigravityData {
    platform: Platform,
    root: String,
}

impl AntigravityData {
    /// The folder of an agy in `place`, as this computer reaches it. `home` is this computer's.
    #[must_use]
    pub fn new(platform: Platform, home: &str, place: Option<&CliPlace>) -> Self {
        let root = platform.join(&[cli_home_dir(place, home), ".gemini", "antigravity-cli"]);
        Self { platform, root }
    }

    pub(super) fn path(&self, parts: &[&str]) -> String {
        let mut path = vec![self.root.as_str()];
        path.extend(parts);
        self.platform.join(&path)
    }

    #[must_use]
    pub fn settings(&self) -> String {
        self.path(&["settings.json"])
    }

    #[must_use]
    pub fn conversations(&self) -> String {
        self.path(&["conversations"])
    }

    /// The file that names the last conversation of each folder.
    #[must_use]
    pub fn last_conversations(&self) -> String {
        self.path(&["cache", "last_conversations.json"])
    }

    #[must_use]
    pub fn transcript(&self, conversation_id: &str) -> String {
        self.path(&[
            "brain",
            conversation_id,
            ".system_generated",
            "logs",
            "transcript.jsonl",
        ])
    }
}
