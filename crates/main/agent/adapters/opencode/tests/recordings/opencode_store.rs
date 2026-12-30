//! What is read from OpenCode's database, and what a project's move writes there.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_opencode::opencode::*;
use kangentic_agent_opencode::store::StoreAccess;
use kangentic_port_fixtures::Case;
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fake_disk::FakeDisk;
use crate::load;
use crate::support::{PageRequest, TestDatabase, page_answer, store_access, window};

/// 2026-12-24T03:00:00.000Z
const SPAWNED_AT: i64 = 1_798_081_200_000;

fn store() -> OpenCodeStore {
    OpenCodeStore::new(store_access(), Platform::Linux)
}

/// Every case of a recording whose first two arguments are the database's statements and a session.
fn sessions(name: &str) -> impl Iterator<Item = (Case, TestDatabase, String)> {
    load(name).into_iter().map(|case| {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        let session = case.argument(1);
        (case, database, session)
    })
}

#[test]
fn picks_the_tables_with_the_newest_message() {
    for (case, database, session) in sessions("opencode-store-kinds") {
        let kind = open_code_message_store(&database.connect(), &session).ok();
        case.assert_returns(&kind.map(|kind| match kind {
            OpenCodeMessageStore::V1 => "v1",
            OpenCodeMessageStore::V2 => "v2",
        }));
    }
}

#[test]
fn reads_the_end_of_a_conversation() {
    for (case, database, session) in sessions("opencode-tail") {
        let tail = store().tail(&database.path(), &session, case.argument(2));
        case.assert_returns(
            &json!({ "entries": tail.entries, "totalPosition": tail.total_position }),
        );
    }
}

#[test]
fn reads_a_window() {
    for (case, database, session) in sessions("opencode-windows") {
        let spans: Vec<(u64, u64)> = case.argument(2);
        let answers = spans.into_iter().map(|(start, size)| {
            let read = store().window(&database.path(), &session, start, size);
            json!({
                "entries": read.entries,
                "nextByteOffset": read.next_byte_offset,
                "totalBytes": read.total_bytes,
                "firstByteOffset": read.first_byte_offset,
                "endByte": read.end_byte,
            })
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}

#[test]
fn reads_pages() {
    for (case, database, session) in sessions("opencode-pages") {
        let requests: Vec<PageRequest> = case.argument(2);
        let answers = requests
            .into_iter()
            .map(|asked| page_answer(store().page(&database.path(), &session, &asked.into())));
        case.assert_returns(&answers.collect::<Vec<_>>());
    }
}

#[test]
fn sums_the_tokens() {
    for (case, database, session) in sessions("opencode-usage") {
        case.assert_returns(&store().transcript_usage(&database.path(), &session));
    }
}

#[test]
fn counts_tool_calls() {
    for (case, database, session) in sessions("opencode-tool-counts") {
        let window = window(&case, 2);
        case.assert_returns(&(
            store().tool_counts(&database.path(), &session, window),
            store().tool_result_tokens(&database.path(), &session, window),
        ));
    }
}

#[test]
fn reads_what_subagents_used() {
    for (case, database, session) in sessions("opencode-subagents") {
        let path = database.path();
        let usage = store().subagent_usage(&path, &session);
        case.assert_returns(&json!([
            store().subagent_signature(&path, &session),
            {
                "directoryPresent": usage.directory_present,
                "complete": usage.complete,
                "turns": usage.turns,
                "spawnLinks": usage.spawn_links,
            },
            usage.source_path == path,
        ]));
    }
}

#[test]
fn answers_nothing_without_a_database() {
    let missing = tempfile::tempdir().unwrap().path().join("nope.db");
    let missing = missing.to_string_lossy();
    let window = Default::default();
    assert_eq!(store().tail(&missing, "x", 200), Default::default());
    assert_eq!(store().transcript_usage(&missing, "x"), None);
    assert_eq!(store().tool_counts(&missing, "x", window), None);
    assert_eq!(store().tool_result_tokens(&missing, "x", window), None);
    assert_eq!(store().subagent_signature(&missing, "x"), None);
    assert!(!store().subagent_usage(&missing, "x").complete);
    assert_eq!(store().session_row_presence(&missing, "x"), None);
    assert_eq!(store().locate(&missing, "x"), None);
    assert_eq!(store().credential_count(&missing), 0);
    let asked: PageRequest = serde_json::from_value(json!({ "maxBytes": 200 })).unwrap();
    assert_eq!(
        page_answer(store().page(&missing, "x", &asked.into())),
        json!({ "status": "unavailable", "reason": "file_missing" })
    );
}

#[test]
fn never_writes_to_opencodes_database() {
    let database = TestDatabase::holding(&["CREATE TABLE notes (body TEXT)".to_owned()]);
    let answer = store().with_database(&database.path(), "fallback", |connection| {
        connection.execute("INSERT INTO notes (body) VALUES ('x')", [])?;
        Ok("wrote")
    });
    assert_eq!(answer, "fallback");
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Capture {
    sql: Vec<String>,
    cwd: Option<String>,
    max_attempts: Option<u32>,
    stop_after: Option<u32>,
    #[serde(default)]
    later: Vec<(u64, String)>,
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_session_a_terminal_makes() {
    for case in load("opencode-capture") {
        let capture: Capture = case.argument(0);
        let database = TestDatabase::holding(&capture.sql);
        let started = tokio::time::Instant::now();
        let connection = database.connect();
        let writes = tokio::spawn(async move {
            for (at, sql) in capture.later {
                tokio::time::sleep_until(started + Duration::from_millis(at)).await;
                connection.execute_batch(&sql).unwrap();
            }
        });
        let asked = AtomicU32::new(0);
        let id = Arc::new(store()).capture_session_id(SessionIdCapture {
            spawned_at_ms: SPAWNED_AT,
            cwd: capture.cwd.unwrap_or_else(|| "/repo".to_owned()),
            store: OpenCodeSessionStore::open_code(database.path()),
            max_attempts: capture.max_attempts,
            agent_version: Arc::new(|| None),
            should_continue: Arc::new(move || {
                let asked = asked.fetch_add(1, Ordering::Relaxed) + 1;
                capture
                    .stop_after
                    .is_none_or(|stop_after| asked < stop_after)
            }),
        });
        let id = id.await;
        let waited = u64::try_from(started.elapsed().as_millis()).unwrap();
        writes.abort();
        // The database's file cannot go while a write holds it open.
        let _ = writes.await;
        case.assert_returns(&json!({ "id": id, "waited": waited }));
    }
}

#[test]
fn names_what_a_database_is_missing() {
    for case in load("opencode-schema") {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        let version: Option<String> = case.argument(1);
        let store = OpenCodeSessionStore {
            db_path: "/data/kilo/kilo.db".to_owned(),
            log_tag: "kilo",
            verified_against: "7.0",
        };
        let problems = open_code_schema_problems(
            &database.connect(),
            &|| version.clone(),
            &store,
            Platform::Linux,
        );
        case.assert_returns(&problems);
    }
}

#[test]
fn says_whether_the_cli_saved_a_session() {
    for case in load("opencode-evidence") {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        let claimed: HashSet<String> = case.argument(3);
        case.assert_returns(&store().store_evidence(
            &database.path(),
            &case.argument::<String>(1),
            case.argument(2),
            &claimed,
        ));
    }
}

/// Windows reads a folder's name in either case.
#[test]
fn finds_a_folder_as_the_disk_names_it() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().to_string_lossy().into_owned();
    let stored = std::fs::canonicalize(&folder).unwrap();
    let stored = stored.to_string_lossy().replace(r"\\?\", "");
    let database = TestDatabase::holding(&[]);
    let connection = database.connect();
    connection
        .execute_batch("CREATE TABLE session (id TEXT, directory TEXT, time_created INTEGER)")
        .unwrap();
    let insert = "INSERT INTO session VALUES ('own', ?, ?)";
    connection.execute(insert, (stored, SPAWNED_AT)).unwrap();
    let evidence = |platform: Platform, cwd: &str| {
        let store = OpenCodeStore::new(store_access(), platform);
        let evidence =
            store.store_evidence(&database.path(), cwd, Some(SPAWNED_AT), &HashSet::new());
        json!(evidence)
    };
    assert_eq!(evidence(Platform::current(), &folder), "present");
    assert_eq!(
        evidence(Platform::Windows, &folder.to_uppercase()),
        "present"
    );
}

/// A database with one session, which was made in this folder.
fn made_in(directory: &str) -> TestDatabase {
    TestDatabase::holding(&[
        "CREATE TABLE session (id TEXT, directory TEXT, time_created INTEGER)".to_owned(),
        format!("INSERT INTO session VALUES ('own', '{directory}', {SPAWNED_AT})"),
    ])
}

#[test]
fn finds_a_folder_that_was_stored_with_other_slashes() {
    let database = made_in("C:/Work/app");
    let store = OpenCodeStore::new(store_access(), Platform::Windows);
    let evidence = |cwd: &str| {
        let spawned_at = Some(SPAWNED_AT);
        json!(store.store_evidence(&database.path(), cwd, spawned_at, &HashSet::new()))
    };
    assert_eq!(evidence(r"C:\Work\app"), "present");
    assert_eq!(evidence(r"C:\Work\other"), "absent");
}

#[test]
fn finds_a_folder_that_a_link_leads_to() {
    let database = made_in("/real/app");
    let files = FakeDisk::default();
    files.put(&database.path(), "");
    files.put("/real/app/file", "");
    files.put_link("/work/app", "/real/app");
    let access = StoreAccess {
        files: Arc::new(files),
        ..store_access()
    };
    let store = OpenCodeStore::new(access, Platform::Linux);
    let evidence = |cwd: &str| {
        let spawned_at = Some(SPAWNED_AT);
        json!(store.store_evidence(&database.path(), cwd, spawned_at, &HashSet::new()))
    };
    assert_eq!(evidence("/work/app"), "present");
    assert_eq!(evidence("/work/other"), "absent");
}

#[test]
fn says_whether_a_session_is_there() {
    for (case, database, session) in sessions("opencode-presence") {
        let presence = store().session_row_presence(&database.path(), &session);
        let presence = presence.map(|presence| match presence {
            SessionRowPresence::Present => "present",
            SessionRowPresence::Absent => "absent",
        });
        let located = store().locate(&database.path(), &session);
        case.assert_returns(&(presence, located == Some(database.path())));
    }
}

#[test]
fn counts_the_saved_logins() {
    for case in load("opencode-credentials") {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        case.assert_returns(&store().credential_count(&database.path()));
    }
}

/// From `openCodeDataHome`'s own cases: only a path that names its drive or its server is taken.
#[test]
fn finds_opencodes_folder() {
    let home = |data_home: &str, platform: Platform, home: &str| {
        let environment =
            Environment::from_iter([("XDG_DATA_HOME".to_owned(), data_home.to_owned())]);
        open_code_data_home(&environment, platform, home)
    };
    let own = r"C:\Users\dev\.local\share";
    for (data_home, expected) in [
        (r"D:\data", r"D:\data"),
        ("D:/data", "D:/data"),
        (r"\\server\share", r"\\server\share"),
        ("/data", own),
        (r"\data", own),
        ("D:data", own),
        ("data", own),
        ("", own),
    ] {
        assert_eq!(
            home(data_home, Platform::Windows, r"C:\Users\dev"),
            expected
        );
    }
    for (data_home, expected) in [
        ("/data", "/data"),
        ("data", "/home/dev/.local/share"),
        ("", "/home/dev/.local/share"),
    ] {
        assert_eq!(home(data_home, Platform::Linux, "/home/dev"), expected);
    }
    assert_eq!(
        open_code_db_path(&Environment::default(), Platform::Linux, "/home/dev"),
        "/home/dev/.local/share/opencode/opencode.db"
    );
}

fn rows_of(database: &Connection, table: &str) -> Vec<Vec<Value>> {
    let mut statement = database
        .prepare(&format!("SELECT * FROM {table} ORDER BY id"))
        .unwrap();
    let columns = statement.column_count();
    let rows = statement.query_map([], |row| {
        let cells = (0..columns).map(|column| {
            Ok(match row.get_ref(column)? {
                ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                ValueRef::Integer(number) => json!(number),
                _ => Value::Null,
            })
        });
        cells.collect()
    });
    rows.unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

#[test]
fn a_projects_move_takes_its_paths_along() {
    let platforms = [
        ("opencode-relocation-linux", Platform::Linux),
        ("opencode-relocation-win32", Platform::Windows),
    ];
    for (name, platform) in platforms {
        for case in load(name) {
            let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
            let (old, new): (String, String) = (case.argument(1), case.argument(2));
            migrate_open_code_project_data(&store_access(), platform, &old, &new, &database.path());
            let connection = database.connect();
            let tables = [
                "session",
                "session_v2",
                "project",
                "project_directory",
                "worktree",
                "unrelated",
            ];
            let tables = tables.iter().filter(|table| {
                let sql = "SELECT 1 FROM sqlite_master WHERE name = ?";
                connection.prepare(sql).unwrap().exists([table]).unwrap()
            });
            let rows: Vec<Value> = tables
                .map(|table| json!([table, rows_of(&connection, table)]))
                .collect();
            case.assert_returns(&rows);
        }
    }
}

#[test]
fn a_move_without_a_database_does_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("nope.db");
    migrate_open_code_project_data(
        &store_access(),
        Platform::Linux,
        "/old",
        "/new",
        &missing.to_string_lossy(),
    );
    assert!(!missing.exists());
}

/// The file is found, and SQLite cannot open it.
#[test]
fn does_not_know_about_a_session_of_a_database_it_cannot_open() {
    let database = "/missing/opencode.db";
    let files = FakeDisk::default();
    files.put(database, "");
    let access = StoreAccess {
        files: Arc::new(files),
        ..store_access()
    };
    let store = OpenCodeStore::new(access, Platform::Linux);
    let evidence = store.store_evidence(database, "/repo", Some(SPAWNED_AT), &HashSet::new());
    assert_eq!(json!(evidence), "unknown");
}

/// A table of a later OpenCode that no longer says what kind a message is.
#[test]
fn says_that_a_page_of_a_changed_table_cannot_be_read() {
    let database = TestDatabase::holding(&[
        "CREATE TABLE session_message (id TEXT, session_id TEXT, seq INTEGER, time_created INTEGER, data TEXT)".to_owned(),
        "INSERT INTO session_message VALUES ('m1', 'own', 1, 5, '{}')".to_owned(),
    ]);
    let asked: PageRequest = serde_json::from_value(json!({ "maxBytes": 200 })).unwrap();
    let page = page_answer(store().page(&database.path(), "own", &asked.into()));
    assert_eq!(
        page,
        json!({ "status": "unavailable", "reason": "read_failed" })
    );
}
