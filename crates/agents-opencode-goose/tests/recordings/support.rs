//! What the tests of both agents share.

use std::sync::Arc;

use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agents_opencode_goose::handoff::HandoffText;
use kangentic_agents_opencode_goose::store::{StoreAccess, SystemDatabases, untimed};
use rusqlite::Connection;

/// A database of its own, in a folder that goes away with it.
pub struct TestDatabase {
    folder: tempfile::TempDir,
}

impl TestDatabase {
    pub fn holding(sql: &[String]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let database = Self { folder };
        let connection = database.connect();
        for statement in sql {
            connection.execute_batch(statement).unwrap();
        }
        database
    }

    pub fn path(&self) -> String {
        self.folder.path().join("store.db").to_string_lossy().into_owned()
    }

    pub fn connect(&self) -> Connection {
        Connection::open(self.path()).unwrap()
    }
}

pub fn store_access() -> StoreAccess {
    StoreAccess {
        files: Arc::new(SystemFiles),
        databases: Arc::new(SystemDatabases),
        time_sync_work: untimed(),
    }
}

/// The part of the shared cleanup these inputs reach.
pub struct Cleanup;

impl HandoffText for Cleanup {
    fn filter_noise_lines<'text>(
        &self,
        lines: Vec<&'text str>,
        agent_patterns: &[JsRegex],
    ) -> Vec<&'text str> {
        let is_noise = |line: &str| agent_patterns.iter().any(|pattern| pattern.is_match(line));
        lines.into_iter().filter(|line| !is_noise(line)).collect()
    }

    fn finalize_transcript(&self, text: &str) -> Option<String> {
        let text = JsRegex::new(r"\n{3,}", "g").replace_all_with(text, |_| "\n\n".to_owned());
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    }
}
