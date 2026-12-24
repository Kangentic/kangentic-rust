use std::collections::HashMap;

use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_agents_opencode_goose::goose::*;
use kangentic_agents_opencode_goose::handoff::HandoffText;
use kangentic_shared_types::{Number, TranscriptEntry, TranscriptPageDirection};
use proptest::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::load;
use crate::support::{TestDatabase, store_access};

/// 2026-12-24T03:00:00.000Z
const NOW: f64 = 1_798_081_200_000.0;

fn store() -> GooseStore {
    GooseStore::new(store_access())
}

#[test]
fn finds_gooses_folders() {
    for case in load("goose-paths") {
        let environment: Environment = case.argument(0);
        let platform = match case.argument::<String>(1).as_str() {
            "win32" => Platform::Windows,
            "darwin" => Platform::MacOs,
            _ => Platform::Linux,
        };
        let home: String = case.argument(2);
        case.assert_returns(&[
            goose_data_directory(&environment, platform, &home),
            goose_config_path(&environment, platform, &home),
        ]);
    }
}

#[test]
fn reads_a_session() {
    for case in load("goose-session") {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        let name: String = case.argument(1);
        let session = store().session(&database.path(), &name);
        case.assert_returns(&json!({
            "session": session,
            "usage": session.as_ref().and_then(GooseSessionRow::usage),
            "lifetime": store().transcript_usage(&database.path(), &name),
        }));
    }
}

#[test]
fn reads_the_saved_extensions() {
    for case in load("goose-saved-extensions") {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        case.assert_returns(&store().saved_extensions(&database.path(), &case.argument::<String>(1)));
    }
}

#[test]
fn maps_messages_to_entries() {
    for case in load("goose-map-rows") {
        let rows: Vec<GooseMessageRow> = case.argument(0);
        let model: Option<String> = case.argument(1);
        let conversation: Option<String> = case.argument(2);
        let positions: Option<Vec<(i64, u64)>> = case.argument(3);
        let positions: HashMap<i64, u64> = positions.into_iter().flatten().collect();
        let options = MapGooseRowsOptions {
            model: model.as_deref(),
            origin: conversation.as_deref().map(|id| (id, &positions)),
        };
        case.assert_returns(&map_goose_rows(&rows, &options));
    }
    for case in load("goose-timestamp") {
        case.assert_returns(&goose_timestamp_ms(case.argument(0)));
    }
}

#[test]
fn counts_tool_calls() {
    for case in load("goose-tally") {
        let rows: Vec<GooseMessageRow> = case.argument(0);
        let rows = rows
            .iter()
            .map(|row| (row.content_json.as_str(), row.created_timestamp));
        let tally = tally_tool_rows(rows, window(&case, 1));
        case.assert_returns(&json!({
            "calls": tally.call_count_by_tool,
            "tokens": tally.result_tokens_by_tool,
            "counts": tally.counts(),
        }));
    }
    for case in load("goose-tool-counts") {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        let (path, name) = (database.path(), case.argument::<String>(1));
        let window = window(&case, 2);
        case.assert_returns(&(
            store().tool_counts(&path, &name, window),
            store().tool_result_tokens(&path, &name, window),
        ));
    }
}

fn window(case: &kangentic_port_fixtures::Case, first: usize) -> TimeWindow {
    TimeWindow {
        since_ms: case.argument(first),
        until_ms: case.argument(first + 1),
    }
}

#[test]
fn reads_the_end_of_a_conversation() {
    for case in load("goose-tail") {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        let tail = store().tail(&database.path(), &case.argument::<String>(1), case.argument(2));
        case.assert_returns(&json!({ "entries": tail.entries, "totalPosition": tail.total_position }));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageRequest {
    direction: Option<String>,
    cursor: Option<String>,
    position: Option<u64>,
    until_position: Option<u64>,
    max_bytes: u64,
    source_token: Option<String>,
}

fn request(asked: PageRequest) -> TranscriptPageReadRequest {
    TranscriptPageReadRequest {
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

fn page_answer(read: TranscriptPageRead) -> Value {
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
        TranscriptPageRead::Unavailable(reason) => json!({ "status": "unavailable", "reason": reason }),
    }
}

#[test]
fn reads_pages() {
    for case in load("goose-pages") {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        let name: String = case.argument(1);
        let requests: Vec<PageRequest> = case.argument(2);
        let answers = requests
            .into_iter()
            .map(|asked| page_answer(store().page(&database.path(), &name, &request(asked))));
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}

#[test]
fn answers_nothing_without_a_database() {
    let missing = tempfile::tempdir().unwrap().path().join("nope.db");
    let missing = missing.to_string_lossy();
    assert_eq!(store().session(&missing, "x"), None);
    assert_eq!(store().saved_extensions(&missing, "x"), None);
    assert_eq!(store().tail(&missing, "x", 200), GooseTranscript::default());
    assert_eq!(store().stamp(&missing), None);
    let asked = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::Before,
        cursor: None,
        position: None,
        until_position: None,
        max_bytes: 200,
        source_token: None,
        probe: false,
    };
    assert_eq!(
        page_answer(store().page(&missing, "x", &asked)),
        json!({ "status": "unavailable", "reason": "file_missing" })
    );
}

#[test]
fn never_writes_to_gooses_database() {
    let database = TestDatabase::holding(&["CREATE TABLE notes (body TEXT)".to_owned()]);
    let answer = store().with_database(&database.path(), "fallback", |connection| {
        connection.execute("INSERT INTO notes (body) VALUES ('x')", [])?;
        Ok("wrote")
    });
    assert_eq!(answer, "fallback");
}

/// Goose writes to the log beside the database first.
#[test]
fn the_stamp_moves_with_a_write_to_the_log_alone() {
    let database = TestDatabase::holding(&[]);
    let connection = database.connect();
    connection
        .execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; CREATE TABLE notes (body TEXT); PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    let before = store().stamp(&database.path());
    let size = std::fs::metadata(database.path()).unwrap().len();
    assert_eq!(store().stamp(&database.path()), before);
    connection
        .execute("INSERT INTO notes (body) VALUES (?)", ["x".repeat(2000)])
        .unwrap();
    assert_eq!(std::fs::metadata(database.path()).unwrap().len(), size);
    assert!(before.is_some());
    assert_ne!(store().stamp(&database.path()), before);
}

#[test]
fn reads_an_export() {
    for case in load("goose-export") {
        let answer = parse_goose_export(&case.argument::<String>(0)).map(|export| {
            let window = window(&case, 2);
            let rows = export
                .rows
                .iter()
                .map(|row| json!([row.id, row.role, row.created_timestamp]));
            json!({
                "rows": rows.collect::<Vec<_>>(),
                "model": export.model,
                "usage": export.usage,
                "entries": export.entries(case.argument(1)),
                "counts": export.tool_counts(window),
                "tokens": export.tool_result_tokens(window),
            })
        });
        case.assert_returns(&answer);
    }
}

#[test]
fn reads_the_program_status() {
    for case in load("goose-program-status") {
        let mut parser = goose_program_status_parser();
        let chunks: Vec<String> = case.argument(0);
        let events = chunks
            .iter()
            .map(|chunk| json!(parser.parse_telemetry(chunk, Number::new(NOW))));
        case.assert_returns(&events.collect::<Vec<_>>());
    }
}

/// The part of the shared cleanup these inputs reach.
struct Cleanup;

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

#[test]
fn cleans_a_terminal() {
    for case in load("goose-cleanup") {
        case.assert_returns(&clean_goose_transcript(&case.argument::<String>(0), &Cleanup));
    }
}

#[test]
fn reads_a_version() {
    for case in load("goose-version") {
        case.assert_returns(&parse_goose_version(&case.argument::<String>(0)));
    }
}

fn uuids(entries: &[TranscriptEntry]) -> Vec<String> {
    let uuid = |entry| json!(entry)["uuid"].as_str().unwrap().to_owned();
    entries.iter().map(uuid).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn pages_join_to_the_whole_conversation(
        lengths in prop::collection::vec(0_usize..60, 1..12),
        max_bytes in 1_u64..300,
    ) {
        let mut sql = vec![
            "CREATE TABLE sessions (id TEXT, name TEXT)".to_owned(),
            "CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content_json TEXT, created_timestamp INTEGER)".to_owned(),
            "INSERT INTO sessions VALUES ('s', 'n')".to_owned(),
        ];
        sql.extend(lengths.iter().map(|length| {
            let text = "é".repeat(*length);
            format!("INSERT INTO messages (session_id, role, content_json, created_timestamp) VALUES ('s', 'user', '[{{\"type\":\"text\",\"text\":\"m{text}\"}}]', 1)")
        }));
        let database = TestDatabase::holding(&sql);
        let whole = uuids(&store().tail(&database.path(), "n", u64::MAX).entries);
        prop_assert_eq!(whole.len(), lengths.len());
        for (direction, first) in [(TranscriptPageDirection::Before, "g:end"), (TranscriptPageDirection::After, "g:1")] {
            let mut cursor = first.to_owned();
            let mut joined = Vec::new();
            loop {
                let asked = TranscriptPageReadRequest {
                    direction,
                    cursor: Some(cursor),
                    position: None,
                    until_position: None,
                    max_bytes,
                    source_token: None,
                    probe: false,
                };
                let TranscriptPageRead::Page(page) = store().page(&database.path(), "n", &asked) else {
                    panic!("no page");
                };
                if direction == TranscriptPageDirection::Before {
                    joined.splice(0..0, uuids(&page.entries));
                    cursor = page.start_cursor;
                } else {
                    joined.extend(uuids(&page.entries));
                    cursor = page.end_cursor;
                }
                if joined.len() >= lengths.len() || page.entries.is_empty() {
                    break;
                }
            }
            prop_assert_eq!(&joined, &whole);
        }
    }
}
