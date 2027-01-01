//! `transcript-store.ts`: writes the text of sessions to their projects' databases, and waits out a lock.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_database::{SystemStamps, project_database_path, sqlite_code, sqlite_message};
use kangentic_db_repositories::{RepositoryError, TranscriptRepository};
use kangentic_diagnostics::clock::MeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_remote_link::error::RemoteError;
use kangentic_run_guard::RunGuard;
use kangentic_shared_domain::js;
use rusqlite::{Connection, OpenFlags};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use crate::handled_errors::HostHandledErrors;
use crate::protocol::HandledErrorCode;

/// How long a statement waits for a lock. The next try comes later, so other projects are not held up.
const BUSY_TIMEOUT: Duration = Duration::from_millis(100);

/// How long text waits after it met a lock.
pub const LOCK_RETRY: Duration = Duration::from_secs(1);

/// The same while the host waits to exit.
const DRAIN_RETRY: Duration = Duration::from_millis(100);

/// How long one turn writes before other work gets its turn.
const WRITE_SLICE_MS: f64 = 16.0;

/// The most text a project may have waiting, in UTF-16 units. The oldest goes first.
pub const MAX_QUEUED_UNITS: usize = 8 * 1024 * 1024;

/// An open that took this long is logged.
const SLOW_OPEN_MS: f64 = 1_000.0;

const JOURNAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;

/// `TranscriptStoreOptions`
#[derive(Clone)]
pub struct TranscriptStoreOptions {
    /// Its data folder holds the databases. The app opened each one before the host hears of its project.
    pub guard: RunGuard,
    pub errors: Arc<HostHandledErrors>,
    pub monitor: Arc<LagMonitor>,
    pub clock: Arc<dyn MeasuringClock>,
}

struct QueuedChunk {
    session_id: String,
    chunk: String,
}

/// `ProjectTranscripts`
#[derive(Default)]
struct Project {
    connection: Option<Connection>,
    queue: VecDeque<QueuedChunk>,
    queued_units: usize,
    write_timer: Option<AbortHandle>,
    last_lock: Option<RemoteError>,
}

#[derive(Default)]
struct State {
    projects: IndexMap<String, Project>,
    closed: HashSet<String>,
    drain_waiters: Vec<oneshot::Sender<()>>,
}

struct Shared {
    options: TranscriptStoreOptions,
    state: RefCell<State>,
}

/// How far a turn came.
enum Wrote {
    All,
    Part,
    Locked(RemoteError),
}

/// `TranscriptStore`. Lives on a tokio `LocalSet`.
pub struct TranscriptStore(Rc<Shared>);

impl TranscriptStore {
    #[must_use]
    pub fn new(options: TranscriptStoreOptions) -> Self {
        Self(Rc::new(Shared {
            options,
            state: RefCell::default(),
        }))
    }

    /// Writes the text now, or puts it behind what already waits.
    pub fn append(&self, project_id: &str, session_id: &str, chunk: String) {
        let mut state = self.0.state.borrow_mut();
        if state.closed.contains(project_id) {
            return;
        }
        let project = state.projects.entry(project_id.to_owned()).or_default();
        project.queued_units += js::length(&chunk);
        project.queue.push_back(QueuedChunk {
            session_id: session_id.to_owned(),
            chunk,
        });
        if project.write_timer.is_some() {
            self.0.drop_past_cap(project);
        } else {
            self.0.write(&mut state, project_id);
        }
    }

    /// Lets go of the project's file for good. What still waited is lost.
    pub fn close(&self, project_id: &str) {
        let mut state = self.0.state.borrow_mut();
        state.closed.insert(project_id.to_owned());
        let Some(project) = state.projects.shift_remove(project_id) else {
            return;
        };
        if let Some(timer) = &project.write_timer {
            timer.abort();
        }
        drop(project);
        state.settle_drains();
    }

    /// Tells `drained` once nothing waits. Text behind a lock is tried again now, and more often from now on.
    pub fn drain(&self, drained: oneshot::Sender<()>) {
        let mut state = self.0.state.borrow_mut();
        state.drain_waiters.push(drained);
        let waiting = state.projects.iter_mut();
        let waiting: Vec<String> = waiting
            .filter_map(|(project_id, project)| {
                project.write_timer.take()?.abort();
                Some(project_id.clone())
            })
            .collect();
        for project_id in waiting {
            self.0.write(&mut state, &project_id);
        }
        state.settle_drains();
    }
}

impl State {
    fn settle_drains(&mut self) {
        if self
            .projects
            .values()
            .all(|project| project.queue.is_empty())
        {
            for waiter in self.drain_waiters.drain(..) {
                // Whoever asked may have gone at the end of its wait.
                let _ = waiter.send(());
            }
        }
    }
}

impl Project {
    fn drop_oldest(&mut self) {
        if let Some(oldest) = self.queue.pop_front() {
            self.queued_units -= js::length(&oldest.chunk);
        }
    }
}

impl Shared {
    fn write(self: &Rc<Self>, state: &mut State, project_id: &str) {
        let Some(project) = state.projects.get_mut(project_id) else {
            return;
        };
        let delay = match self.write_slice(project_id, project) {
            Wrote::All => {
                state.settle_drains();
                return;
            }
            Wrote::Part => Duration::ZERO,
            Wrote::Locked(lock) => {
                project.last_lock = Some(lock);
                self.drop_past_cap(project);
                if state.drain_waiters.is_empty() {
                    LOCK_RETRY
                } else {
                    DRAIN_RETRY
                }
            }
        };
        project.write_timer = Some(self.write_later(project_id.to_owned(), delay));
    }

    fn write_later(self: &Rc<Self>, project_id: String, delay: Duration) -> AbortHandle {
        let shared = Rc::downgrade(self);
        let writing = async move {
            tokio::time::sleep(delay).await;
            let Some(shared) = shared.upgrade() else {
                return;
            };
            let mut state = shared.state.borrow_mut();
            if let Some(project) = state.projects.get_mut(&project_id) {
                project.write_timer = None;
            }
            shared.write(&mut state, &project_id);
        };
        tokio::task::spawn_local(writing).abort_handle()
    }

    fn write_slice(&self, project_id: &str, project: &mut Project) -> Wrote {
        let TranscriptStoreOptions {
            errors,
            monitor,
            clock,
            ..
        } = &self.options;
        let slice_ends_at = clock.elapsed_ms() + WRITE_SLICE_MS;
        let mut wrote_one = false;
        while let Some(next) = project.queue.front() {
            if wrote_one && clock.elapsed_ms() >= slice_ends_at {
                return Wrote::Part;
            }
            let connection = match project.connection.take() {
                Some(connection) => connection,
                None => match self.open(project_id) {
                    Ok(connection) => connection,
                    Err(failure) => {
                        if is_lock(&failure) {
                            return Wrote::Locked(sqlite_error(&failure));
                        }
                        // A project that was deleted has no file, and that is no failure.
                        let file = project_database_path(&self.options.guard, project_id);
                        if file.is_ok_and(|file| file.exists()) {
                            errors
                                .report(HandledErrorCode::TranscriptOpen, &sqlite_error(&failure));
                        }
                        project.queue.clear();
                        project.queued_units = 0;
                        return Wrote::All;
                    }
                },
            };
            let connection = project.connection.insert(connection);
            let repository = TranscriptRepository::new(connection, &SystemStamps);
            let written = monitor.time_sync_work("transcript:flush", || {
                repository.append_chunk(&next.session_id, &next.chunk)
            });
            match written {
                Ok(()) => {}
                Err(RepositoryError::Sqlite(failure)) if is_lock(&failure) => {
                    return Wrote::Locked(sqlite_error(&failure));
                }
                Err(RepositoryError::Sqlite(failure)) => {
                    errors.report(HandledErrorCode::TranscriptFlush, &sqlite_error(&failure));
                }
                Err(other) => {
                    errors.report(
                        HandledErrorCode::TranscriptFlush,
                        &RemoteError::new(other.to_string()),
                    );
                }
            }
            project.drop_oldest();
            wrote_one = true;
        }
        Wrote::All
    }

    fn open(&self, project_id: &str) -> rusqlite::Result<Connection> {
        let started_at = self.options.clock.elapsed_ms();
        let opened = self
            .options
            .monitor
            .time_sync_work("transcript:open", || self.open_file(project_id));
        let elapsed_ms = self.options.clock.elapsed_ms() - started_at;
        if elapsed_ms >= SLOW_OPEN_MS {
            let elapsed_ms = js::round(elapsed_ms);
            tracing::warn!(
                "[pty-host] opening a project database for its transcripts took {elapsed_ms} ms"
            );
        }
        opened
    }

    /// Opens a file that is there. This never makes one, so a late chunk brings no deleted project back.
    fn open_file(&self, project_id: &str) -> rusqlite::Result<Connection> {
        let file = project_database_path(&self.options.guard, project_id)
            .map_err(|_| rusqlite::Error::InvalidPath(project_id.into()))?;
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(file, flags)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        // The app copies the log into the file. That can take long, and would hold up this thread.
        connection.pragma_update_and_check(None, "wal_autocheckpoint", 0, |_| Ok(()))?;
        connection.pragma_update_and_check(
            None,
            "journal_size_limit",
            JOURNAL_SIZE_LIMIT_BYTES,
            |_| Ok(()),
        )?;
        // The first read of the file, which is what meets a lock or a file that is no database.
        let journal: String =
            connection.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        if journal == "wal" {
            // better-sqlite3 is built with this. rusqlite is not.
            connection.pragma_update(None, "synchronous", "NORMAL")?;
        }
        Ok(connection)
    }

    fn drop_past_cap(&self, project: &mut Project) {
        if project.queued_units <= MAX_QUEUED_UNITS {
            return;
        }
        while project.queued_units > MAX_QUEUED_UNITS && project.queue.len() > 1 {
            project.drop_oldest();
        }
        // Without a lock the original reports `null`, which reads so.
        let lock = project.last_lock.clone();
        let lock = lock.unwrap_or_else(|| RemoteError::new("null"));
        self.options
            .errors
            .report(HandledErrorCode::TranscriptFlush, &lock);
    }
}

/// `isLockError(error)`
fn is_lock(error: &rusqlite::Error) -> bool {
    let locks = ["SQLITE_BUSY", "SQLITE_LOCKED", "SQLITE_PROTOCOL"];
    sqlite_code(error).is_some_and(|code| locks.iter().any(|lock| code.starts_with(lock)))
}

fn sqlite_error(error: &rusqlite::Error) -> RemoteError {
    let told = RemoteError::named("SqliteError", sqlite_message(error));
    match sqlite_code(error) {
        Some(code) => told.with_code(code),
        None => told,
    }
}

/// The cases of `transcript-worker.test.ts` for the store, on real files. A lock is a second connection.
#[cfg(test)]
pub(super) mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    use kangentic_database::open_project;
    use kangentic_diagnostics::clock::SystemMeasuringClock;
    use tempfile::TempDir;

    use super::*;
    use crate::lock;
    use crate::protocol::HostEvent;
    use crate::spawn::testing::{on_local_set, settle};

    /// A data folder with the databases of projects.
    pub(in crate::transcripts) struct Folder {
        pub options: TranscriptStoreOptions,
        pub events: Arc<Mutex<Vec<HostEvent>>>,
        folder: TempDir,
    }

    /// Holds a database, so that no other connection can read it.
    pub(in crate::transcripts) struct Lock(Connection);

    impl Lock {
        pub fn release(self) {
            self.0.execute_batch("ROLLBACK").unwrap();
        }
    }

    impl Folder {
        pub fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let events = Arc::new(Mutex::new(Vec::new()));
            let told = Arc::clone(&events);
            let emit = Arc::new(move |event| lock(&told).push(event));
            let clock = Arc::new(SystemMeasuringClock::default());
            Self {
                options: TranscriptStoreOptions {
                    guard: RunGuard::new(folder.path()).unwrap(),
                    errors: Arc::new(HostHandledErrors::new(emit)),
                    monitor: Arc::new(LagMonitor::new(clock.clone())),
                    clock,
                },
                events,
                folder,
            }
        }

        pub fn with(project_id: &str) -> Self {
            let folder = Self::new();
            folder.create(project_id);
            folder
        }

        pub fn create(&self, project_id: &str) {
            open_project(&self.options.guard, project_id, None, &SystemStamps).unwrap();
        }

        pub fn projects(&self) -> std::path::PathBuf {
            self.folder.path().join("projects")
        }

        pub fn connect(&self, project_id: &str) -> Connection {
            Connection::open(self.projects().join(format!("{project_id}.db"))).unwrap()
        }

        pub fn lock(&self, project_id: &str) -> Lock {
            let holder = self.connect(project_id);
            holder
                .pragma_update_and_check(None, "locking_mode", "EXCLUSIVE", |_| Ok(()))
                .unwrap();
            holder
                .execute_batch("BEGIN IMMEDIATE; CREATE TABLE held (value TEXT)")
                .unwrap();
            Lock(holder)
        }

        pub fn written(&self, project_id: &str) -> Vec<String> {
            let reader = self.connect(project_id);
            let sql = "SELECT text FROM session_transcript_chunks ORDER BY session_id, seq";
            let mut rows = reader.prepare(sql).unwrap();
            let texts = rows.query_map([], |row| row.get(0)).unwrap();
            texts.map(Result::unwrap).collect()
        }

        pub fn reported(&self) -> Vec<(HandledErrorCode, Option<String>)> {
            let events = lock(&self.events).clone();
            let reported = events.into_iter().map(|event| match event {
                HostEvent::HandledError { code, error } => (code, error.0.code),
                other => panic!("{other:?}"),
            });
            reported.collect()
        }

        fn store(&self) -> TranscriptStore {
            TranscriptStore::new(self.options.clone())
        }
    }

    async fn drained(store: &TranscriptStore) {
        let (sender, drained) = oneshot::channel();
        store.drain(sender);
        drained.await.unwrap();
    }

    fn append(store: &TranscriptStore, chunk: &str) {
        store.append("project-a", "session-1", chunk.to_owned());
    }

    #[tokio::test(start_paused = true)]
    async fn a_lock_that_does_not_end_costs_the_oldest_text() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let held = folder.lock("project-a");
            let store = folder.store();
            let piece = "x".repeat(MAX_QUEUED_UNITS / 4);
            for index in 0..6 {
                append(&store, &format!("{index}{piece}"));
            }
            held.release();
            drained(&store).await;
            store.close("project-a");
            let written = folder.written("project-a");
            let firsts: Vec<_> = written.iter().map(|chunk| &chunk[..1]).collect();
            assert_eq!(firsts, ["3", "4", "5"]);
            let busy = Some("SQLITE_BUSY".to_owned());
            assert_eq!(
                folder.reported(),
                [(HandledErrorCode::TranscriptFlush, busy)]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_write_that_fails_without_a_lock_is_not_tried_again() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            folder
                .connect("project-a")
                .execute_batch("DROP TABLE session_transcript_chunks")
                .unwrap();
            let store = folder.store();
            append(&store, "one");
            assert!(
                store.0.state.borrow().projects["project-a"]
                    .queue
                    .is_empty()
            );
            let missing = Some("SQLITE_ERROR".to_owned());
            assert_eq!(
                folder.reported(),
                [(HandledErrorCode::TranscriptFlush, missing)]
            );
            drained(&store).await;
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_drain_tries_a_locked_chunk_again_soon() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let held = folder.lock("project-a");
            let store = folder.store();
            append(&store, "held back");
            let started_at = tokio::time::Instant::now();
            let (sender, drained) = oneshot::channel();
            store.drain(sender);
            held.release();
            drained.await.unwrap();
            assert_eq!(folder.written("project-a"), ["held back"]);
            assert!(started_at.elapsed() < DRAIN_RETRY * 2);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_lock_met_on_an_open_file_keeps_the_text_for_later() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let store = folder.store();
            append(&store, "before");
            let other = folder.connect("project-a");
            other.execute_batch("BEGIN IMMEDIATE").unwrap();
            append(&store, "behind the lock");
            append(&store, "after it");
            assert_eq!(folder.written("project-a"), ["before"]);
            other.execute_batch("ROLLBACK").unwrap();
            drained(&store).await;
            assert_eq!(
                folder.written("project-a"),
                ["before", "behind the lock", "after it"]
            );
            assert_eq!(folder.reported(), []);
        })
        .await;
    }

    /// Each look at it is a second after the last.
    #[derive(Default)]
    struct Leaping(AtomicU32);

    impl MeasuringClock for Leaping {
        fn now_ms(&self) -> i64 {
            0
        }

        fn elapsed_ms(&self) -> f64 {
            f64::from(self.0.fetch_add(1_000, Ordering::Relaxed))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_backlog_is_written_in_slices_with_later_text_behind_it() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let held = folder.lock("project-a");
            let store = TranscriptStore::new(TranscriptStoreOptions {
                clock: Arc::new(Leaping::default()),
                ..folder.options.clone()
            });
            for chunk in ["one", "two", "three", "four"] {
                append(&store, chunk);
            }
            held.release();
            let (sender, drained) = oneshot::channel();
            store.drain(sender);
            assert_eq!(folder.written("project-a"), ["one"]);
            append(&store, "five");
            drained.await.unwrap();
            assert_eq!(
                folder.written("project-a"),
                ["one", "two", "three", "four", "five"]
            );
        })
        .await;
    }

    /// The app deletes the project's file next, so no chunk that comes late may bring it back into use.
    #[tokio::test(start_paused = true)]
    async fn a_project_that_is_closed_takes_no_more_text() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let store = folder.store();
            store.close("project-a");
            append(&store, "late");
            drained(&store).await;
            assert!(folder.written("project-a").is_empty());
            assert!(!folder.projects().join("project-a.db-wal").exists());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_store_that_is_gone_writes_nothing_more() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let held = folder.lock("project-a");
            let store = folder.store();
            append(&store, "behind a lock");
            drop(store);
            held.release();
            tokio::time::sleep(LOCK_RETRY * 2).await;
            settle().await;
            assert!(folder.written("project-a").is_empty());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_file_without_a_write_ahead_log_takes_the_text_too() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            folder
                .connect("project-a")
                .pragma_update_and_check(None, "journal_mode", "DELETE", |_| Ok(()))
                .unwrap();
            let store = folder.store();
            append(&store, "kept");
            drained(&store).await;
            assert_eq!(folder.written("project-a"), ["kept"]);
            assert_eq!(folder.reported(), []);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_id_that_is_no_file_name_reaches_no_file() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let store = folder.store();
            store.append("../projects/project-a", "session-1", "lost".to_owned());
            drained(&store).await;
            settle().await;
            assert!(folder.written("project-a").is_empty());
            assert!(folder.reported().is_empty());
        })
        .await;
    }
}
