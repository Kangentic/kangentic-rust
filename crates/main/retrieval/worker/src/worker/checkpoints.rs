//! Copies the write-ahead logs of the projects back into their databases (`checkpoint-runner.ts`,
//! `checkpoint-pacing.ts`, `checkpoint-labels.ts` and `checkpoint-thread/`).
//!
//! A large copy takes seconds, so a thread of its own makes it, on connections of its own. When that thread does not
//! start, the thread of the requests makes the copy itself.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use kangentic_database::sqlite_message;
use rusqlite::{Connection, OpenFlags};
use tokio::sync::oneshot;

use crate::lock;

/// The copy the app asks for every so often.
pub const CHECKPOINT_TICK_LABEL: &str = "db:checkpoint-tick";
/// The copy after a write of the worker's own.
pub const CHECKPOINT_AFTER_WRITE_LABEL: &str = "db:checkpoint-after-write";

/// How long a log may grow under the worker's own writes: one copy a second for each database.
pub const WRITE_CHECKPOINT_INTERVAL_MS: f64 = 1_000.0;

/// How long the thread waits for a lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(1);

/// Whether a line of the watchdog says that a copy held the worker's thread (`isCheckpointHoldLine`). Such a worker
/// holds no lock another process waits for.
#[must_use]
pub fn is_checkpoint_hold_line(line: &str) -> bool {
    let line = kangentic_shared_domain::js::trim_end(line);
    [CHECKPOINT_TICK_LABEL, CHECKPOINT_AFTER_WRITE_LABEL]
        .iter()
        .any(|label| {
            line.strip_suffix(label)
                .is_some_and(|start| start.ends_with(" in "))
        })
}

/// What `SQLite` says of a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointRow {
    pub busy: i64,
    /// The pages in the log.
    pub log: i64,
    /// Those that are in the database now.
    pub checkpointed: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CheckpointFailed(String);

impl From<rusqlite::Error> for CheckpointFailed {
    fn from(error: rusqlite::Error) -> Self {
        Self(sqlite_message(&error))
    }
}

type Copied = Result<CheckpointRow, CheckpointFailed>;

/// Copies what no reader needs, and waits for nobody.
///
/// # Errors
/// When `SQLite` cannot.
pub fn passive_checkpoint(connection: &Connection) -> rusqlite::Result<CheckpointRow> {
    connection.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
        Ok(CheckpointRow {
            busy: row.get(0)?,
            log: row.get(1)?,
            checkpointed: row.get(2)?,
        })
    })
}

/// The one name of a database file. SQLite tells the path of a connection without the `\\\\?\\` the run guard's paths
/// begin with.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FileKey(String);

impl FileKey {
    fn of(path: &Path) -> Self {
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let text = absolute.to_string_lossy();
        Self(match text.strip_prefix(r"\\?\UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
        })
    }
}

enum Request {
    Copy(FileKey, PathBuf),
    Close(FileKey, oneshot::Sender<()>),
    End(oneshot::Sender<()>),
}

/// Who waits for the copy of a database that is under way.
type Waiting = Arc<Mutex<HashMap<FileKey, Vec<oneshot::Sender<Copied>>>>>;

/// What the thread has. When the thread ends, whoever still waits hears that no copy comes, and copies by itself.
///
/// The members go in this order: nobody can ask any more once the list is cleared.
struct Asked {
    requests: mpsc::Receiver<Request>,
    owed: Owed,
}

struct Owed(Waiting);

impl Drop for Owed {
    fn drop(&mut self) {
        if thread::panicking() {
            tracing::warn!(
                "[retrieval-worker] checkpoint thread unavailable, checkpointing on the worker loop: it panicked"
            );
        }
        lock(&self.0).clear();
    }
}

/// The thread that copies, and the way to ask it.
pub struct CheckpointRunner {
    /// None when the thread did not start.
    requests: Option<mpsc::Sender<Request>>,
    waiting: Waiting,
}

impl CheckpointRunner {
    /// Starts the thread. It ends with this value.
    #[must_use]
    pub fn start() -> Self {
        let (requests, received) = mpsc::channel();
        let waiting = Waiting::default();
        let asked = Asked {
            requests: received,
            owed: Owed(Arc::clone(&waiting)),
        };
        let started = thread::Builder::new()
            .name("retrieval-checkpoints".to_owned())
            .spawn(move || copy_on_request(&asked));
        let requests = match started {
            Ok(_) => Some(requests),
            Err(error) => {
                tracing::warn!(
                    "[retrieval-worker] checkpoint thread unavailable, checkpointing on the worker loop: {error}"
                );
                None
            }
        };
        Self { requests, waiting }
    }

    /// One without a thread. Every caller copies by itself.
    #[must_use]
    pub fn without_a_thread() -> Self {
        Self {
            requests: None,
            waiting: Waiting::default(),
        }
    }

    /// Asks for a copy of the database at `path`. Whoever asks while one is under way gets its answer.
    ///
    /// None when there is no thread to ask. The caller then copies on its own connection.
    #[must_use]
    pub fn copy(&self, path: &Path) -> Option<oneshot::Receiver<Copied>> {
        let requests = self.requests.as_ref()?;
        let key = FileKey::of(path);
        let (answer, answered) = oneshot::channel();
        // Held until the request is sent, so the thread cannot answer before this one is on the list.
        let mut waiting = lock(&self.waiting);
        if let Some(others) = waiting.get_mut(&key) {
            others.push(answer);
            return Some(answered);
        }
        requests
            .send(Request::Copy(key.clone(), path.to_owned()))
            .ok()?;
        waiting.insert(key, vec![answer]);
        Some(answered)
    }

    /// Lets go of the database at `path`, so that its file can be deleted.
    pub async fn close(&self, path: &Path) {
        let Some(requests) = &self.requests else {
            return;
        };
        let (closed, is_closed) = oneshot::channel();
        if requests
            .send(Request::Close(FileKey::of(path), closed))
            .is_ok()
        {
            // It fails when the thread is gone, and its connections with it.
            let _ = is_closed.await;
        }
    }

    /// Lets go of every database and ends the thread. Whoever asks later copies by itself.
    pub async fn end(&self) {
        let Some(requests) = &self.requests else {
            return;
        };
        let (closed, is_closed) = oneshot::channel();
        if requests.send(Request::End(closed)).is_ok() {
            let _ = is_closed.await;
        }
    }
}

/// The thread: `checkpoint-thread-entry.ts`.
fn copy_on_request(asked: &Asked) {
    let mut connections = HashMap::new();
    for request in &asked.requests {
        match request {
            Request::Copy(key, path) => {
                let copied = copy_at(&mut connections, &key, &path);
                for answer in lock(&asked.owed.0).remove(&key).unwrap_or_default() {
                    // Nobody waits for a copy after a write.
                    let _ = answer.send(copied.clone());
                }
            }
            Request::Close(key, closed) => {
                connections.remove(&key);
                let _ = closed.send(());
            }
            Request::End(closed) => {
                drop(connections);
                let _ = closed.send(());
                return;
            }
        }
    }
}

fn copy_at(connections: &mut HashMap<FileKey, Connection>, key: &FileKey, path: &Path) -> Copied {
    if let Some(connection) = connections.get(key) {
        return Ok(passive_checkpoint(connection)?);
    }
    let connection = Connection::open_with_flags(
        path,
        // Never makes one: the app may have deleted the project.
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.pragma_update(None, "wal_autocheckpoint", 0)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    let copied = passive_checkpoint(&connection);
    connections.insert(key.clone(), connection);
    Ok(copied?)
}

/// Says when a database that was just written to is due for a copy (`createCheckpointPacer`).
#[derive(Debug, Default)]
pub struct CheckpointPacer(Mutex<HashMap<PathBuf, f64>>);

impl CheckpointPacer {
    /// Whether the last copy was long enough ago. A yes counts as a copy.
    pub fn is_due(&self, path: &Path, now_ms: f64) -> bool {
        let mut last = lock(&self.0);
        if last
            .get(path)
            .is_some_and(|last| now_ms - last < WRITE_CHECKPOINT_INTERVAL_MS)
        {
            return false;
        }
        last.insert(path.to_owned(), now_ms);
        true
    }
}

/// What runs after each commit of the worker: a copy, when one is due.
pub fn checkpoint_after_write(
    runner: &CheckpointRunner,
    pacer: &CheckpointPacer,
    connection: &Connection,
    now_ms: f64,
) {
    let Some(path) = connection
        .path()
        .filter(|path| !path.is_empty())
        .map(Path::new)
    else {
        return;
    };
    if pacer.is_due(path, now_ms) && runner.copy(path).is_none() {
        // A span, so that the watchdog can name it while it runs.
        let copied = tracing::trace_span!("db:checkpoint-after-write")
            .in_scope(|| passive_checkpoint(connection));
        // The next one copies what this one could not.
        drop(copied);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(folder: &Path) -> (PathBuf, Connection) {
        let path = folder.join("project.db");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; CREATE TABLE a (b)",
            )
            .unwrap();
        (path, connection)
    }

    #[cfg(windows)]
    #[test]
    fn a_file_has_one_name() {
        let plain = FileKey::of(Path::new(r"C:\data\a.db"));
        assert_eq!(FileKey::of(Path::new(r"\\?\C:\data\a.db")), plain);
        let share = FileKey::of(Path::new(r"\\host\data\a.db"));
        assert_eq!(FileKey::of(Path::new(r"\\?\UNC\host\data\a.db")), share);
    }

    #[tokio::test]
    async fn the_thread_copies_the_log_and_lets_go_of_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let (path, connection) = database(folder.path());
        let runner = CheckpointRunner::start();
        let first = runner.copy(&path).unwrap().await.unwrap().unwrap();
        assert!(first.log > 0);
        assert_eq!((first.busy, first.checkpointed), (0, first.log));

        // Windows deletes no file that somebody has open.
        drop(connection);
        runner.close(&path).await;
        std::fs::remove_file(&path).unwrap();
        // A database that is gone stays gone.
        assert!(runner.copy(&path).unwrap().await.unwrap().is_err());
        assert!(!path.exists());
        // Closing one it never opened is nothing.
        runner.close(Path::new("other.db")).await;

        let (path, connection) = database(folder.path());
        assert!(runner.copy(&path).unwrap().await.unwrap().is_ok());
        drop(connection);
        runner.end().await;
        std::fs::remove_file(&path).unwrap();
        // The thread may take a moment to be gone, and answers nobody any more.
        if let Some(copied) = runner.copy(&path) {
            assert!(copied.await.is_err());
        }
    }

    /// The lines of the log, of the thread this listens on.
    struct Heard(Arc<Mutex<Vec<String>>>);

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Heard {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            struct Line(String);
            impl tracing::field::Visit for Line {
                fn record_debug(&mut self, _: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                    self.0 = format!("{}{value:?}", self.0);
                }
            }
            let mut line = Line(String::new());
            event.record(&mut line);
            lock(&self.0).push(line.0);
        }
    }

    #[test]
    fn a_thread_that_panics_says_that_the_worker_copies_now() {
        use tracing_subscriber::layer::SubscriberExt as _;

        kangentic_port_fixtures::keep_every_line();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let heard = Heard(Arc::clone(&lines));
        let (_requests, received) = mpsc::channel();
        let asked = Asked {
            requests: received,
            owed: Owed(Waiting::default()),
        };
        let ended = std::thread::spawn(move || {
            let subscriber = tracing_subscriber::registry().with(heard);
            let _listening = tracing::subscriber::set_default(subscriber);
            let _asked = asked;
            std::panic::resume_unwind(Box::new("a copy went wrong"));
        });
        assert!(ended.join().is_err());
        let said = lock(&lines).join("\n");
        assert!(said.contains("checkpointing on the worker loop"), "{said}");
    }

    /// Whoever lets go of a database, or ends the worker, does not wait for a thread that is not there.
    #[tokio::test]
    async fn a_close_and_an_end_return_where_no_thread_answers() {
        let (requests, received) = mpsc::channel();
        drop(received);
        let gone = CheckpointRunner {
            requests: Some(requests),
            waiting: Waiting::default(),
        };
        for runner in [gone, CheckpointRunner::without_a_thread()] {
            let done = async {
                runner.close(Path::new("a.db")).await;
                runner.end().await;
            };
            tokio::time::timeout(Duration::from_secs(30), done)
                .await
                .unwrap();
        }
    }

    #[test]
    fn two_that_ask_at_once_share_a_copy() {
        let runner = CheckpointRunner::start();
        let path = Path::new("a.db");
        // As if the thread were still busy with it.
        lock(&runner.waiting).insert(FileKey::of(path), Vec::new());
        let shared = runner.copy(path).unwrap();
        let row = CheckpointRow {
            busy: 0,
            log: 3,
            checkpointed: 2,
        };
        for answer in lock(&runner.waiting).remove(&FileKey::of(path)).unwrap() {
            answer.send(Ok(row)).unwrap();
        }
        assert_eq!(shared.blocking_recv().unwrap(), Ok(row));
    }

    #[test]
    fn a_thread_that_ends_leaves_nobody_waiting() {
        let (requests, received) = mpsc::channel();
        let waiting = Waiting::default();
        let thread = Asked {
            requests: received,
            owed: Owed(Arc::clone(&waiting)),
        };
        let runner = CheckpointRunner {
            requests: Some(requests),
            waiting,
        };
        let path = Path::new("a.db");
        let asked = [runner.copy(path).unwrap(), runner.copy(path).unwrap()];
        drop(thread);
        for answer in asked {
            assert!(answer.blocking_recv().is_err());
        }
        assert!(runner.copy(path).is_none());
    }

    #[test]
    fn without_a_thread_a_write_copies_by_itself() {
        let folder = tempfile::tempdir().unwrap();
        let (path, connection) = database(folder.path());
        let runner = CheckpointRunner::without_a_thread();
        assert!(runner.copy(&path).is_none());
        // The log starts again at its beginning once all of it was copied. Until then it grows.
        let log_after_writes = |count| {
            for _ in 0..count {
                connection
                    .execute_batch("INSERT INTO a VALUES (1)")
                    .unwrap();
            }
            std::fs::metadata(folder.path().join("project.db-wal"))
                .unwrap()
                .len()
        };
        let pacer = CheckpointPacer::default();
        let before = log_after_writes(1);
        checkpoint_after_write(&runner, &pacer, &connection, 0.0);
        assert_eq!(log_after_writes(1), before);
        checkpoint_after_write(&runner, &pacer, &connection, 999.0);
        assert!(log_after_writes(20) > before);
        // A database in memory has no log.
        checkpoint_after_write(&runner, &pacer, &Connection::open_in_memory().unwrap(), 0.0);
    }
}
