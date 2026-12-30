//! A worker that is no process. The test reads what it was sent and says what it answers.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_transcription::client::{
    ClientParts, DictationClient, RestartPolicy, StartedWorker, WorkerEvent, WorkerLauncher,
    WorkerMemory, WorkerProcess, WorkerRun, WorkerStderr,
};
use kangentic_transcription::messages::{WorkerReply, WorkerRequest};
use tokio::sync::mpsc;

pub const CEILING: u64 = 1_610_612_736;
pub const HEAVY_IDLE: Duration = Duration::from_secs(120);
pub const PROCESS_ID: u32 = 4242;

pub struct FakeWorker {
    sent: Mutex<Vec<WorkerRequest>>,
    kills: AtomicUsize,
    events: mpsc::UnboundedSender<WorkerEvent>,
    answers_loads: Arc<AtomicBool>,
}

impl FakeWorker {
    pub async fn says(&self, reply: WorkerReply) {
        self.events.send(WorkerEvent::Reply(reply)).unwrap();
        settle().await;
    }

    /// Whether the client still takes what this worker says.
    pub fn is_listened_to(&self) -> bool {
        !self.events.is_closed()
    }

    pub async fn exits(&self, code: Option<i64>) {
        // The client stops listening to a worker it ended, once that has exited.
        let _ = self.events.send(WorkerEvent::Exited(code));
        settle().await;
    }

    pub async fn answers(&self, text: Option<&str>) {
        let (id, text) = (self.last_id(), text.map(str::to_owned));
        self.says(WorkerReply::Result { id, text }).await;
    }

    pub async fn refuses(&self, message: &str) {
        let (id, message) = (self.last_id(), message.to_owned());
        self.says(WorkerReply::Error { id, message }).await;
    }

    pub async fn hears(&self, dictation_session_id: &str, text: &str) {
        self.says(WorkerReply::Partial {
            dictation_session_id: dictation_session_id.to_owned(),
            text: text.to_owned(),
        })
        .await;
    }

    pub fn sent(&self) -> Vec<WorkerRequest> {
        self.sent.lock().unwrap().clone()
    }

    pub fn kills(&self) -> usize {
        self.kills.load(Ordering::SeqCst)
    }

    fn last_id(&self) -> u64 {
        let sent = self.sent();
        sent.iter().rev().find_map(id_of).unwrap()
    }
}

fn id_of(request: &WorkerRequest) -> Option<u64> {
    match request {
        WorkerRequest::CreateSession { id, .. }
        | WorkerRequest::Finalize { id, .. }
        | WorkerRequest::Prewarm { id, .. } => Some(*id),
        _ => None,
    }
}

impl WorkerProcess for FakeWorker {
    fn id(&self) -> Option<u32> {
        Some(PROCESS_ID)
    }

    fn send(&self, request: WorkerRequest) {
        if self.answers_loads.load(Ordering::SeqCst)
            && matches!(
                request,
                WorkerRequest::CreateSession { .. } | WorkerRequest::Prewarm { .. }
            )
        {
            let id = id_of(&request).unwrap();
            let _ = self
                .events
                .send(WorkerEvent::Reply(WorkerReply::Result { id, text: None }));
        }
        self.sent.lock().unwrap().push(request);
    }

    fn kill(&self) {
        self.kills.fetch_add(1, Ordering::SeqCst);
    }
}

/// Everything outside the client. The tests change it as they go.
#[derive(Default)]
pub struct World {
    workers: Mutex<Vec<Arc<FakeWorker>>>,
    /// Answers each load at once, so a test about something else need not.
    pub answers_loads: Arc<AtomicBool>,
    pub refuses_start: AtomicBool,
    pub cannot_launch: AtomicBool,
    pub failed_starts: AtomicUsize,
    pub crashes: Arc<Mutex<Vec<Option<i64>>>>,
    pub committed_bytes: Arc<Mutex<Option<u64>>>,
    pub watchdog: Arc<Watchdog>,
    /// Whether a started worker has an error output.
    pub has_stderr: AtomicBool,
    /// How many error outputs were taken to be read.
    pub captured: Arc<AtomicUsize>,
}

#[derive(Default)]
pub struct Watchdog {
    pub held_lines: AtomicUsize,
    pub not_scheduled_lines: AtomicUsize,
}

impl World {
    pub fn client(self: &Arc<Self>) -> DictationClient {
        let committed_bytes = Arc::clone(&self.committed_bytes);
        DictationClient::new(ClientParts {
            launcher: Arc::<Self>::clone(self),
            policy: Arc::<Self>::clone(self),
            memory: WorkerMemory {
                committed_bytes: Box::new(move |id| {
                    assert_eq!(id, PROCESS_ID);
                    *committed_bytes.lock().unwrap()
                }),
                ceiling_bytes: CEILING,
                heavy_idle_limit: HEAVY_IDLE,
            },
        })
    }

    pub fn started(&self) -> usize {
        self.workers.lock().unwrap().len()
    }

    /// The worker that was started last.
    pub fn worker(&self) -> Arc<FakeWorker> {
        Arc::clone(self.workers.lock().unwrap().last().unwrap())
    }
}

impl WorkerLauncher for World {
    fn launch(&self) -> io::Result<StartedWorker> {
        if self.cannot_launch.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::NotFound.into());
        }
        // The real one starts tasks, which panics outside a runtime.
        let _ = tokio::runtime::Handle::current();
        let (events, received) = mpsc::unbounded_channel();
        let worker = Arc::new(FakeWorker {
            sent: Mutex::default(),
            kills: AtomicUsize::new(0),
            events,
            answers_loads: Arc::clone(&self.answers_loads),
        });
        self.workers.lock().unwrap().push(Arc::clone(&worker));
        Ok(StartedWorker {
            process: worker,
            events: received,
            stderr: self
                .has_stderr
                .load(Ordering::SeqCst)
                .then(|| Box::new(tokio::io::empty()) as WorkerStderr),
        })
    }
}

impl RestartPolicy for World {
    fn is_exhausted(&self) -> bool {
        self.crashes.lock().unwrap().len() >= 3
    }

    fn may_start(&self) -> bool {
        !self.refuses_start.load(Ordering::SeqCst)
    }

    fn last_crash(&self) -> Option<String> {
        let code = (*self.crashes.lock().unwrap().last()?)?;
        Some(format!("exited with code {code}"))
    }

    fn start_failed(&self) {
        self.failed_starts.fetch_add(1, Ordering::SeqCst);
    }

    fn begin_run(&self) -> Arc<dyn WorkerRun> {
        Arc::new(FakeRun {
            crashes: Arc::clone(&self.crashes),
            watchdog: Arc::clone(&self.watchdog),
            captured: Arc::clone(&self.captured),
        })
    }
}

struct FakeRun {
    crashes: Arc<Mutex<Vec<Option<i64>>>>,
    watchdog: Arc<Watchdog>,
    captured: Arc<AtomicUsize>,
}

impl WorkerRun for FakeRun {
    fn capture_stderr(&self, _stderr: WorkerStderr) {
        self.captured.fetch_add(1, Ordering::SeqCst);
    }

    fn held_lines(&self) -> usize {
        self.watchdog.held_lines.load(Ordering::SeqCst)
    }

    fn not_scheduled_lines(&self) -> usize {
        self.watchdog.not_scheduled_lines.load(Ordering::SeqCst)
    }

    fn crashed(&self, exit_code: Option<i64>) {
        self.crashes.lock().unwrap().push(exit_code);
    }
}

/// Lets every task that can go on do so.
pub async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// Lets `time` pass on the test's clock, with every timer in it at its own moment.
pub async fn pass(time: Duration) {
    tokio::time::sleep(time).await;
    settle().await;
}
