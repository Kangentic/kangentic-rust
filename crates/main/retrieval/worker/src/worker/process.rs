//! The worker's process (`retrieval-worker.ts`): one JSON object a line comes in on its input, and goes out on its
//! output.
//!
//! The program that becomes the worker calls [`run_search_worker`]. [`serve`] is the same without the process around
//! it.

use std::any::Any;
use std::future::poll_fn;
use std::io::{BufRead, Write as _};
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::pin::pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::task::Poll;
use std::thread;
use std::time::Duration;

use futures_util::FutureExt as _;
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::{Clock as _, SystemClock};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::utility_process::event_loop_watchdog::{
    EventLoopWatchdog, EventLoopWatchdogOptions, start_event_loop_watchdog,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_config::config::AppPaths;
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_config::platform::{AppNapActivity, system_app_nap};
use kangentic_database::{
    Stamps, SystemStamps, set_after_commit_hook, set_transaction_timer, set_write_hold_observer,
};
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::lag::span_layer::SpanTimingLayer;
use kangentic_retrieval_index::branch_git::BranchGit;
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_retrieval_index::store::vec::{VecLoadCause, load_vec_extension};
use kangentic_retrieval_index::store::write_budget::{
    SystemWorkClock, WorkClock as _, install_write_budget,
};
use kangentic_retrieval_index::worker::worker_messages::{
    FromWorkerMessage, HandledErrorMessage, ReplyMessage, ToWorkerMessage, VEC_LOAD_FAILURE_CODE,
    write_hold_message_for,
};
use kangentic_shared_domain::js;
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::{LocalSet, spawn_local};
use tracing_subscriber::layer::SubscriberExt as _;

use super::app_nap::{Post, WorkerAppNap};
use super::checkpoints::{CheckpointPacer, CheckpointRunner, checkpoint_after_write};
use super::development::{self, DevelopmentMethods, DevelopmentParts, MakeDevelopmentMethods};
use super::failures::{closed_project_failure, failure_of};
use super::host::ProcessHost;
pub use super::host::SystemEventLogs;
use super::log::WorkerLog;
use super::methods::{Worker, WorkerHost as _, WorkerTools};
use super::phones::PhoneTranscripts;
use crate::agents::WorkerAgents;
use crate::error::WorkerError;
use crate::lock;

/// How long the process waits, at its end, for the app to take what it was sent last.
const LAST_MESSAGES: Duration = Duration::from_secs(1);

/// What the program gives the worker.
pub struct WorkerSetup {
    /// Where this process may read and write. The same as the app's.
    pub paths: AppPaths,
    /// The worker's own adapters.
    pub agents: WorkerAgents,
    pub phones: Arc<dyn PhoneTranscripts>,
    /// Starts git.
    pub off_main: Arc<OffMain>,
    pub platform: Platform,
    /// Whether slow work and copies of the logs are told (`__KANGENTIC_DEV__`).
    pub is_development: bool,
    /// The methods of the developer tools. None in a released program, which holds no code of theirs.
    pub development: Option<MakeDevelopmentMethods>,
}

/// The app names another data folder than this process may use. Nothing was opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the databases are not in this process's own data folder")]
pub struct WrongFolder;

/// Answers the app until it says to stop, or is gone. It runs in a [`LocalSet`] on a runtime with one thread.
///
/// What it watches is its own thread, and that ends with it. So it can also run on a thread of the app. It has let go
/// of the databases once this has returned and the [`LocalSet`] is gone.
///
/// # Errors
/// When the app names a folder that is not the one of `setup`.
pub async fn serve(
    setup: WorkerSetup,
    mut messages: UnboundedReceiver<ToWorkerMessage>,
    post: Post,
) -> Result<(), WrongFolder> {
    // The app sends `Init` once, before anything else.
    let (projects_dir, app_nap_held) = loop {
        match messages.recv().await {
            Some(ToWorkerMessage::Init {
                projects_dir,
                app_nap_held,
            }) => break (projects_dir, app_nap_held),
            Some(ToWorkerMessage::Shutdown) | None => return Ok(()),
            Some(_) => {}
        }
    };
    if Path::new(&projects_dir) != setup.paths.projects_dir() {
        return Err(WrongFolder);
    }
    let running = Running::start(setup, app_nap_held, post);
    while let Some(message) = messages.recv().await {
        match message {
            ToWorkerMessage::Request { id, method, params } => {
                let mut replying = Box::pin(Rc::clone(&running).reply(id, method, params));
                // Its first step comes before the next message, as in the original. So a write that needs no wait is
                // done when the app says to stop right after it.
                let first = poll_fn(|context| Poll::Ready(replying.as_mut().poll(context))).await;
                if first.is_pending() {
                    spawn_local(replying);
                }
            }
            ToWorkerMessage::AppNapHeld { held } => running.host.app_nap.apply_held(held),
            ToWorkerMessage::Init { .. } => {}
            ToWorkerMessage::Shutdown => break,
        }
    }
    running.host.checkpoints.end().await;
    Ok(())
}

/// Which worker of this process started last. What is set for the whole process belongs to that one.
static NEWEST: Mutex<u64> = Mutex::new(0);

/// What is set for the whole process while a worker runs. One that ends after the next has started leaves it alone.
struct Watching {
    watchdog: Option<EventLoopWatchdog>,
    number: u64,
}

impl Watching {
    fn new(watchdog: EventLoopWatchdog) -> Self {
        let mut newest = lock(&NEWEST);
        *newest += 1;
        Self {
            watchdog: Some(watchdog),
            number: *newest,
        }
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        if let Some(watchdog) = self.watchdog.take() {
            watchdog.stop();
        }
        // Held, so no worker starts in between.
        let newest = lock(&NEWEST);
        if *newest == self.number {
            set_after_commit_hook(None);
            set_write_hold_observer(None);
            set_transaction_timer(None);
            LagMonitor::global().relay_slow_sync_spans(None);
        }
    }
}

struct Running {
    _watching: Watching,
    host: Arc<ProcessHost>,
    worker: Worker<ProcessHost>,
    development: Option<Rc<dyn DevelopmentMethods>>,
}

impl Running {
    /// `initialize(message)`
    fn start(setup: WorkerSetup, app_nap_held: bool, post: Post) -> Rc<Self> {
        let monitor = LagMonitor::global();
        let watching = Watching::new(start_event_loop_watchdog(
            EventLoopWatchdogOptions::default(),
            Arc::<LagMonitor>::clone(monitor),
        ));
        let own_thread = thread::current().id();
        let app_nap = WorkerAppNap::new(
            |reporter, on_state| AppNapActivity::new(system_app_nap(), reporter, Some(on_state)),
            &post,
        );
        if app_nap_held {
            app_nap.apply_held(true);
        }
        let stamps: Arc<dyn Stamps + Send + Sync> = Arc::new(SystemStamps);
        let databases = Databases::new(
            setup.paths,
            Arc::new(LocalDisk),
            Arc::clone(&stamps),
            // The app makes the databases and brings them up to date.
            ProjectAccess::Guest,
        );
        // The worker copies the logs itself.
        databases.set_wal_auto_checkpoint(Some(0));
        let checkpoints = Arc::new(CheckpointRunner::start());
        let (runner, pacer) = (Arc::clone(&checkpoints), CheckpointPacer::default());
        set_after_commit_hook(Some(Arc::new(move |connection| {
            if thread::current().id() == own_thread {
                checkpoint_after_write(&runner, &pacer, connection, SystemWorkClock.now());
            }
        })));
        let tell = Arc::clone(&post);
        install_write_budget(Some(Arc::new(move |held_ms| {
            if let Some(message) = write_hold_message_for(held_ms) {
                tell(message);
            }
        })));
        let vec_load_error = Arc::default();
        let (load_error, tell) = (Arc::clone(&vec_load_error), Arc::clone(&post));
        let told = Mutex::new(false);
        databases.set_project_initializer(Arc::new(move |connection: &Connection| {
            let failure = load_vec_extension(connection).err();
            *lock(&load_error) = failure.as_ref().map(ToString::to_string);
            if let Some(failure) = failure {
                tracing::warn!(
                    "[retrieval-worker] sqlite-vec unavailable, semantic search disabled: {failure}"
                );
                if !std::mem::replace(&mut *lock(&told), true) {
                    tell(vec_load_report(failure));
                }
            }
            // The database is of use without it.
            Ok(())
        }));
        if setup.is_development {
            let tell = Arc::clone(&post);
            monitor.relay_slow_sync_spans(Some(Arc::new(move |label, elapsed_ms| {
                tell(FromWorkerMessage::SlowSpan {
                    label: label.to_owned(),
                    ms: js::round(elapsed_ms),
                });
            })));
            set_transaction_timer(Some(Arc::new(|span, took| {
                LagMonitor::global().record_sync_span(span.name(), took.as_secs_f64() * 1_000.0);
            })));
        }
        let host = Arc::new(ProcessHost {
            databases,
            closed: Mutex::default(),
            checkpoints,
            branch: BranchGit::new(setup.off_main),
            vec_load_error,
            app_nap: Arc::new(app_nap),
            post: Arc::clone(&post),
        });
        let tools = WorkerTools {
            clock: Arc::new(SystemWorkClock),
            #[expect(clippy::cast_precision_loss, reason = "exact until the year 287396")]
            epoch_ms: Arc::new(|| SystemClock.now_ms() as f64),
            timer: Arc::new(|label, took| {
                LagMonitor::global().record_sync_span(label, took.as_secs_f64() * 1_000.0);
            }),
            stamps,
            zone: TimeZone::system(),
            agents: setup.agents,
            files: Arc::new(SystemFiles),
            archive_files: Arc::new(SystemFiles),
            phones: setup.phones,
            platform: setup.platform,
            event_logs: Arc::new(SystemEventLogs),
            is_development: setup.is_development,
        };
        let worker = Worker::new(Arc::clone(&host), tools);
        let development = setup
            .development
            .map(|make| make(DevelopmentParts::of(&worker)));
        let running = Rc::new(Self {
            _watching: watching,
            host,
            worker,
            development,
        });
        post(FromWorkerMessage::Ready);
        running
    }

    async fn handle(&self, method: &str, params: Value) -> Result<Value, WorkerError> {
        match &self.development {
            Some(development) if method.starts_with(development::PREFIX) => {
                let answered = development.handle(method, params).await;
                answered.unwrap_or_else(|| Err(WorkerError::UnknownMethod(method.to_owned())))
            }
            _ => self.worker.handle(method, params).await,
        }
    }

    /// `dispatch(message)`
    async fn reply(self: Rc<Self>, id: u64, method: String, params: Value) {
        // All a failure is judged by. The rest can be long.
        let asked = params
            .get("projectId")
            .map_or(Value::Null, |project_id| json!({ "projectId": project_id }));
        let handled = async {
            let mut handling = pin!(self.handle(&method, params));
            let label = format!("method:{method}");
            // The step up to its first wait has the name of the method, for the watchdog. Later steps have their own.
            let first = poll_fn(|context| {
                let polled =
                    LagMonitor::global().time_sync_work(&label, || handling.as_mut().poll(context));
                Poll::Ready(polled)
            });
            match first.await {
                Poll::Ready(answered) => answered,
                Poll::Pending => handling.await,
            }
        };
        // A panic is what an exception is in the original: it fails its own request, and the worker goes on.
        let answered = AssertUnwindSafe(handled).catch_unwind().await;
        let answered = answered.unwrap_or_else(|panic| Err(WorkerError::Read(message_of(&*panic))));
        let reply = answered.map_err(|error| {
            closed_project_failure(error, &method, &asked, |project_id| {
                self.host.is_closed(project_id)
            })
        });
        let mut reply = reply_of(id, reply);
        reply.db_file_exists = reply.error_code.as_deref().and_then(|code| {
            let project_id = asked["projectId"].as_str()?;
            self.host.is_unopened_file_there(code, project_id)
        });
        (self.host.post)(FromWorkerMessage::Reply(reply));
    }
}

fn message_of(panic: &(dyn Any + Send)) -> String {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    let text = text.or_else(|| panic.downcast_ref::<&str>().copied());
    text.unwrap_or("a panic without a message").to_owned()
}

fn reply_of(id: u64, answered: Result<Value, WorkerError>) -> ReplyMessage {
    let failed = |error: String| ReplyMessage {
        id,
        ok: false,
        result: Value::Null,
        error: Some(error),
        error_name: None,
        error_code: None,
        db_file_exists: None,
    };
    match answered {
        Ok(result) => ReplyMessage {
            id,
            ok: true,
            result,
            error: None,
            error_name: None,
            error_code: None,
            db_file_exists: None,
        },
        // The original answers this one without an error of its own.
        Err(error @ WorkerError::UnknownMethod(_)) => failed(error.to_string()),
        Err(error) => {
            let failure = failure_of(&error);
            ReplyMessage {
                error_name: failure.name,
                error_code: failure.code,
                ..failed(failure.message)
            }
        }
    }
}

/// The extension is part of the program, so there is no file or folder to tell of.
fn vec_load_report(failure: IndexError) -> FromWorkerMessage {
    let failure = failure_of(&failure.into());
    FromWorkerMessage::HandledError(HandledErrorMessage {
        code: VEC_LOAD_FAILURE_CODE.to_owned(),
        load_cause: Some(
            VecLoadCause::of_message(&failure.message)
                .as_str()
                .to_owned(),
        ),
        error_name: failure.name,
        error_code: failure.code,
        ..HandledErrorMessage::default()
    })
}

/// Becomes the worker, on this process's own input and output, and ends the process. Nothing else may write to its
/// output. `make` runs on the worker's runtime.
pub fn run_search_worker(make: impl FnOnce() -> WorkerSetup) -> ! {
    let (outgoing, to_write) = mpsc::channel();
    // Its own thread, so that an app that is slow to read holds up no request.
    thread::spawn(move || write_messages(&to_write));
    let last = outgoing.clone();
    let post: Post = Arc::new(move |message| {
        // It fails only once the writer is gone, and then so is the app.
        let _ = outgoing.send(Outgoing::Message(message));
    });
    let subscriber = tracing_subscriber::registry()
        .with(SpanTimingLayer::new(Arc::clone(LagMonitor::global())))
        .with(WorkerLog(Arc::clone(&post)));
    // It fails only when the program set one before.
    let _ = tracing::subscriber::set_global_default(subscriber);
    let (requests, received) = unbounded_channel();
    thread::spawn(move || {
        if read_requests(std::io::stdin().lock(), &requests) {
            // The app is gone.
            std::process::exit(0)
        }
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let ended = match runtime {
        Ok(runtime) => LocalSet::new()
            .block_on(&runtime, async { serve(make(), received, post).await })
            .map_err(|error| error.to_string()),
        Err(error) => Err(error.to_string()),
    };
    if let Err(error) = &ended {
        // With stderr gone nobody is there to read it.
        let _ = writeln!(std::io::stderr(), "[retrieval-worker] {error}");
    }
    let (written, is_written) = mpsc::channel();
    if last.send(Outgoing::Last(written)).is_ok() {
        // An app that reads nothing any more does not hold the process.
        let _ = is_written.recv_timeout(LAST_MESSAGES);
    }
    std::process::exit(i32::from(ended.is_err()))
}

/// Passes on what the app writes. True once the input ended, and false once the worker takes
/// no more: then it ends by itself, after its last messages.
fn read_requests(input: impl BufRead, requests: &UnboundedSender<ToWorkerMessage>) -> bool {
    for line in input.lines() {
        let Ok(line) = line else { break };
        // A line that is no message is dropped.
        if let Ok(message) = serde_json::from_str(&line)
            && requests.send(message).is_err()
        {
            return false;
        }
    }
    true
}

enum Outgoing {
    Message(FromWorkerMessage),
    /// Everything before it is written. Nothing follows.
    Last(mpsc::Sender<()>),
}

fn write_messages(messages: &mpsc::Receiver<Outgoing>) {
    for message in messages {
        let message = match message {
            Outgoing::Message(message) => message,
            Outgoing::Last(written) => {
                let _ = written.send(());
                return;
            }
        };
        let Ok(mut line) = serde_json::to_vec(&message) else {
            continue;
        };
        line.push(b'\n');
        let mut output = std::io::stdout().lock();
        // When the app is gone, so is this worker's input, and that ends it.
        let _ = output.write_all(&line).and_then(|()| output.flush());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use kangentic_database::write_transaction;

    use super::*;

    fn watching() -> Watching {
        let options = EventLoopWatchdogOptions::default();
        Watching::new(start_event_loop_watchdog(
            options,
            Arc::<LagMonitor>::clone(LagMonitor::global()),
        ))
    }

    /// What the original reports of a load that failed, and never its message. There is no file to tell of,
    /// because the extension is part of the program.
    #[test]
    fn a_vector_extension_that_does_not_load_is_reported_without_its_message() {
        let connection = Connection::open_in_memory().unwrap();
        let failed = connection
            .execute_batch("SELECT * FROM missing")
            .unwrap_err();
        assert_eq!(
            json!(vec_load_report(failed.into())),
            json!({
                "type": "handledError",
                "code": "sqlite_vec_load",
                "loadCause": "other",
                "errorName": "SqliteError",
                "errorCode": "SQLITE_ERROR",
            })
        );
    }

    /// The app starts the next worker without waiting for the end of the one before it.
    #[tokio::test]
    async fn a_worker_that_ends_late_leaves_the_next_one_what_it_set() {
        let connection = Connection::open_in_memory().unwrap();
        let own_thread = thread::current().id();
        let committed = Arc::new(AtomicUsize::new(0));
        let first = watching();
        let next = watching();
        let counting = Arc::clone(&committed);
        set_after_commit_hook(Some(Arc::new(move |_| {
            if thread::current().id() == own_thread {
                counting.fetch_add(1, Ordering::Relaxed);
            }
        })));
        let write = || write_transaction(&connection, |_| Ok::<_, rusqlite::Error>(())).unwrap();
        drop(first);
        write();
        assert_eq!(committed.load(Ordering::Relaxed), 1);
        drop(next);
        write();
        assert_eq!(committed.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn only_an_input_that_ended_ends_the_worker_from_its_reader() {
        let written = b"no message\n{\"type\":\"shutdown\"}\n";

        let (requests, mut received) = unbounded_channel();
        assert!(read_requests(&written[..], &requests));
        assert!(matches!(received.try_recv(), Ok(ToWorkerMessage::Shutdown)));
        assert!(received.try_recv().is_err());

        drop(received);
        assert!(!read_requests(&written[..], &requests));
    }
}
