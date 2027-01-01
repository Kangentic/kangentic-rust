//! `host-transcript-sink.ts`: hands transcripts to the worker, and does without one that keeps dying.

use std::cell::RefCell;
use std::collections::HashSet;
use std::io;
use std::rc::{Rc, Weak};

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, join};
use kangentic_diagnostics::lag::event_loop_lag::SpanRelay;
use kangentic_remote_link::error::RemoteError;
use tokio::sync::{oneshot, watch};

use super::store::{TranscriptStore, TranscriptStoreOptions};
use super::worker::{ToTranscriptWorker, TranscriptWorker, start_transcript_worker};
use crate::protocol::HandledErrorCode;

/// After this many deaths of the worker, transcripts are written on the terminal thread.
pub const MAX_WORKER_CRASHES: u32 = 3;

/// Starts a worker, which holds the sender for as long as it lives.
pub type StartTranscriptWorker =
    Box<dyn Fn(watch::Sender<()>) -> io::Result<Box<dyn TranscriptWorker>>>;

struct Worker {
    handle: Box<dyn TranscriptWorker>,
    life: watch::Receiver<()>,
}

#[derive(Default)]
struct State {
    worker: Option<Worker>,
    crashes: u32,
    fallback: Option<Rc<TranscriptStore>>,
    closed: HashSet<String>,
}

struct Shared {
    options: TranscriptStoreOptions,
    start_worker: StartTranscriptWorker,
    /// Never borrowed over a call that can come back here.
    state: RefCell<State>,
}

/// `HostTranscripts`. Lives on a tokio `LocalSet`, and clones share one worker.
#[derive(Clone)]
pub struct HostTranscripts(Rc<Shared>);

impl HostTranscripts {
    /// `createTranscriptSinkFor(handledErrors, options)`. `options` is for the way without a worker, which starts
    /// with the first text.
    #[must_use]
    pub fn new(options: TranscriptStoreOptions, start_worker: StartTranscriptWorker) -> Self {
        Self(Rc::new(Shared {
            options,
            start_worker,
            state: RefCell::default(),
        }))
    }

    /// Over a thread. `on_slow_span` hears of each write there that took long.
    #[must_use]
    pub fn on_a_thread(options: TranscriptStoreOptions, on_slow_span: Option<SpanRelay>) -> Self {
        let for_worker = options.clone();
        let start =
            move |life| start_transcript_worker(for_worker.clone(), on_slow_span.clone(), life);
        Self::new(options, Box::new(start))
    }

    /// `append(projectId, sessionId, chunk)`
    pub fn append(&self, project_id: &str, session_id: &str, chunk: &str) {
        if self.0.state.borrow().closed.contains(project_id) {
            return;
        }
        if self.0.ensure_worker() {
            self.0.post(ToTranscriptWorker::Append {
                project_id: project_id.to_owned(),
                session_id: session_id.to_owned(),
                chunk: chunk.to_owned(),
            });
        } else {
            let fallback = self.0.ensure_fallback();
            fallback.append(project_id, session_id, chunk.to_owned());
        }
    }

    /// Lets go of a project's file for good. It is closed when the future is done, and the app may then delete it.
    /// The order goes out in this call, whether anybody waits or not.
    pub fn close_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()> {
        let fallback = {
            let mut state = self.0.state.borrow_mut();
            state.closed.insert(project_id.to_owned());
            state.fallback.clone()
        };
        if let Some(fallback) = fallback {
            fallback.close(project_id);
        }
        let project_id = project_id.to_owned();
        self.0
            .ask(|closed| ToTranscriptWorker::Close { project_id, closed })
    }

    /// Done once everything is written. The order goes out in this call.
    pub fn drain(&self) -> LocalBoxFuture<'static, ()> {
        let fallback = self.0.state.borrow().fallback.clone();
        let here = fallback.map(|fallback| {
            let (sender, drained) = oneshot::channel();
            fallback.drain(sender);
            drained
        });
        let there = self.0.ask(|drained| ToTranscriptWorker::Drain { drained });
        let here = async move {
            if let Some(drained) = here {
                // The store outlives this wait.
                let _ = drained.await;
            }
        };
        join(here, there).map(drop).boxed_local()
    }
}

impl Shared {
    fn post(&self, message: ToTranscriptWorker) {
        if let Some(worker) = &self.state.borrow().worker {
            worker.handle.post(message);
        }
    }

    /// Done when the worker has done it, or is over. Nothing is done without a worker.
    fn ask(
        &self,
        message: impl FnOnce(oneshot::Sender<()>) -> ToTranscriptWorker,
    ) -> LocalBoxFuture<'static, ()> {
        let state = self.state.borrow();
        let Some(worker) = &state.worker else {
            return async {}.boxed_local();
        };
        let (sender, answered) = oneshot::channel();
        worker.handle.post(message(sender));
        let mut life = worker.life.clone();
        async move {
            if answered.await.is_err() {
                // Its files are still open until its life ends.
                while life.changed().await.is_ok() {}
            }
        }
        .boxed_local()
    }

    fn ensure_fallback(&self) -> Rc<TranscriptStore> {
        let mut state = self.state.borrow_mut();
        let fallback = state
            .fallback
            .get_or_insert_with(|| Rc::new(TranscriptStore::new(self.options.clone())));
        Rc::clone(fallback)
    }

    /// Whether there is a worker, once it was started when that was still to do.
    fn ensure_worker(self: &Rc<Self>) -> bool {
        {
            let state = self.state.borrow();
            if state.worker.is_some() {
                return true;
            }
            if state.crashes >= MAX_WORKER_CRASHES {
                return false;
            }
        }
        let (sender, life) = watch::channel(());
        let handle = match (self.start_worker)(sender) {
            Ok(handle) => handle,
            Err(error) => {
                self.state.borrow_mut().crashes = MAX_WORKER_CRASHES;
                tracing::warn!(
                    "[pty-host] the transcript worker could not start; transcripts are written on the \
                     terminal thread: {error}"
                );
                self.report(&RemoteError::new(error.to_string()));
                return false;
            }
        };
        tokio::task::spawn_local(watch_over(Rc::downgrade(self), life.clone()));
        self.state.borrow_mut().worker = Some(Worker { handle, life });
        true
    }

    fn report(&self, error: &RemoteError) {
        let errors = &self.options.errors;
        errors.report(HandledErrorCode::TranscriptWorkerFallback, error);
    }

    /// `onWorkerExit(exitCode)`. A thread has no exit code. The original's worker ends with 1 after an error
    /// nobody caught.
    fn on_worker_exit(&self) {
        let is_over = {
            let mut state = self.state.borrow_mut();
            state.worker = None;
            state.crashes += 1;
            state.crashes >= MAX_WORKER_CRASHES
        };
        let next = if is_over {
            "transcripts are written on the terminal thread from now on"
        } else {
            "it starts again on the next use"
        };
        tracing::warn!("[pty-host] the transcript worker exited (code 1); {next}");
        if is_over {
            let message = "The transcript worker exited with code 1";
            self.report(&RemoteError::named("TranscriptWorkerExitedError", message));
        }
    }
}

async fn watch_over(shared: Weak<Shared>, mut life: watch::Receiver<()>) {
    while life.changed().await.is_ok() {}
    if let Some(shared) = shared.upgrade() {
        shared.on_worker_exit();
    }
}

/// The cases of `transcript-worker.test.ts` for the sink. The first ones run the real thread on real files.
#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::lock;
    use crate::protocol::HostEvent;
    use crate::shutdown_wait::wait_to_exit;
    use crate::spawn::testing::{on_local_set, settle};
    use crate::transcripts::store::tests::Folder;

    fn on_a_thread(folder: &Folder) -> HostTranscripts {
        HostTranscripts::on_a_thread(folder.options.clone(), None)
    }

    #[tokio::test]
    async fn text_behind_a_lock_costs_no_time_and_is_kept_in_order() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            folder.create("project-free");
            let held = folder.lock("project-a");
            let transcripts = on_a_thread(&folder);
            let started_at = Instant::now();
            for chunk in ["one", "two", "three"] {
                transcripts.append("project-a", "session-1", chunk);
            }
            transcripts.append("project-free", "session-2", "lands");
            assert!(started_at.elapsed() < Duration::from_millis(500));
            // Another project does not wait behind the lock, which is held until its text is there.
            let lands = async {
                while folder.written("project-free").is_empty() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            let in_time = tokio::time::timeout(Duration::from_secs(3), lands).await;
            assert!(
                in_time.is_ok(),
                "the free project waited for the locked one"
            );
            held.release();
            transcripts.drain().await;
            assert_eq!(folder.written("project-a"), ["one", "two", "three"]);
            assert_eq!(folder.reported(), []);
        })
        .await;
    }

    #[tokio::test]
    async fn a_deleted_project_gets_no_new_file() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let transcripts = on_a_thread(&folder);
            transcripts.append("project-deleted", "session-1", "late");
            transcripts.drain().await;
            assert!(!folder.projects().join("project-deleted.db").exists());
            assert_eq!(folder.reported(), []);
        })
        .await;
    }

    #[tokio::test]
    async fn a_closed_project_has_its_file_let_go_for_good() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let log = folder.projects().join("project-a.db-wal");
            let transcripts = on_a_thread(&folder);
            transcripts.append("project-a", "session-1", "before");
            transcripts.drain().await;
            // SQLite deletes the log with the last connection.
            assert!(log.exists());
            transcripts.close_project("project-a").await;
            assert!(!log.exists());

            transcripts.append("project-a", "session-1", "late");
            transcripts.drain().await;
            assert_eq!(folder.written("project-a"), ["before"]);
            fs::remove_file(folder.projects().join("project-a.db")).unwrap();
            transcripts.append("project-a", "session-1", "later");
            transcripts.drain().await;
            assert_eq!(fs::read_dir(folder.projects()).unwrap().count(), 0);
        })
        .await;
    }

    #[tokio::test]
    async fn a_close_does_not_wait_for_a_lock() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let held = folder.lock("project-a");
            let transcripts = on_a_thread(&folder);
            transcripts.append("project-a", "session-1", "queued");
            transcripts.close_project("project-a").await;
            held.release();
            transcripts.drain().await;
            assert!(folder.written("project-a").is_empty());
        })
        .await;
    }

    #[tokio::test]
    async fn a_file_that_is_no_database_is_reported() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let file = folder.projects().join("project-b.db");
            fs::write(file, "this is not a database\n".repeat(64)).unwrap();
            let transcripts = on_a_thread(&folder);
            transcripts.append("project-b", "session-1", "lost");
            transcripts.drain().await;
            let code = Some("SQLITE_NOTADB".to_owned());
            assert_eq!(
                folder.reported(),
                [(HandledErrorCode::TranscriptOpen, code)]
            );
        })
        .await;
    }

    #[tokio::test]
    async fn the_host_exits_at_its_bound_while_a_database_stays_locked() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let held = folder.lock("project-a");
            let transcripts = on_a_thread(&folder);
            transcripts.append("project-a", "session-1", "stuck");
            let started_at = Instant::now();
            let wait = Duration::from_millis(700);
            wait_to_exit(wait, || 0, async || transcripts.drain().await).await;
            assert!(started_at.elapsed() >= Duration::from_millis(500));
            held.release();
        })
        .await;
    }

    #[derive(Default)]
    struct FakeWorker {
        sent: Mutex<Vec<ToTranscriptWorker>>,
        life: Mutex<Option<watch::Sender<()>>>,
    }

    impl FakeWorker {
        async fn ends(&self) {
            lock(&self.sent).clear();
            lock(&self.life).take();
            settle().await;
        }

        fn sent(&self) -> Vec<String> {
            let kind = |message: &ToTranscriptWorker| match message {
                ToTranscriptWorker::Append { chunk, .. } => format!("append {chunk}"),
                ToTranscriptWorker::Close { .. } => "close".to_owned(),
                ToTranscriptWorker::Drain { .. } => "drain".to_owned(),
            };
            lock(&self.sent).iter().map(kind).collect()
        }
    }

    struct FakeHandle(Arc<FakeWorker>);

    impl TranscriptWorker for FakeHandle {
        fn post(&self, message: ToTranscriptWorker) {
            lock(&self.0.sent).push(message);
        }
    }

    type Started = Rc<RefCell<Vec<Arc<FakeWorker>>>>;

    fn with_fakes(folder: &Folder) -> (HostTranscripts, Started) {
        let started = Started::default();
        let workers = Rc::clone(&started);
        let start = move |life| {
            let worker = Arc::new(FakeWorker {
                life: Mutex::new(Some(life)),
                ..FakeWorker::default()
            });
            workers.borrow_mut().push(Arc::clone(&worker));
            Ok(Box::new(FakeHandle(worker)) as Box<dyn TranscriptWorker>)
        };
        let transcripts = HostTranscripts::new(folder.options.clone(), Box::new(start));
        (transcripts, started)
    }

    fn worker(started: &Started, index: usize) -> Arc<FakeWorker> {
        Arc::clone(&started.borrow()[index])
    }

    #[tokio::test]
    async fn a_worker_that_keeps_dying_is_done_without() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let (transcripts, started) = with_fakes(&folder);
            for crash in 0..3 {
                assert_eq!(folder.reported(), []);
                transcripts.append("project-a", "session-1", "lost");
                assert_eq!(started.borrow().len(), crash + 1);
                worker(&started, crash).ends().await;
            }
            let error = RemoteError::named(
                "TranscriptWorkerExitedError",
                "The transcript worker exited with code 1",
            );
            let told = HostEvent::HandledError {
                code: HandledErrorCode::TranscriptWorkerFallback,
                error: error.into(),
            };
            assert_eq!(*lock(&folder.events), [told]);
            transcripts.append("project-a", "session-1", "kept");
            transcripts.drain().await;
            transcripts.close_project("project-a").await;
            transcripts.append("project-a", "session-1", "late");
            assert_eq!(started.borrow().len(), 3);
            assert_eq!(folder.written("project-a"), ["kept"]);
        })
        .await;
    }

    #[tokio::test]
    async fn a_worker_that_cannot_start_is_done_without_at_once() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let refuse = |_life| Err(io::Error::other("no thread left"));
            let transcripts = HostTranscripts::new(folder.options.clone(), Box::new(refuse));
            transcripts.append("project-a", "session-1", "kept");
            assert_eq!(folder.written("project-a"), ["kept"]);
            assert_eq!(folder.reported().len(), 1);
        })
        .await;
    }

    #[tokio::test]
    async fn what_a_dead_worker_held_is_settled_once_its_thread_is_over() {
        on_local_set(async {
            let folder = Folder::new();
            let (transcripts, started) = with_fakes(&folder);
            transcripts.append("project-a", "session-1", "chunk");
            let settled = Rc::new(Cell::new(0));
            for waiting in [transcripts.close_project("project-a"), transcripts.drain()] {
                let settled = Rc::clone(&settled);
                tokio::task::spawn_local(async move {
                    waiting.await;
                    settled.set(settled.get() + 1);
                });
            }
            let worker = worker(&started, 0);
            assert_eq!(worker.sent(), ["append chunk", "close", "drain"]);
            // It answers nobody any more, but its files are still open.
            lock(&worker.sent).clear();
            settle().await;
            assert_eq!(settled.get(), 0);
            worker.ends().await;
            assert_eq!(settled.get(), 2);
        })
        .await;
    }

    #[tokio::test]
    async fn a_closed_project_starts_no_new_worker() {
        on_local_set(async {
            let folder = Folder::new();
            let (transcripts, started) = with_fakes(&folder);
            transcripts.append("p", "session-1", "before");
            drop(transcripts.close_project("p"));
            worker(&started, 0).ends().await;
            transcripts.append("p", "session-1", "late");
            assert_eq!(started.borrow().len(), 1);
            transcripts.append("q", "session-2", "other");
            assert_eq!(worker(&started, 1).sent(), ["append other"]);
        })
        .await;
    }
}

/// What the core asks of the transcripts is done by the worker and its files.
#[cfg(test)]
mod as_the_core_asks {
    use std::fs;

    use super::*;
    use crate::core::Transcripts;
    use crate::spawn::testing::on_local_set;
    use crate::transcripts::store::tests::Folder;

    #[tokio::test]
    async fn a_project_the_core_closes_has_its_file_let_go() {
        on_local_set(async {
            let folder = Folder::with("project-a");
            let log = folder.projects().join("project-a.db-wal");
            let transcripts = HostTranscripts::on_a_thread(folder.options.clone(), None);
            let asked: &dyn Transcripts = &transcripts;
            asked.append("project-a", "session-1", "before");
            asked.drain().await;
            assert!(log.exists());
            asked.close_project("project-a").await;
            assert!(!log.exists());
            fs::remove_file(folder.projects().join("project-a.db")).unwrap();
            assert_eq!(fs::read_dir(folder.projects()).unwrap().count(), 0);
        })
        .await;
    }
}
