//! What opens, what is refused, and that a refusal changes nothing.

use crate::common;

use std::cell::Cell;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::thread;
use std::time::Duration;

use common::{DataFolder, FixedStamps, KINDS, object_names, objects, plain, query, rows};
use kangentic_database::{
    DatabaseError, DatabaseKind, OpenStage, Stamps, SystemStamps, attach_project, open_global,
    open_project, project_database_path, project_in_memory, set_wal_auto_checkpoint,
};
use kangentic_run_guard::RunGuard;
use rusqlite::Connection;

/// A database of the crate's own making, changed by `sql` without the crate, and closed.
fn changed(kind: DatabaseKind, sql: &str) -> DataFolder {
    let data = DataFolder::new();
    drop(data.open(kind, &FixedStamps::default()).unwrap());
    plain(&data.file(kind)).execute_batch(sql).unwrap();
    data
}

/// The SQL that writes `from` as `to` in the stored statement of the table `name`.
fn restated(name: &str, from: &str, to: &str) -> String {
    let quoted = |text: &str| text.replace('\'', "''");
    format!(
        "PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET sql = replace(sql, '{}', '{}') WHERE name = '{name}'",
        quoted(from),
        quoted(to)
    )
}

/// Open it, expect a refusal that names `reason`, and expect every file as it was.
fn assert_refused(data: &DataFolder, kind: DatabaseKind, reason: &str) {
    let before = data.files();
    let refused = data.open(kind, &FixedStamps::default()).unwrap_err();
    assert!(
        matches!(refused.error, DatabaseError::OtherTables { .. }),
        "{refused}"
    );
    assert_eq!(
        (refused.database, refused.stage),
        (kind, OpenStage::Migrate)
    );
    let text = refused.to_string();
    assert!(text.contains(reason), "{text}");
    assert!(
        text.contains(data.file(kind).file_name().unwrap().to_str().unwrap()),
        "{text}"
    );
    assert_eq!(refused.error.code(), None);
    let after = data.files();
    assert!(
        before == after,
        "a refusal for {reason:?} changed the files"
    );
}

#[test]
fn other_tables_are_refused_and_left_as_they_are() {
    for (kind, change, reason) in [
        (
            DatabaseKind::Global,
            "ALTER TABLE projects DROP COLUMN remote_path",
            "there is no column projects.remote_path",
        ),
        (
            DatabaseKind::Global,
            "DROP TABLE removed_agent_accounts",
            "there is no table removed_agent_accounts",
        ),
        (
            DatabaseKind::Global,
            "DROP INDEX idx_dev_ports_task; CREATE UNIQUE INDEX idx_dev_ports_task ON dev_ports(task_id)",
            "the index idx_dev_ports_task is another one",
        ),
        (
            DatabaseKind::Project,
            "ALTER TABLE sessions DROP COLUMN conversation_missing_at",
            "there is no column sessions.conversation_missing_at",
        ),
        (
            DatabaseKind::Project,
            "ALTER TABLE sessions DROP COLUMN queued_at; ALTER TABLE sessions ADD COLUMN queued_at INTEGER",
            "the column sessions.queued_at is INTEGER, not TEXT",
        ),
        (
            DatabaseKind::Project,
            "ALTER TABLE sessions RENAME COLUMN agent_session_id TO claude_session_id",
            "there is no column sessions.agent_session_id",
        ),
        (
            DatabaseKind::Project,
            "DROP TABLE task_issue_links",
            "there is no table task_issue_links",
        ),
        // What came after 0.74.0 may be missing. It may not be something else.
        (
            DatabaseKind::Project,
            "DROP TABLE boards; CREATE TABLE boards (id TEXT PRIMARY KEY, title TEXT)",
            "there is no column boards.is_home",
        ),
        (
            DatabaseKind::Project,
            "ALTER TABLE swimlanes DROP COLUMN board_id; ALTER TABLE swimlanes ADD COLUMN board_id INTEGER",
            "the column swimlanes.board_id is INTEGER, not TEXT",
        ),
        (
            DatabaseKind::Project,
            "DROP INDEX idx_tasks_display_id",
            "there is no index idx_tasks_display_id",
        ),
        (
            DatabaseKind::Project,
            "DROP TABLE handoffs; CREATE TABLE handoffs (id TEXT PRIMARY KEY, task_id TEXT NOT NULL, from_session_id TEXT, to_session_id TEXT, from_agent TEXT NOT NULL, to_agent TEXT NOT NULL, trigger TEXT NOT NULL, created_at TEXT NOT NULL, session_history_path TEXT)",
            "the table handoffs refers to other rows",
        ),
        (
            DatabaseKind::Project,
            "DROP TABLE remote_command_terminals; CREATE TABLE remote_command_terminals (session_id TEXT NOT NULL PRIMARY KEY, host_id TEXT NOT NULL, task_tag TEXT NOT NULL, slot TEXT NOT NULL, cwd TEXT NOT NULL, host_cwd TEXT NOT NULL, agent_name TEXT NOT NULL, agent_session_id TEXT, branch TEXT, permission_mode TEXT, used INTEGER NOT NULL, cols INTEGER, rows INTEGER)",
            "the table remote_command_terminals has other rules",
        ),
        (
            DatabaseKind::Project,
            "DROP TRIGGER trg_memory_chunks_fts_ai; CREATE TRIGGER trg_memory_chunks_fts_ai AFTER INSERT ON memory_chunks BEGIN DELETE FROM memory_meta; END",
            "the trigger trg_memory_chunks_fts_ai is another one",
        ),
        (
            DatabaseKind::Project,
            "DELETE FROM schema_meta WHERE key = 'task_filters_two_lists_at'",
            "its rows were never changed for task_filters_two_lists_at",
        ),
    ] {
        assert_refused(&changed(kind, change), kind, reason);
    }
}

/// What no missing column shows: a rule of a column, of a foreign key or of the whole table.
#[test]
fn a_table_with_another_rule_is_refused() {
    let queued_at = |column: &str| {
        format!(
            "ALTER TABLE sessions DROP COLUMN queued_at; ALTER TABLE sessions ADD COLUMN queued_at {column}"
        )
    };
    for (kind, change, reason) in [
        (
            DatabaseKind::Project,
            queued_at("TEXT NOT NULL DEFAULT ''"),
            "the column sessions.queued_at is TEXT NOT NULL DEFAULT '', not TEXT",
        ),
        (
            DatabaseKind::Project,
            queued_at("TEXT DEFAULT 'x'"),
            "the column sessions.queued_at is TEXT DEFAULT 'x', not TEXT",
        ),
        (
            DatabaseKind::Project,
            queued_at("TEXT GENERATED ALWAYS AS (NULL) VIRTUAL"),
            "the column sessions.queued_at is TEXT HIDDEN, not TEXT",
        ),
        (
            DatabaseKind::Project,
            restated(
                "memory_doc_sums",
                "PRIMARY KEY (corpus, doc_id)",
                "PRIMARY KEY (doc_id, corpus)",
            ),
            "the column memory_doc_sums.corpus is TEXT NOT NULL KEY 2, not TEXT NOT NULL KEY 1",
        ),
        (
            DatabaseKind::Project,
            restated("handoffs", "ON DELETE CASCADE", ""),
            "the table handoffs refers to other rows",
        ),
        (
            DatabaseKind::Project,
            restated("session_activity_intervals", "AUTOINCREMENT", ""),
            "the table session_activity_intervals has other rules",
        ),
        (
            DatabaseKind::Global,
            restated(
                "agent_accounts",
                "CHECK (kind IN ('default', 'folder', 'key-file'))",
                "",
            ),
            "the table agent_accounts has other rules",
        ),
        (
            DatabaseKind::Project,
            restated(
                "memory_chunks_fts",
                "unicode61 remove_diacritics 2",
                "porter",
            ),
            "the table memory_chunks_fts is another one",
        ),
        // 0.74.0 drops this one, which only an older version leaves. No handoff could be added with it.
        (
            DatabaseKind::Project,
            restated(
                "handoffs",
                "created_at TEXT NOT NULL",
                "created_at TEXT NOT NULL, packet_json TEXT NOT NULL",
            ),
            "the column handoffs.packet_json is unknown and needs a value",
        ),
    ] {
        assert_refused(&changed(kind, &change), kind, reason);
    }
}

/// 0.74.0 makes these together with their table and never again.
#[test]
fn a_file_without_an_index_made_only_once_is_refused() {
    for name in [
        "idx_task_attachments_task_id",
        "idx_backlog_position",
        "idx_backlog_external",
        "idx_backlog_attachments_task_id",
    ] {
        assert_refused(
            &changed(DatabaseKind::Project, &format!("DROP INDEX {name}")),
            DatabaseKind::Project,
            &format!("there is no index {name}"),
        );
    }
    assert_refused(
        &changed(
            DatabaseKind::Project,
            "DROP INDEX idx_tasks_display_id; CREATE INDEX other ON tasks(display_id)",
        ),
        DatabaseKind::Project,
        "there is no index idx_tasks_display_id",
    );
}

#[test]
fn a_database_of_another_program_is_refused_before_its_journal_changes() {
    for kind in KINDS {
        let data = DataFolder::new();
        let connection = Connection::open(data.file(kind)).unwrap();
        connection
            .execute_batch("CREATE TABLE notes (text TEXT); INSERT INTO notes VALUES ('mine')")
            .unwrap();
        drop(connection);
        assert_refused(&data, kind, "there is no table");
        let journal: String = plain(&data.file(kind))
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(journal, "delete");
    }
}

/// A crash leaves writes in the log. Closing a refused file would copy them into it.
#[test]
fn a_refused_file_keeps_the_log_a_crash_left() {
    let made = changed(DatabaseKind::Project, "DROP TABLE task_issue_links");
    let running = plain(&made.file(DatabaseKind::Project));
    running
        .execute_batch("INSERT INTO project_meta VALUES ('later', '1')")
        .unwrap();

    let data = DataFolder::new();
    let file = data.file(DatabaseKind::Project);
    let log = file.with_file_name("board.db-wal");
    fs::copy(made.file(DatabaseKind::Project), &file).unwrap();
    fs::copy(
        made.file(DatabaseKind::Project)
            .with_file_name("board.db-wal"),
        &log,
    )
    .unwrap();
    drop(running);

    let before = (fs::read(&file).unwrap(), fs::read(&log).unwrap());
    assert!(!before.1.is_empty());
    let refused = data
        .open(DatabaseKind::Project, &FixedStamps::default())
        .unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("there is no table task_issue_links"),
        "{refused}"
    );
    assert!(before == (fs::read(&file).unwrap(), fs::read(&log).unwrap()));
}

#[test]
fn a_file_that_is_no_database_is_an_error_and_left_as_it_is() {
    for kind in KINDS {
        let data = DataFolder::new();
        fs::write(
            data.file(kind),
            "not a database, only a long enough line of text".repeat(40),
        )
        .unwrap();
        let before = data.files();
        let failed = data.open(kind, &FixedStamps::default()).unwrap_err();
        assert_eq!(failed.stage, OpenStage::Pragma);
        assert_eq!(failed.error.code().as_deref(), Some("SQLITE_NOTADB"));
        assert_eq!(failed.to_string(), "file is not a database");
        assert!(before == data.files());
    }
}

#[test]
fn an_empty_file_becomes_a_new_database() {
    for kind in KINDS {
        let data = DataFolder::new();
        fs::write(data.file(kind), "").unwrap();
        let connection = data.open(kind, &FixedStamps::default()).unwrap();
        assert!(object_names(&connection).len() > 10);
    }
}

#[test]
fn opening_a_current_database_twice_changes_no_row_and_no_table() {
    for kind in KINDS {
        let data = DataFolder::new();
        let stamps = FixedStamps::default();
        let connection = data.open(kind, &stamps).unwrap();
        let made = (objects(&connection), rows(&connection));
        drop(connection);
        let bytes = fs::read(data.file(kind)).unwrap();
        for _ in 0..2 {
            let connection = data.open(kind, &stamps).unwrap();
            assert_eq!((objects(&connection), rows(&connection)), made);
        }
        assert!(bytes == fs::read(data.file(kind)).unwrap());
    }
}

#[test]
fn a_board_of_ten_thousand_tasks_opens_with_all_of_them() {
    let data = changed(
        DatabaseKind::Project,
        "WITH RECURSIVE numbers(number) AS
           (SELECT 1 UNION ALL SELECT number + 1 FROM numbers WHERE number < 10000)
         INSERT INTO tasks (id, title, description, swimlane_id, position, display_id, created_at, updated_at)
           SELECT 'task-' || number, 'Aufgabe \u{fc}ber ' || number, 'one' || char(10) || 'two',
                  (SELECT id FROM swimlanes LIMIT 1), number, number, 't', 't'
             FROM numbers",
    );
    let tasks = |connection: &Connection| query(connection, "SELECT * FROM tasks ORDER BY rowid");
    let before = tasks(&plain(&data.file(DatabaseKind::Project)));
    assert_eq!(before.as_array().unwrap().len(), 10_000);
    let connection = data
        .open(DatabaseKind::Project, &FixedStamps::default())
        .unwrap();
    // Not `assert_eq`, which would print all of them.
    assert!(tasks(&connection) == before, "a task changed or is gone");
}

/// A backup tool or a sync folder can leave the file read-only. That is no reason to begin an empty board.
#[test]
fn a_file_that_may_only_be_read_is_an_error_and_stays_as_it_is() {
    let data = changed(
        DatabaseKind::Project,
        "INSERT INTO project_meta VALUES ('mine', '1')",
    );
    let file = data.file(DatabaseKind::Project);
    let before = fs::read(&file).unwrap();
    let allowed = fs::metadata(&file).unwrap().permissions();
    let mut read_only = allowed.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&file, read_only).unwrap();
    // The administrator of a container may write it all the same.
    let may_write = fs::OpenOptions::new().write(true).open(&file).is_ok();
    let opened = data.open(DatabaseKind::Project, &FixedStamps::default());
    let is_open = opened.is_ok();
    drop(opened);
    fs::set_permissions(&file, allowed).unwrap();
    assert_eq!(is_open, may_write);
    assert!(before == fs::read(&file).unwrap());
}

/// Two processes can meet on a file that has no table yet. The second finds the first one's tables.
#[test]
fn two_that_open_a_new_file_at_once_make_it_once() {
    let data = DataFolder::new();
    let lanes: Vec<i64> = thread::scope(|scope| {
        let openers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    // The switch to a write-ahead log does not always wait for a lock, in the app too.
                    let connection = (0..200)
                        .find_map(|_| match data.open(DatabaseKind::Project, &SystemStamps) {
                            Ok(connection) => Some(connection),
                            Err(failed)
                                if failed
                                    .error
                                    .code()
                                    .is_some_and(|code| code.starts_with("SQLITE_BUSY")) =>
                            {
                                thread::sleep(Duration::from_millis(5));
                                None
                            }
                            Err(failed) => panic!("{failed:?}"),
                        })
                        .unwrap();
                    connection
                        .query_row("SELECT COUNT(*) FROM swimlanes", [], |row| row.get(0))
                        .unwrap()
                })
            })
            .collect();
        openers
            .into_iter()
            .map(|opener| opener.join().unwrap())
            .collect()
    });
    assert_eq!(lanes, [7, 7, 7, 7]);
}

/// Time and ids that stop the program at the third id, as a crash would.
#[derive(Default)]
struct StopsAtTheThirdId {
    ids: Cell<u32>,
}

impl Stamps for StopsAtTheThirdId {
    fn now(&self) -> String {
        "2026-12-23T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        assert!(self.ids.get() < 3, "stopped on purpose");
        self.ids.get().to_string()
    }
}

#[test]
fn a_database_that_was_not_finished_is_left_empty() {
    let data = DataFolder::new();
    let stopped = catch_unwind(AssertUnwindSafe(|| {
        data.open(DatabaseKind::Project, &StopsAtTheThirdId::default())
    }));
    assert!(stopped.is_err());
    assert_eq!(
        object_names(&plain(&data.file(DatabaseKind::Project))),
        Vec::<String>::new()
    );
    let connection = data
        .open(DatabaseKind::Project, &FixedStamps::default())
        .unwrap();
    assert_eq!(rows(&connection)["swimlanes"].as_array().unwrap().len(), 7);
}

#[test]
fn a_repair_that_fails_undoes_the_ones_before_it() {
    let data = changed(
        DatabaseKind::Project,
        "UPDATE swimlanes SET permission_mode = 'manual' WHERE name = 'Planning';
         INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at)
           SELECT 'task-1', 'Sample', id, 0, 't', 't' FROM swimlanes WHERE name = 'Planning';
         INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, total_cost_usd)
           VALUES ('s-1', 'task-1', 'claude_agent', 'c', '/repo', 't', 1.5);
         CREATE TRIGGER no_usage BEFORE INSERT ON usage_history BEGIN SELECT RAISE(ABORT, 'no'); END",
    );
    let before = rows(&plain(&data.file(DatabaseKind::Project)));
    let failed = data
        .open(DatabaseKind::Project, &FixedStamps::default())
        .unwrap_err();
    assert_eq!(failed.stage, OpenStage::Migrate);
    assert_eq!(
        failed.error.code().as_deref(),
        Some("SQLITE_CONSTRAINT_TRIGGER")
    );
    assert_eq!(rows(&plain(&data.file(DatabaseKind::Project))), before);
}

#[test]
fn a_global_database_that_lacks_nothing_opens_beside_a_long_write() {
    let data = changed(DatabaseKind::Global, "");
    let writer = plain(&data.file(DatabaseKind::Global));
    writer
        .execute_batch("BEGIN IMMEDIATE; INSERT INTO global_config VALUES ('key', 'value')")
        .unwrap();
    let connection = data
        .open(DatabaseKind::Global, &FixedStamps::default())
        .unwrap();
    assert_eq!(rows(&connection)["global_config"], serde_json::json!([]));
}

#[test]
fn a_connection_keeps_the_safe_settings() {
    // A database in memory has no write-ahead log, and so keeps FULL.
    let in_memory = project_in_memory(&FixedStamps::default()).unwrap();
    let synchronous: i64 = in_memory
        .query_row("PRAGMA synchronous", [], |row| row.get(0))
        .unwrap();
    assert_eq!(synchronous, 2);

    let data = DataFolder::new();
    let connection = data
        .open(DatabaseKind::Global, &FixedStamps::default())
        .unwrap();
    let by_hand = connection.execute_batch(
        "PRAGMA writable_schema = ON; UPDATE sqlite_schema SET sql = sql WHERE name = 'projects'",
    );
    assert!(by_hand.is_err());
    let quoted = connection.execute_batch("CREATE INDEX odd ON projects(\"no such column\")");
    assert!(quoted.is_err());
}

#[test]
fn a_project_id_names_one_file_in_the_projects_folder() {
    let data = DataFolder::new();
    let expected = data.guard.data_dir().join("projects").join("0a-B_9.db");
    assert_eq!(
        project_database_path(&data.guard, "0a-B_9").unwrap(),
        expected
    );
    for id in [
        "",
        "..",
        "../index",
        "a/b",
        "a\\b",
        "C:board",
        "board:stream",
        "a.b",
        "caf\u{e9}",
    ] {
        let refused = open_project(&data.guard, id, None, &FixedStamps::default()).unwrap_err();
        assert!(
            matches!(refused.error, DatabaseError::ProjectId(_)),
            "{id}: {refused}"
        );
        assert_eq!(refused.stage, OpenStage::Open);
    }
    assert_eq!(data.files(), []);
}

#[test]
fn a_second_process_opens_only_a_file_that_is_there() {
    let data = DataFolder::new();
    let failed = attach_project(&data.guard, "board", None).unwrap_err();
    assert_eq!(failed.error.code().as_deref(), Some("SQLITE_CANTOPEN"));
    assert_eq!(failed.to_string(), "unable to open database file");
    assert_eq!(data.files(), []);

    let first = data
        .open(DatabaseKind::Project, &FixedStamps::default())
        .unwrap();
    let second = attach_project(&data.guard, "board", Some(0)).unwrap();
    let pages = |connection: &Connection| -> i64 {
        connection
            .query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!((pages(&first), pages(&second)), (1000, 0));
    set_wal_auto_checkpoint(&first, Some(0));
    set_wal_auto_checkpoint(&second, None);
    assert_eq!((pages(&first), pages(&second)), (0, 1000));
    assert_eq!(rows(&first), rows(&second));
    drop((first, second));

    let paced = open_project(&data.guard, "board", Some(0), &FixedStamps::default()).unwrap();
    assert_eq!(pages(&paced), 0);
}

#[test]
fn a_second_process_repairs_nothing() {
    let data = changed(DatabaseKind::Project, "DROP INDEX idx_sessions_status");
    let has_index = |connection: &Connection| {
        object_names(connection).contains(&"index idx_sessions_status".to_owned())
    };
    assert!(!has_index(
        &attach_project(&data.guard, "board", None).unwrap()
    ));
    assert!(has_index(
        &data
            .open(DatabaseKind::Project, &FixedStamps::default())
            .unwrap()
    ));
}

#[test]
fn a_file_in_place_of_the_projects_folder_is_an_error() {
    let data = DataFolder::new();
    let projects = data.path().join("projects");
    fs::remove_dir(&projects).unwrap();
    fs::write(&projects, "").unwrap();
    for kind in KINDS {
        let failed = data.open(kind, &FixedStamps::default()).unwrap_err();
        assert!(
            matches!(failed.error, DatabaseError::Folder { .. }),
            "{failed}"
        );
        assert_eq!(failed.stage, OpenStage::Open);
    }
}

#[cfg(windows)]
fn link_folder(target: &Path, link: &Path) {
    junction::create(target, link).unwrap();
}

#[cfg(unix)]
fn link_folder(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// The projects folder could be a link that leads out of the data folder, to the daily app's.
#[test]
fn a_link_in_place_of_the_projects_folder_is_not_followed() {
    let elsewhere = DataFolder::new();
    drop(
        elsewhere
            .open(DatabaseKind::Project, &FixedStamps::default())
            .unwrap(),
    );
    let before = elsewhere.files();

    let data = DataFolder::new();
    let projects = data.path().join("projects");
    fs::remove_dir(&projects).unwrap();
    link_folder(&elsewhere.path().join("projects"), &projects);
    for refused in [
        data.open(DatabaseKind::Project, &FixedStamps::default())
            .unwrap_err(),
        data.open(DatabaseKind::Global, &FixedStamps::default())
            .unwrap_err(),
        attach_project(&data.guard, "board", None).unwrap_err(),
    ] {
        assert!(
            matches!(refused.error, DatabaseError::Link { .. }),
            "{refused}"
        );
        assert_eq!(refused.stage, OpenStage::Open);
    }
    assert!(before == elsewhere.files());
}

/// The data folder can become a link after the guard looked at it.
#[test]
fn a_link_in_place_of_the_data_folder_is_not_followed() {
    let elsewhere = DataFolder::new();
    let before = elsewhere.files();
    let folder = tempfile::tempdir().unwrap();
    let data_dir = folder.path().join("data");
    fs::create_dir(&data_dir).unwrap();
    let guard = RunGuard::new(&data_dir).unwrap();
    fs::remove_dir(&data_dir).unwrap();
    link_folder(elsewhere.path(), &data_dir);
    for refused in [
        open_global(&guard, &FixedStamps::default()).unwrap_err(),
        open_project(&guard, "board", None, &FixedStamps::default()).unwrap_err(),
        attach_project(&guard, "board", None).unwrap_err(),
    ] {
        assert!(
            matches!(refused.error, DatabaseError::Link { .. }),
            "{refused}"
        );
    }
    assert!(before == elsewhere.files());
}

/// Windows lets only an administrator link a file, but anyone can put a link to a folder there.
#[cfg(windows)]
#[test]
fn a_link_in_place_of_a_database_is_refused() {
    let elsewhere = tempfile::tempdir().unwrap();
    let data = DataFolder::new();
    for kind in KINDS {
        link_folder(elsewhere.path(), &data.file(kind));
        let refused = data.open(kind, &FixedStamps::default()).unwrap_err();
        assert!(
            matches!(refused.error, DatabaseError::Link { .. }),
            "{refused}"
        );
        assert_eq!(refused.stage, OpenStage::Open);
    }
    let refused = attach_project(&data.guard, "board", None).unwrap_err();
    assert!(
        matches!(refused.error, DatabaseError::Link { .. }),
        "{refused}"
    );
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_a_database_is_not_followed() {
    let elsewhere = tempfile::tempdir().unwrap();
    let data = DataFolder::new();
    let target = elsewhere.path().join("index.db");
    fs::write(&target, "").unwrap();
    link_folder(&target, &data.file(DatabaseKind::Global));
    let refused = data
        .open(DatabaseKind::Global, &FixedStamps::default())
        .unwrap_err();
    assert!(
        matches!(refused.error, DatabaseError::Link { .. }),
        "{refused}"
    );
    assert_eq!(fs::read(&target).unwrap(), b"");
}

const DESIGN_USAGE: &str = "INSERT INTO design_agent_usage
   (session_id, task_id, conversation_id, agent, session_started_at, recorded_at, cumulative_cost_usd,
    context_input_tokens, context_output_tokens, tool_call_count, compaction_count)
   VALUES ('d-1', 'task-1', 'talk', 'claude', 't', 't', 1.5, 1, 2, 3, 4)";

/// Each repair writes the user's board. One that fails stops the start and leaves the board as it was.
#[test]
fn a_repair_that_cannot_write_leaves_the_board_as_it_was() {
    let refuses = |at: &str, how: &str| {
        format!("CREATE TRIGGER refuses BEFORE {at} BEGIN SELECT RAISE({how}, 'no'); END")
    };
    for board in [
        // A move from one column, which becomes a move from any column.
        format!(
            "INSERT INTO actions (id, name, type, config_json, created_at)
               VALUES ('a-1', 'A', 'kill_session', '{{}}', 't');
             INSERT INTO swimlane_transitions
               SELECT 't-1', id, id, 'a-1', 0 FROM swimlanes WHERE name = 'Planning';
             {}",
            refuses("INSERT ON swimlane_transitions", "ABORT")
        ),
        // The same, when the old move stays where it is.
        format!(
            "INSERT INTO actions (id, name, type, config_json, created_at)
               VALUES ('a-1', 'A', 'kill_session', '{{}}', 't');
             INSERT INTO swimlane_transitions
               SELECT 't-1', id, id, 'a-1', 0 FROM swimlanes WHERE name = 'Planning';
             {}",
            refuses("DELETE ON swimlane_transitions", "ABORT")
        ),
        // The first usage, taken from the sessions that had a cost.
        format!(
            "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at)
               SELECT 'task-1', 'One', id, 0, 't', 't' FROM swimlanes WHERE name = 'Planning';
             INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, total_cost_usd)
               VALUES ('s-1', 'task-1', 'claude_agent', 'c', '/repo', 't', 1.5);
             {}",
            refuses("INSERT ON usage_history", "ABORT")
        ),
        // The usage of a Design agent that is not there yet, and the share of each session worked out again.
        format!("{DESIGN_USAGE}; {}", refuses("INSERT ON usage_history", "ABORT")),
        format!("{DESIGN_USAGE}; {}", refuses("UPDATE ON usage_history", "ABORT")),
        // An error that ends the whole transaction is not one row to skip.
        format!(
            "INSERT INTO actions (id, name, type, config_json, created_at)
               VALUES ('a-1', 'A', 'spawn_agent', '{{\"permissionMode\":\"plan\"}}', 't');
             {}",
            refuses("UPDATE ON actions", "ROLLBACK")
        ),
        // A board with no column gets the usual ones, all of them with their settings or none.
        format!(
            "DELETE FROM swimlanes; {}",
            refuses("INSERT ON swimlanes", "ABORT")
        ),
        format!(
            "DELETE FROM swimlanes; {}",
            refuses("UPDATE ON swimlanes", "ABORT")
        ),
        // No home board, and a column that is on none.
        format!(
            "DELETE FROM boards; {}",
            refuses("INSERT ON boards", "ABORT")
        ),
        format!(
            "UPDATE swimlanes SET board_id = NULL; {}",
            refuses("UPDATE ON swimlanes", "ABORT")
        ),
    ] {
        let data = changed(DatabaseKind::Project, &board);
        let before = rows(&plain(&data.file(DatabaseKind::Project)));
        let failed = data
            .open(DatabaseKind::Project, &FixedStamps::default())
            .unwrap_err();
        assert_eq!(failed.stage, OpenStage::Migrate, "{board}");
        assert_eq!(
            rows(&plain(&data.file(DatabaseKind::Project))),
            before,
            "{board}"
        );
    }
}
