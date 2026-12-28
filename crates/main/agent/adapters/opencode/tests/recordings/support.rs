//! What the tests of both agents share.

use std::sync::Arc;

use kangentic_agent_adapters_shared::opencode_goose::handoff::HandoffText;
use kangentic_agent_adapters_shared::opencode_goose::store::{
    StoreAccess, SystemDatabases, TimeWindow, untimed,
};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_shared_types::TranscriptPageDirection;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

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
        self.folder
            .path()
            .join("store.db")
            .to_string_lossy()
            .into_owned()
    }

    pub fn connect(&self) -> Connection {
        let connection = Connection::open(self.path()).unwrap();
        // Nothing here has to outlive a power cut, and waiting for the drive takes most of the tests' time.
        connection
            .pragma_update(None, "synchronous", "OFF")
            .unwrap();
        connection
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

pub fn window(case: &kangentic_port_fixtures::Case, first: usize) -> TimeWindow {
    TimeWindow {
        since_ms: case.argument(first),
        until_ms: case.argument(first + 1),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRequest {
    direction: Option<String>,
    cursor: Option<String>,
    position: Option<u64>,
    until_position: Option<u64>,
    max_bytes: u64,
    source_token: Option<String>,
}

impl From<PageRequest> for TranscriptPageReadRequest {
    fn from(asked: PageRequest) -> Self {
        Self {
            direction: match asked.direction.as_deref() {
                Some("before") => TranscriptPageDirection::Before,
                Some("after") => TranscriptPageDirection::After,
                _ => TranscriptPageDirection::Around,
            },
            cursor: asked.cursor,
            position: asked.position,
            until_position: asked.until_position,
            max_bytes: asked.max_bytes,
            source_token: asked.source_token,
            probe: false,
        }
    }
}

pub fn page_answer(read: TranscriptPageRead) -> Value {
    match read {
        TranscriptPageRead::Page(page) => json!({ "status": "ok", "page": {
            "sourceToken": page.source_token,
            "startCursor": page.start_cursor,
            "endCursor": page.end_cursor,
            "startPosition": page.start_position,
            "endPosition": page.end_position,
            "totalPosition": page.total_position,
            "reachedStart": page.reached_start,
            "reachedEnd": page.reached_end,
            "entries": page.entries,
        } }),
        TranscriptPageRead::Reset => json!({ "status": "reset" }),
        TranscriptPageRead::Unavailable(reason) => {
            json!({ "status": "unavailable", "reason": reason })
        }
    }
}
