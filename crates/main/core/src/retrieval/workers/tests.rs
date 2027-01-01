//! The worker with the index on a thread of the test. It finds and opens the databases by itself all the same, and the
//! client talks to it through the same messages.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use kangentic_config::config::AppPaths;
use kangentic_retrieval_embedder::embedder::StartedEmbedWorker;
use kangentic_retrieval_index::worker::retrieval_client::{
    RetrievalWorkerEvent, RetrievalWorkerProcess, StartedRetrievalWorker,
};
use kangentic_retrieval_index::worker::worker_messages::ToWorkerMessage;
use kangentic_retrieval_worker::worker::process::serve;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::LocalSet;

use super::*;

/// How long the end of the core waits for the worker to let go of the databases.
const WORKER_END: Duration = Duration::from_secs(3);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// No test has a model.
pub struct NoWorker;

impl EmbedWorkerLauncher for NoWorker {
    fn launch(&self) -> io::Result<StartedEmbedWorker> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

pub struct WorkerHere {
    paths: AppPaths,
    starting: Starting,
    /// One for each worker that was started. It hears nothing, and fails once its thread has ended.
    ends: Mutex<Vec<Receiver<()>>>,
}

impl WorkerHere {
    pub fn new(paths: &AppPaths, starting: &Starting) -> Self {
        Self {
            paths: paths.clone(),
            starting: starting.clone(),
            ends: Mutex::default(),
        }
    }

    pub fn wait(&self) {
        for end in std::mem::take(&mut *lock(&self.ends)) {
            // One that takes longer holds its database until the program ends.
            let _ = end.recv_timeout(WORKER_END);
        }
    }

    /// What the worker works with. Made on its own thread.
    fn setup(paths: AppPaths, starting: Starting) -> io::Result<WorkerSetup> {
        let agents = AgentSide::new(&starting, paths.config_dir(), Arc::new(NothingStarts))?;
        Ok(WorkerSetup {
            agents: WorkerAgents {
                registry: agents.registry,
                places: agents.targets,
            },
            paths,
            phones: Arc::new(ForPhones),
            off_main: starting.off_main,
            platform: Platform::current(),
            // It would time the work of the other threads too, and tell it as its own.
            is_development: IS_DEV,
            development: super::development(),
        })
    }
}

type Events = UnboundedSender<RetrievalWorkerEvent>;

impl RetrievalWorkerLauncher for WorkerHere {
    fn launch(&self) -> io::Result<StartedRetrievalWorker> {
        let (messages, received) = unbounded_channel();
        let (events, heard) = unbounded_channel();
        let (ended, end) = channel::<()>();
        let (paths, starting) = (self.paths.clone(), self.starting.clone());
        thread::Builder::new()
            .name("search".to_owned())
            .spawn(move || {
                let setup = move || Self::setup(paths, starting);
                run_worker(setup, received, &events, ended);
            })?;
        lock(&self.ends).push(end);
        Ok(StartedRetrievalWorker {
            process: Arc::new(Posts(Mutex::new(Some(messages)))),
            events: heard,
            stderr: None,
        })
    }
}

/// The body of the worker's thread. `_ended` falls with it, after the databases are closed.
fn run_worker(
    setup: impl FnOnce() -> io::Result<WorkerSetup>,
    received: UnboundedReceiver<ToWorkerMessage>,
    events: &Events,
    _ended: Sender<()>,
) {
    // Fails, as below, only when the client does not listen any more.
    let _ = events.send(RetrievalWorkerEvent::Spawned);
    let post = events.clone();
    let work = move || -> Result<(), String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let runtime = runtime.map_err(|error| error.to_string())?;
        let setup = setup().map_err(|error| error.to_string())?;
        let post = Arc::new(move |message| {
            let _ = post.send(RetrievalWorkerEvent::Message(message));
        });
        let served = LocalSet::new().block_on(&runtime, serve(setup, received, post));
        served.map_err(|error| error.to_string())
    };
    // A panic ends the worker alone, and the client starts another, as with a process.
    let ended =
        catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err("it panicked".to_owned()));
    if let Err(error) = &ended {
        tracing::error!("[retrieval-worker] {error}");
    }
    let _ = events.send(RetrievalWorkerEvent::Exited(Some(i64::from(
        ended.is_err(),
    ))));
}

/// The way to the worker. With none it has nothing more to hear, and ends.
struct Posts(Mutex<Option<UnboundedSender<ToWorkerMessage>>>);

impl RetrievalWorkerProcess for Posts {
    fn post(&self, message: ToWorkerMessage) {
        if let Some(messages) = &*lock(&self.0) {
            let _ = messages.send(message);
        }
    }

    /// A thread cannot be ended from outside, so the worker ends after the step it is in.
    fn kill(&self) {
        lock(&self.0).take();
    }
}

// runs-here: it only makes the parts of a worker, and none is started
#[test]
fn the_worker_finds_the_folder_of_the_core() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let setup = search_setup(&guard).unwrap();
    assert_eq!(
        setup.paths.config_dir(),
        app_paths(&guard).unwrap().config_dir()
    );
    assert!(
        setup
            .paths
            .projects_dir()
            .starts_with(setup.paths.config_dir())
    );
}
