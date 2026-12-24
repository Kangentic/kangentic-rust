//! What opens, what is refused, and that a refusal changes nothing.
#![expect(clippy::unwrap_used, reason = "a helper of a test fails it by panicking")]

mod common;

use std::fs;
use std::path::Path;

use common::{DataFolder, FixedStamps, object_names, objects, plain, rows};
use kangentic_database::{
    DatabaseError, DatabaseKind, OpenStage, attach_project, open_project, project_database_path,
    set_wal_auto_checkpoint,
};
use rusqlite::Connection;

const KINDS: [DatabaseKind; 2] = [DatabaseKind::Global, DatabaseKind::Project];

/// A database of the crate's own making, changed by `sql` without the crate, and closed.
fn changed(kind: DatabaseKind, sql: &str) -> DataFolder {
    let data = DataFolder::new();
    drop(data.open(kind, &FixedStamps::default()).unwrap());
    plain(&data.file(kind)).execute_batch(sql).unwrap();
    data
}

/// Open it, expect a refusal that names `reason`, and expect every file as it was.
fn assert_refused(data: &DataFolder, kind: DatabaseKind, reason: &str) {
    let before = data.files();
    let refused = data.open(kind, &FixedStamps::default()).unwrap_err();
    assert!(
        matches!(refused.error, DatabaseError::OtherTables { .. }),
        "{refused}"
    );
    assert_eq!((refused.database, refused.stage), (kind, OpenStage::Migrate));
    let text = refused.to_string();
    assert!(text.contains(reason), "{text}");
    assert!(
        text.contains(data.file(kind).file_name().unwrap().to_str().unwrap()),
        "{text}"
    );
    assert_eq!(refused.error.code(), None);
    let after = data.files();
    assert!(before == after, "a refusal for {reason:?} changed the files");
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
        made.file(DatabaseKind::Project).with_file_name("board.db-wal"),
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
        refused.to_string().contains("there is no table task_issue_links"),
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

/// Two processes can meet on a file that has no table yet. The second finds the first one's tables.
#[test]
fn two_that_open_a_new_file_at_once_make_it_once() {
    let data = DataFolder::new();
    let lanes: Vec<i64> = std::thread::scope(|scope| {
        let openers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    // The switch to a write-ahead log does not always wait for a lock, in the app too.
                    let connection = (0..200)
                        .find_map(|_| {
                            match data.open(DatabaseKind::Project, &kangentic_database::SystemStamps) {
                                Ok(connection) => Some(connection),
                                Err(failed)
                                    if failed
                                        .error
                                        .code()
                                        .is_some_and(|code| code.starts_with("SQLITE_BUSY")) =>
                                {
                                    std::thread::sleep(std::time::Duration::from_millis(5));
                                    None
                                }
                                Err(failed) => panic!("{failed:?}"),
                            }
                        })
                        .unwrap();
                    connection
                        .query_row("SELECT COUNT(*) FROM swimlanes", [], |row| row.get(0))
                        .unwrap()
                })
            })
            .collect();
        openers.into_iter().map(|opener| opener.join().unwrap()).collect()
    });
    assert_eq!(lanes, [7, 7, 7, 7]);
}

#[test]
fn a_project_id_names_one_file_in_the_projects_folder() {
    let data = DataFolder::new();
    let expected = data.guard.data_dir().join("projects").join("0a-B_9.db");
    assert_eq!(project_database_path(&data.guard, "0a-B_9").unwrap(), expected);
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

    let first = data.open(DatabaseKind::Project, &FixedStamps::default()).unwrap();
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
        assert!(matches!(refused.error, DatabaseError::Link { .. }), "{refused}");
        assert_eq!(refused.stage, OpenStage::Open);
    }
    assert!(before == elsewhere.files());
}

/// Windows lets only an administrator link a file, so this runs elsewhere.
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
    assert!(matches!(refused.error, DatabaseError::Link { .. }), "{refused}");
    assert_eq!(fs::read(&target).unwrap(), b"");
}
