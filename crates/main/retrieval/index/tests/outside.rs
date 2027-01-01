//! The search's own database connections, when another part holds them or SQLite refuses.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::Later;
use kangentic_retrieval_index::store::checkpoint_driver::{
    CHECKPOINT_INTERVAL, CheckpointDriver, CheckpointProjects,
};
use kangentic_retrieval_index::store::connection::{IndexDatabase, ProjectDatabases};
use kangentic_retrieval_index::store::index_builds::{
    QuietGateTiming, QuietWait, missing_retrieval_indexes, wait_for_quiet_database,
};
use kangentic_retrieval_index::store::vec::{
    has_vec_support, load_vec_extension, mark_vec_capable,
};
use kangentic_retrieval_index::store::write_budget::{
    WorkClock, await_write_turn, record_write_hold,
};
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls, call};
use kangentic_retrieval_index::worker::retrieval_client::{
    RetrievalEvent, RetrievalEvents, RetrievalListener,
};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::common::{RecordedStamps, Shared, Timeline};
use kangentic_port_fixtures::Log;

/// Answers every request with the same, and notes it.
struct Asked {
    answer: Value,
    requests: Mutex<Vec<(&'static str, Value)>>,
}

impl Asked {
    fn answering(answer: Value) -> Arc<Self> {
        Arc::new(Self {
            answer,
            requests: Mutex::default(),
        })
    }
}

impl RetrievalCalls for Asked {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        _: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        self.requests.lock().unwrap().push((method, params));
        Box::pin(std::future::ready(Ok(self.answer.clone())))
    }

    fn notify_running(&self, _: &'static str, _: Value) {}

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

#[derive(Default)]
struct Events(Mutex<Vec<RetrievalListener>>);

impl Events {
    fn tell(&self, event: &RetrievalEvent) {
        for listener in self.0.lock().unwrap().iter() {
            listener(event);
        }
    }
}

impl RetrievalEvents for Events {
    fn listen(&self, listener: RetrievalListener) {
        self.0.lock().unwrap().push(listener);
    }
}

fn databases(folder: &std::path::Path, access: ProjectAccess) -> Arc<Databases> {
    let text = |path: &std::path::Path| path.to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(text(&folder.join("data"))),
        app_data: Some(text(&folder.join("settings"))),
        home: text(folder),
    })
    .unwrap();
    Arc::new(Databases::new(
        paths,
        Arc::new(LocalDisk),
        Arc::new(RecordedStamps),
        access,
    ))
}

/// After how many pages a write of this project copies the log.
fn auto_checkpoint(databases: &Databases) -> i64 {
    let database = ProjectDatabases::open(databases, "project-1").unwrap();
    let pages = database.with(|connection| {
        Ok(connection.query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))?)
    });
    pages.unwrap()
}

#[tokio::test(start_paused = true)]
async fn leaves_the_copying_of_the_log_to_the_worker_while_it_runs() {
    let folder = tempfile::tempdir().unwrap();
    // A guest makes no database, so there is nothing to search before the app made one.
    let guest = databases(folder.path(), ProjectAccess::Guest);
    assert!(ProjectDatabases::open(&*guest, "project-1").is_none());

    let app = databases(folder.path(), ProjectAccess::Owner);
    let usual = auto_checkpoint(&app);
    assert!(usual > 0);
    assert!(ProjectDatabases::open(&*guest, "project-1").is_some());

    let calls = Asked::answering(json!([]));
    let events = Events::default();
    let driver = CheckpointDriver::attach(
        Arc::clone(&calls) as _,
        &events,
        Arc::clone(&app) as _,
        Handle::current(),
    );
    events.tell(&RetrievalEvent::Ready);
    assert_eq!(auto_checkpoint(&app), 0);
    tokio::time::sleep(CHECKPOINT_INTERVAL + Duration::from_millis(1)).await;
    assert_eq!(
        *calls.requests.lock().unwrap(),
        [("db.checkpoint", json!({ "projectIds": ["project-1"] }))]
    );
    events.tell(&RetrievalEvent::Down);
    assert_eq!(auto_checkpoint(&app), usual);

    // A driver that is gone changes nothing.
    driver.stop();
    drop(driver);
    tokio::time::sleep(Duration::from_millis(1)).await;
    events.tell(&RetrievalEvent::Ready);
    assert_eq!(auto_checkpoint(&app), usual);
}

#[tokio::test]
async fn takes_an_answer_it_cannot_read_for_a_failure() {
    let calls = Asked::answering(json!("not a list"));
    let request = CheckpointProjects {
        project_ids: Vec::new(),
    };
    let failed = call(&*calls, &request, CallTimeout::Never).await;
    assert!(
        matches!(&failed, Err(CallError::Failed(failure))
            if failure.message.contains("invalid type") && failure.code.is_none()),
        "{failed:?}"
    );
}

/// SQLite refuses to change a function while a statement of the connection runs, which stands in for one that has
/// no memory left.
fn taken(connection: &Connection, name: &str, arguments: i32) {
    connection
        .create_scalar_function(name, arguments, FunctionFlags::SQLITE_UTF8, |_| Ok(0_i64))
        .unwrap();
}

#[test]
fn goes_on_and_says_so_when_nothing_can_be_remembered_of_a_connection() {
    let log = Log::listen();
    let connection = Connection::open_in_memory().unwrap();
    taken(&connection, "kangentic_search_index_state", 0);
    let mut statement = connection.prepare("VALUES (1), (2)").unwrap();
    let mut rows = statement.query([]).unwrap();
    rows.next().unwrap();

    mark_vec_capable(&connection);
    assert!(!has_vec_support(&connection));
    log.assert_says(&["WARN", "nothing is remembered of a connection"], &[]);
}

#[test]
fn says_why_search_by_meaning_did_not_start() {
    let connection = Connection::open_in_memory().unwrap();
    taken(&connection, "vec_distance_l2", 2);
    let mut statement = connection.prepare("VALUES (1), (2)").unwrap();
    let mut rows = statement.query([]).unwrap();
    rows.next().unwrap();

    let failed = load_vec_extension(&connection).unwrap_err().to_string();
    assert!(failed.contains("vec_distance_l2"), "{failed}");
    assert!(!has_vec_support(&connection));
}

#[test]
fn takes_a_database_that_cannot_be_read_for_no_database_without_indexes() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("broken.db");
    std::fs::write(&path, "no database at all ".repeat(400)).unwrap();
    let connection = Connection::open(&path).unwrap();
    let failed = missing_retrieval_indexes(&connection)
        .unwrap_err()
        .to_string();
    assert!(failed.contains("not a database"), "{failed}");
}

#[tokio::test]
async fn waits_for_no_quiet_database_once_it_was_told_to_stop() {
    let database = Shared::project();
    let clock = Timeline::default();
    let stopped = AtomicBool::new(true);
    let waited = wait_for_quiet_database(
        &database,
        &clock,
        || !stopped.load(Ordering::Relaxed),
        QuietGateTiming::default(),
    );
    let waited = tokio::time::timeout(Duration::from_secs(30), waited).await;
    assert_eq!(waited.unwrap().unwrap(), QuietWait::Stopped);
}

/// Another connection holds the file, so nobody can say whether it was written to.
#[tokio::test]
async fn rests_after_a_write_also_when_the_others_cannot_be_asked_about() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("project.db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch("CREATE TABLE a (b)").unwrap();
    connection.busy_timeout(Duration::ZERO).unwrap();
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let version: rusqlite::Result<i64> =
        connection.query_row("PRAGMA data_version", [], |row| row.get(0));
    assert!(version.is_err());

    let clock = Timeline::default();
    record_write_hold(&connection, 100.0, &clock);
    let database = Shared::new(connection);
    let done = AtomicBool::new(false);
    tokio::join!(
        async {
            await_write_turn(&database, &clock).await;
            done.store(true, Ordering::Relaxed);
        },
        clock.run(|| done.load(Ordering::Relaxed))
    );
    assert!(
        (clock.now() - 400.0).abs() < f64::EPSILON,
        "{}",
        clock.now()
    );
}
