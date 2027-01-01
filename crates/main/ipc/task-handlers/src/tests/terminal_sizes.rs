//! The size of a terminal meets a database that another program holds, which is a real one in a file here.
//! The cases are those of `session-pty-grid-persistence.test.ts` at 62d359c82.

use std::error::Error;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use kangentic_automations::ChokepointReports;
use kangentic_automations::app::ErrorFacts;
use kangentic_database::sqlite_code;
use kangentic_db_repositories::TerminalGrid;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::PtyResizeOrigin;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases};
use rusqlite::Connection;
use serde_json::json;

use super::bench::{Bench, hold};
use super::world::FakeApp;
use crate::sessions::session_grid_persistence::{
    BUSY_RETRY, RETRY_LOCK_WAIT, TerminalGridParts, TerminalGrids,
};

/// How long the first try waits, so that it gives up soon. It is not the wait of the second one.
const FIRST_WAIT: u32 = 40;

const OLD: (i64, i64) = (190, 50);
const NEW: (i64, i64) = (210, 48);

struct OneFile(Rc<Connection>);

impl Databases for OneFile {
    fn get(&self, _: &str) -> Result<Database, WorkflowError> {
        unreachable!()
    }

    fn existing(&self, _: &str) -> Result<Option<Database>, WorkflowError> {
        unreachable!()
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        assert_eq!(project_id, "p");
        Some(hold(&self.0))
    }

    fn peek(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
}

/// An error of the database with its code, as the app reads it.
struct DatabaseFacts;

impl ErrorFacts for DatabaseFacts {
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
        let mut cause = Some(error);
        let code = loop {
            let Some(error) = cause else { break None };
            if let Some(code) = error.downcast_ref().and_then(sqlite_code) {
                break Some(code);
            }
            cause = error.source();
        };
        let error = CaughtError {
            name: Some("SqliteError".to_owned()),
            code: code.map(|code| serde_json::from_value(json!(code)).unwrap()),
            message: error.to_string(),
            ..CaughtError::default()
        };
        Caught::new(
            Facts {
                error,
                ..Facts::default()
            },
            None,
        )
    }
}

#[derive(Default)]
struct Sent(Mutex<Vec<ReportDetails>>);

impl ErrorReports for Sent {
    fn report_handled_error(&self, _: &Caught, details: ReportDetails) -> bool {
        self.0.lock().unwrap().push(details);
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct Rig {
    bench: Rc<Bench>,
    fake: Rc<FakeApp>,
    grids: TerminalGrids,
    database: Rc<Connection>,
    /// Another program with the same file.
    other: Connection,
    sent: Arc<Sent>,
    _folder: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        let bench = Bench::new();
        let world = json!({ "answers": { "project-of": "p" } });
        let fake = FakeApp::new(&bench, serde_json::from_value(world).unwrap());
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("project.db");
        let database = Rc::new(Connection::open(&file).unwrap());
        database
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE sessions (id TEXT PRIMARY KEY, last_pty_cols INTEGER, last_pty_rows INTEGER);
                 INSERT INTO sessions (id) VALUES ('s');",
            )
            .unwrap();
        let sent = Arc::new(Sent::default());
        let mut repos = fake.repos();
        repos.databases = Rc::new(OneFile(database.clone()));
        let grids = TerminalGrids::new(TerminalGridParts {
            app: fake.clone(),
            sessions: fake.clone(),
            repos,
            record_command_terminal: Rc::new(|_, _| unreachable!()),
            reports: Rc::new(ChokepointReports::new(sent.clone(), Rc::new(DatabaseFacts))),
            facts: Rc::new(DatabaseFacts),
            background: bench.clone(),
            timers: bench.timers.clone(),
        });
        let rig = Self {
            bench,
            fake,
            grids,
            other: Connection::open(file).unwrap(),
            database,
            sent,
            _folder: folder,
        };
        rig.set_wait(FIRST_WAIT);
        rig
    }

    fn set_wait(&self, milliseconds: u32) {
        let wait = Duration::from_millis(milliseconds.into());
        self.database.busy_timeout(wait).unwrap();
    }

    fn wait(&self) -> u32 {
        self.database
            .pragma_query_value(None, "busy_timeout", |row| row.get(0))
            .unwrap()
    }

    /// The other program begins to write.
    fn lock(&self) {
        self.other.execute_batch("BEGIN IMMEDIATE").unwrap();
    }

    fn unlock(&self) {
        self.other.execute_batch("ROLLBACK").unwrap();
    }

    /// A terminal says its size, and what it put off runs.
    fn resize(&self, (cols, rows): (i64, i64), origin: PtyResizeOrigin) {
        let grid = json!({ "cols": cols, "rows": rows });
        let grid: TerminalGrid = serde_json::from_value(grid).unwrap();
        self.grids.persist("s", grid, origin);
        self.bench.settle();
    }

    /// The time of the second try comes.
    fn later(&self) {
        self.bench.tick(BUSY_RETRY.as_secs_f64() * 1000.0);
        self.bench.settle();
    }

    fn saved(&self) -> Option<(i64, i64)> {
        let sql = "SELECT last_pty_cols, last_pty_rows FROM sessions";
        let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
        let (cols, rows): (Option<i64>, Option<i64>) =
            self.database.query_row(sql, [], read).unwrap();
        cols.zip(rows)
    }

    fn levels(&self) -> Vec<ReportLevel> {
        let sent = self.sent.0.lock().unwrap();
        sent.iter().map(|details| details.level).collect()
    }

    fn waits_for_a_second_try(&self) -> bool {
        self.bench.timers.next_deadline().is_some()
    }
}

#[test]
fn a_size_that_met_a_busy_database_is_written_a_little_later() {
    for origin in [PtyResizeOrigin::Desktop, PtyResizeOrigin::Spawn] {
        let rig = Rig::new();
        rig.lock();
        rig.resize(OLD, origin);
        rig.unlock();
        assert_eq!(rig.saved(), None, "never at once");

        rig.later();

        assert_eq!(rig.saved(), Some(OLD));
        assert_eq!(rig.wait(), FIRST_WAIT);
        assert_eq!(rig.levels(), []);
        assert!(!rig.waits_for_a_second_try());
    }
}

/// Every other write of the app has the same connection. With the short wait left on it, each would give up too soon.
#[test]
fn the_second_try_waits_briefly_and_gives_the_connection_its_own_wait_back() {
    const USUAL: u32 = 60_000;
    let rig = Rig::new();
    rig.lock();
    rig.resize(OLD, PtyResizeOrigin::Desktop);
    rig.set_wait(USUAL);

    let start = Instant::now();
    rig.later();

    let waited = start.elapsed();
    assert!(waited >= RETRY_LOCK_WAIT.mul_f64(0.9), "{waited:?}");
    assert!(
        waited < Duration::from_millis(USUAL.into()) / 2,
        "{waited:?}"
    );
    assert_eq!(rig.wait(), USUAL);
    assert_eq!(rig.levels(), [ReportLevel::Warning]);
}

#[test]
fn a_database_that_stays_busy_is_one_warning_and_the_end() {
    let rig = Rig::new();
    rig.lock();
    rig.resize(OLD, PtyResizeOrigin::Desktop);
    assert_eq!(rig.levels(), []);

    rig.later();

    assert!(!rig.waits_for_a_second_try());
    rig.unlock();
    assert_eq!(rig.saved(), None);
    let sent = rig.sent.0.lock().unwrap();
    let [details] = &sent[..] else {
        panic!("one report");
    };
    assert_eq!(details.level, ReportLevel::Warning);
    let tag = |name: &str| details.tags.get(name).map(String::as_str);
    assert_eq!(tag("area"), Some("session_metrics"));
    assert_eq!(tag("step"), Some("pty_grid_write"));
    assert_eq!(tag("errno"), Some("SQLITE_BUSY"));
    let fingerprint = details.fingerprint.clone().unwrap();
    let expected = ["handled-env", "SqliteError", "SQLITE_BUSY", "warning"];
    assert_eq!(fingerprint, expected);
}

#[test]
fn a_newer_size_takes_the_place_of_the_one_that_waits() {
    for first in [PtyResizeOrigin::Desktop, PtyResizeOrigin::Spawn] {
        for second in [PtyResizeOrigin::Desktop, PtyResizeOrigin::Park] {
            let rig = Rig::new();
            rig.lock();
            rig.resize(OLD, first);
            rig.unlock();
            assert!(rig.waits_for_a_second_try());
            rig.resize(NEW, second);
            assert!(!rig.waits_for_a_second_try());

            rig.later();

            assert_eq!(rig.saved(), Some(NEW));
        }
    }
}

/// What a phone asks for is never kept, so it says nothing of the size that is.
#[test]
fn the_size_of_a_phone_leaves_the_one_that_waits() {
    let rig = Rig::new();
    rig.lock();
    rig.resize(OLD, PtyResizeOrigin::Desktop);
    rig.unlock();
    rig.resize((80, 40), PtyResizeOrigin::Mobile);

    rig.later();

    assert_eq!(rig.saved(), Some(OLD));
}

#[test]
fn a_second_try_that_comes_while_the_app_ends_writes_nothing() {
    let rig = Rig::new();
    rig.lock();
    rig.resize(OLD, PtyResizeOrigin::Desktop);
    rig.unlock();
    rig.fake.now_answers("shutting-down", json!(true));

    rig.later();

    assert_eq!(rig.saved(), None);
    assert_eq!(rig.levels(), []);
}

#[test]
fn only_a_busy_database_is_tried_again() {
    for (statement, level) in [
        ("PRAGMA query_only = ON", ReportLevel::Warning),
        ("DROP TABLE sessions", ReportLevel::Error),
    ] {
        let rig = Rig::new();
        rig.database.execute_batch(statement).unwrap();
        rig.resize(OLD, PtyResizeOrigin::Desktop);
        assert_eq!(rig.levels(), [level], "{statement}");
        assert!(!rig.waits_for_a_second_try(), "{statement}");
    }
}
