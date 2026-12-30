//! The app's end of the embedding worker. The cases are those of the original's `embed-client.test.ts`. No process
//! starts: the test plays the worker.

use std::io;
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::commit_ceiling::{
    ProcessMemory, WORKER_COMMIT_CEILING_BYTES,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_retrieval_embedder::embedder::messages::{EmbedReply, EmbedRequest};
use kangentic_retrieval_embedder::embedder::{
    EmbedClient, EmbedClientParts, EmbedClients, EmbedWorkerClient as _, EmbedWorkerEvent,
    EmbedWorkerLauncher, EmbedWorkerProcess, HEAVY_IDLE_SHUTDOWN, IDLE_SHUTDOWN,
    StartedEmbedWorker, resolve_device_chain,
};
use kangentic_retrieval_index::types::{EmbedOptions, Embedder as _};
use kangentic_shared_content::retrieval::embedding_models::resolve_embedding_model;
use kangentic_shared_types::KnowledgeGraphAcceleration::{self, Auto, Cpu, Gpu};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;

type Vectors = Option<Vec<Vec<f32>>>;

struct FakeWorker {
    sent: Mutex<Vec<EmbedRequest>>,
    kills: AtomicUsize,
    events: UnboundedSender<EmbedWorkerEvent>,
    stderr: tokio::sync::Mutex<Option<DuplexStream>>,
}

impl EmbedWorkerProcess for FakeWorker {
    fn id(&self) -> Option<u32> {
        Some(4242)
    }

    fn send(&self, request: EmbedRequest) {
        self.sent.lock().unwrap().push(request);
    }

    fn kill(&self) {
        self.kills.fetch_add(1, Ordering::Relaxed);
    }
}

/// Lets every task that can go on do so.
async fn settle() {
    for _ in 0..40 {
        tokio::task::yield_now().await;
    }
}

/// Lets the time pass, one timer after the other.
async fn advance(time: Duration) {
    settle().await;
    tokio::time::sleep(time).await;
    settle().await;
}

const MILLISECOND: Duration = Duration::from_millis(1);

impl FakeWorker {
    async fn says(&self, reply: EmbedReply) {
        let _ = self.events.send(EmbedWorkerEvent::Reply(reply));
        settle().await;
    }

    async fn is_ready(&self) {
        let device = "cpu".to_owned();
        self.says(EmbedReply::Ready { device }).await;
    }

    async fn cannot_load(&self) {
        let message = "Error: C:\\Users\\dev\\models\\test-model is not there".to_owned();
        self.says(EmbedReply::Error { id: None, message }).await;
    }

    async fn exits(&self, code: Option<i64>) {
        let _ = self.events.send(EmbedWorkerEvent::Exited(code));
        settle().await;
    }

    fn requests(&self) -> Vec<(u64, Vec<String>, bool)> {
        let sent = self.sent.lock().unwrap();
        sent.iter()
            .filter_map(|request| match request {
                EmbedRequest::Embed {
                    id,
                    texts,
                    is_query,
                } => Some((*id, texts.clone(), *is_query)),
                _ => None,
            })
            .collect()
    }

    /// Answers the newest request.
    async fn answers(&self, value: f32) {
        let id = self.requests().last().unwrap().0;
        let vectors = vec![vec![value]];
        self.says(EmbedReply::Result { id, vectors }).await;
    }

    fn kills(&self) -> usize {
        self.kills.load(Ordering::Relaxed)
    }
}

/// Everything outside the client.
struct Outside {
    workers: Mutex<Vec<Arc<FakeWorker>>>,
    failing_launches: AtomicUsize,
    now: AtomicI64,
    committed_kilobytes: AtomicU64,
    /// The crashes and reports, as analytics and the error reports get them.
    crashes: Mutex<Vec<Value>>,
    crash_reports: Mutex<Vec<HandledError>>,
    init_reports: Mutex<Vec<Value>>,
}

struct Outer(Arc<Outside>);

impl EmbedWorkerLauncher for Outer {
    fn launch(&self) -> io::Result<StartedEmbedWorker> {
        let failing = self.0.failing_launches.load(Ordering::Relaxed);
        if failing > 0 {
            self.0
                .failing_launches
                .store(failing - 1, Ordering::Relaxed);
            return Err(io::Error::other("spawn ENOENT"));
        }
        let (events, received) = unbounded_channel();
        let (stderr, reader) = tokio::io::duplex(16 * 1024);
        let worker = Arc::new(FakeWorker {
            sent: Mutex::default(),
            kills: AtomicUsize::new(0),
            events,
            stderr: tokio::sync::Mutex::new(Some(stderr)),
        });
        self.0.workers.lock().unwrap().push(Arc::clone(&worker));
        Ok(StartedEmbedWorker {
            process: worker,
            events: received,
            stderr: Some(Box::new(reader)),
        })
    }
}

impl Clock for Outer {
    fn now_ms(&self) -> i64 {
        self.0.now.load(Ordering::Relaxed)
    }
}

impl ProcessMemory for Outer {
    fn private_kilobytes(&self, pid: u32) -> Option<u64> {
        assert_eq!(pid, 4242);
        Some(self.0.committed_kilobytes.load(Ordering::Relaxed))
    }
}

impl Telemetry for Outer {
    fn track_event(&self, _name: &str, properties: Map<String, Value>) {
        self.0
            .crashes
            .lock()
            .unwrap()
            .push(Value::Object(properties));
    }

    fn report_handled_error(&self, report: HandledError) {
        self.0.crash_reports.lock().unwrap().push(report);
    }

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for Outer {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        self.0.init_reports.lock().unwrap().push(json!({
            "message": error.error().message,
            "tags": details.tags.iter().collect::<std::collections::BTreeMap<_, _>>(),
            "contexts": details.contexts.len(),
            "fingerprint": details.fingerprint,
        }));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct Setup {
    outside: Arc<Outside>,
    clients: EmbedClients,
    client: EmbedClient,
}

const CEILING_KILOBYTES: u64 = WORKER_COMMIT_CEILING_BYTES / 1024;

fn setup_for(acceleration: KnowledgeGraphAcceleration) -> Setup {
    let outside = Arc::new(Outside {
        workers: Mutex::default(),
        failing_launches: AtomicUsize::new(0),
        now: AtomicI64::new(1_000),
        committed_kilobytes: AtomicU64::new(1_000),
        crashes: Mutex::default(),
        crash_reports: Mutex::default(),
        init_reports: Mutex::default(),
    });
    let outer = || Arc::new(Outer(Arc::clone(&outside)));
    let clients = EmbedClients::new(EmbedClientParts {
        launcher: outer(),
        telemetry: outer(),
        crash_run: Arc::default(),
        clock: outer(),
        memory: outer(),
        reports: outer(),
        models_dir: "models".into(),
        library_dir: "library".into(),
        home_directory: "/home/dev".to_owned(),
        platform: Platform::Windows,
        is_packaged: true,
    });
    let client = clients.client(resolve_embedding_model(Some("bge-small")), acceleration);
    Setup {
        outside,
        clients,
        client,
    }
}

fn setup() -> Setup {
    setup_for(Auto)
}

impl Setup {
    fn starts(&self) -> usize {
        self.outside.workers.lock().unwrap().len()
    }

    fn worker(&self) -> Arc<FakeWorker> {
        Arc::clone(self.outside.workers.lock().unwrap().last().unwrap())
    }

    /// A question, on its way when this returns.
    fn asks(&self, text: &str, timeout_ms: Option<u64>) -> JoinHandle<Vectors> {
        let options = EmbedOptions {
            timeout_ms,
            is_query: true,
        };
        let answer = self.client.embed(vec![text.to_owned()], options);
        tokio::spawn(async move { answer.await.unwrap() })
    }

    fn embeds_in_background(&self, text: &str) -> JoinHandle<Vectors> {
        let answer = self.client.embed_in_background(vec![text.to_owned()]);
        tokio::spawn(async move { answer.await.unwrap() })
    }

    /// Serves one question with a worker of its own, or the one that runs.
    async fn serves_one(&self) -> Arc<FakeWorker> {
        let answer = self.asks("x", None);
        let worker = self.worker();
        worker.is_ready().await;
        worker.answers(0.1).await;
        assert_eq!(answer.await.unwrap(), Some(vec![vec![0.1]]));
        worker
    }

    async fn crashes_once(&self) {
        let answer = self.asks("x", None);
        let worker = self.worker();
        worker.is_ready().await;
        worker.exits(Some(1)).await;
        assert_eq!(answer.await.unwrap(), None);
    }

    fn passes(&self, ms: i64) {
        self.outside.now.fetch_add(ms, Ordering::Relaxed);
    }
}

#[tokio::test(start_paused = true)]
async fn no_text_needs_no_worker() {
    let setup = setup();
    let answer = setup.client.embed(Vec::new(), EmbedOptions::default());
    assert_eq!(answer.await, Ok(Some(Vec::new())));
    assert_eq!(setup.starts(), 0);
}

#[tokio::test(start_paused = true)]
async fn starts_and_loads_the_worker_and_passes_its_vectors_on() {
    let setup = setup();
    let answer = setup.asks("hello", None);
    let worker = setup.worker();
    // On its way before the caller waits.
    let init = serde_json::to_value(&worker.sent.lock().unwrap()[0]).unwrap();
    assert_eq!(
        init,
        json!({
            "type": "init",
            "modelId": "Xenova/bge-small-en-v1.5",
            "modelDir": "models",
            "libraryDir": "library",
            "dtype": "q8",
            "pooling": "cls",
            "queryPrefix": "Represent this sentence for searching relevant passages: ",
            "devices": ["dml", "cpu"],
        })
    );
    assert_eq!(setup.client.active_device(), None);
    worker.is_ready().await;
    assert_eq!(setup.client.active_device().as_deref(), Some("cpu"));
    assert_eq!(worker.requests(), [(1, vec!["hello".to_owned()], true)]);
    worker.answers(0.25).await;
    assert_eq!(answer.await.unwrap(), Some(vec![vec![0.25]]));

    let batch = setup.embeds_in_background("passage");
    settle().await;
    assert_eq!(worker.requests()[1], (2, vec!["passage".to_owned()], false));
    let message = "Error: x".to_owned();
    worker
        .says(EmbedReply::Error {
            id: Some(2),
            message,
        })
        .await;
    assert_eq!(batch.await.unwrap(), None);
    assert_eq!(setup.starts(), 1);
    assert!(setup.outside.init_reports.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_model_that_does_not_load_is_reported_once_and_never_tried_again() {
    let setup = setup();
    let answer = setup.asks("x", None);
    setup.worker().cannot_load().await;
    setup.worker().cannot_load().await;
    assert_eq!(answer.await.unwrap(), None);
    // Kept from the original: the worker stays, and gives everyone this answer.
    assert_eq!(setup.asks("again", None).await.unwrap(), None);
    assert_eq!(setup.starts(), 1);
    assert!(!setup.client.is_crashed());

    // Another client is still the same run.
    let other = setup
        .clients
        .client(resolve_embedding_model(Some("granite-r2")), Cpu);
    let answer = other.embed(vec!["x".to_owned()], EmbedOptions::default());
    setup.worker().cannot_load().await;
    assert_eq!(answer.await, Ok(None));
    assert_eq!(setup.starts(), 2);

    let reports = setup.outside.init_reports.lock().unwrap();
    assert_eq!(
        *reports,
        [json!({
            "message": "Handled embed_worker failure: EmbedWorkerInitError",
            "tags": { "error_name": "EmbedWorkerInitError", "source": "embed_worker", "stage": "init" },
            "contexts": 0,
            "fingerprint": ["embed-worker", "init"],
        })]
    );
}

#[tokio::test(start_paused = true)]
async fn a_request_ends_at_its_limit() {
    let setup = setup();
    let answer = setup.asks("x", Some(10));
    setup.worker().is_ready().await;
    advance(MILLISECOND * 9).await;
    assert!(!answer.is_finished());
    advance(MILLISECOND).await;
    assert_eq!(answer.await.unwrap(), None);
    // An answer that comes later is dropped.
    setup.worker().answers(0.1).await;

    let answer = setup.asks("x", None);
    settle().await;
    advance(Duration::from_millis(29_999)).await;
    assert!(!answer.is_finished());
    advance(MILLISECOND).await;
    assert_eq!(answer.await.unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn turns_a_request_away_when_64_wait() {
    let setup = setup();
    let waiting: Vec<_> = (0..64).map(|_| setup.asks("text", Some(5_000))).collect();
    setup.worker().is_ready().await;
    assert_eq!(setup.worker().requests().len(), 64);
    assert_eq!(setup.asks("one more", None).await.unwrap(), None);
    assert_eq!(setup.starts(), 1);
    setup.client.dispose();
    for answer in waiting {
        assert_eq!(answer.await.unwrap(), None);
    }
}

#[tokio::test(start_paused = true)]
async fn gives_up_after_three_crashes_until_it_was_quiet_for_a_while() {
    let setup = setup();
    setup.crashes_once().await;
    // Not again at once.
    assert_eq!(setup.asks("soon", None).await.unwrap(), None);
    assert_eq!(setup.starts(), 1);
    assert!(!setup.client.is_crashed());
    for _ in 0..2 {
        setup.passes(20_000);
        setup.crashes_once().await;
    }
    setup.passes(20_000);
    assert!(setup.client.is_crashed());
    assert_eq!(setup.asks("again", None).await.unwrap(), None);
    setup.client.prewarm().await;
    assert_eq!(setup.starts(), 3);

    setup.passes(5 * 60_000);
    assert!(!setup.client.is_crashed());
    setup.serves_one().await;
    assert_eq!(setup.starts(), 4);
}

#[tokio::test(start_paused = true)]
async fn dispose_ends_everything_at_once() {
    let setup = setup();
    let warming = tokio::spawn(setup.client.prewarm());
    let batch = setup.embeds_in_background("x");
    settle().await;
    setup.client.dispose();
    settle().await;
    // Not at the end of the time a model has to load.
    assert!(warming.is_finished() && batch.is_finished());
    assert_eq!(batch.await.unwrap(), None);
    let worker = setup.worker();
    assert_eq!(worker.kills(), 1);
    assert_eq!(
        *worker.sent.lock().unwrap().last().unwrap(),
        EmbedRequest::Shutdown
    );
    worker.exits(None).await;
    assert!(setup.outside.crashes.lock().unwrap().is_empty());
    assert_eq!(setup.asks("later", None).await.unwrap(), None);
    setup.client.prewarm().await;
    assert_eq!(setup.starts(), 1);
}

#[tokio::test(start_paused = true)]
async fn forgets_the_device_of_a_worker_that_is_gone() {
    let setup = setup_for(Cpu);
    let answer = setup.asks("x", None);
    setup.worker().is_ready().await;
    assert_eq!(setup.client.active_device().as_deref(), Some("cpu"));
    setup.worker().exits(Some(1)).await;
    assert_eq!(setup.client.active_device(), None);
    assert_eq!(answer.await.unwrap(), None);
    assert_eq!(setup.outside.crashes.lock().unwrap().len(), 1);

    setup.passes(20_000);
    setup.serves_one().await;
    advance(IDLE_SHUTDOWN).await;
    // Before its exit is known.
    assert_eq!(setup.worker().kills(), 1);
    assert_eq!(setup.client.active_device(), None);
}

#[tokio::test(start_paused = true)]
async fn lets_go_of_an_idle_worker_and_never_takes_it_for_a_crash() {
    let setup = setup();
    let mut workers = Vec::new();
    for _ in 0..4 {
        let worker = setup.serves_one().await;
        advance(IDLE_SHUTDOWN - MILLISECOND).await;
        assert_eq!(worker.kills(), 0);
        advance(MILLISECOND).await;
        assert_eq!(worker.kills(), 1);
        workers.push(worker);
    }
    assert_eq!(setup.starts(), 4);

    // Their exits come late, in any order, and while another worker has a request.
    let answer = setup.asks("y", None);
    let live = setup.worker();
    live.is_ready().await;
    for worker in workers.iter().rev() {
        worker.exits(Some(1)).await;
    }
    live.answers(0.9).await;
    assert_eq!(answer.await.unwrap(), Some(vec![vec![0.9]]));
    assert_eq!(setup.starts(), 5);
    assert!(setup.outside.crashes.lock().unwrap().is_empty());

    // Its own exit is a crash.
    live.exits(Some(1)).await;
    assert_eq!(setup.outside.crashes.lock().unwrap().len(), 1);
    assert_eq!(
        setup.client.crash_reason().as_deref(),
        Some("exited with code 1")
    );
}

#[tokio::test(start_paused = true)]
async fn a_request_starts_the_idle_wait_again() {
    let setup = setup();
    let worker = setup.serves_one().await;
    advance(IDLE_SHUTDOWN - MILLISECOND).await;
    let answer = setup.asks("again", None);
    // No wait runs while the request does.
    advance(MILLISECOND * 2).await;
    assert_eq!(worker.kills(), 0);
    worker.answers(0.4).await;
    assert_eq!(answer.await.unwrap(), Some(vec![vec![0.4]]));
    advance(IDLE_SHUTDOWN - MILLISECOND).await;
    assert_eq!(worker.kills(), 0);
    advance(MILLISECOND).await;
    assert_eq!(worker.kills(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_held_worker_stays() {
    let setup = setup();
    let worker = setup.serves_one().await;
    setup.client.set_warm_hold(true);
    advance(IDLE_SHUTDOWN * 2).await;
    assert_eq!(worker.kills(), 0);
    setup.client.set_warm_hold(false);
    advance(IDLE_SHUTDOWN - Duration::from_secs(60)).await;
    // Letting go again does not start the wait over.
    setup.client.set_warm_hold(false);
    assert_eq!(worker.kills(), 0);
    advance(Duration::from_secs(60)).await;
    assert_eq!(worker.kills(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_hold_without_a_worker_starts_no_wait() {
    let setup = setup();
    setup.client.set_warm_hold(true);
    setup.client.set_warm_hold(false);
    advance(IDLE_SHUTDOWN * 2).await;
    assert_eq!(setup.starts(), 0);
    setup.crashes_once().await;
    assert_eq!(setup.outside.crashes.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn prewarm_loads_a_worker_that_still_ends_when_idle() {
    let setup = setup();
    let warming = tokio::spawn(setup.client.prewarm());
    settle().await;
    assert!(!warming.is_finished());
    let worker = setup.worker();
    worker.is_ready().await;
    warming.await.unwrap();
    setup.client.prewarm().await;
    assert_eq!(setup.starts(), 1);
    assert!(worker.requests().is_empty());
    advance(IDLE_SHUTDOWN).await;
    assert_eq!(worker.kills(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_question_gives_up_on_a_model_that_loads_and_the_next_one_finds_it() {
    let setup = setup();
    let first = setup.asks("first", Some(400));
    let idle = tokio::spawn(setup.client.wait_for_interactive_idle());
    advance(MILLISECOND * 399).await;
    assert!(!first.is_finished() && !idle.is_finished());
    advance(MILLISECOND).await;
    assert_eq!(first.await.unwrap(), None);
    idle.await.unwrap();

    let second = setup.asks("second", Some(400));
    let worker = setup.worker();
    worker.is_ready().await;
    assert_eq!(worker.requests(), [(1, vec!["second".to_owned()], true)]);
    worker.answers(0.2).await;
    assert_eq!(second.await.unwrap(), Some(vec![vec![0.2]]));
    assert_eq!(setup.starts(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_worker_nobody_waited_for_ends_when_idle() {
    let setup = setup();
    let answer = setup.asks("x", Some(400));
    advance(MILLISECOND * 400).await;
    assert_eq!(answer.await.unwrap(), None);
    setup.worker().is_ready().await;
    advance(IDLE_SHUTDOWN).await;
    assert_eq!(setup.worker().kills(), 1);
}

/// Not in the original's tests: what its code does with a model that takes too long to load.
#[tokio::test(start_paused = true)]
async fn a_worker_that_is_ready_too_late_answers_nobody_until_it_ends() {
    let setup = setup();
    let batch = setup.embeds_in_background("x");
    advance(Duration::from_millis(119_999)).await;
    assert!(!batch.is_finished());
    advance(MILLISECOND).await;
    assert_eq!(batch.await.unwrap(), None);
    let worker = setup.worker();
    worker.is_ready().await;
    assert_eq!(setup.client.active_device().as_deref(), Some("cpu"));
    assert_eq!(setup.asks("x", None).await.unwrap(), None);
    advance(IDLE_SHUTDOWN).await;
    assert_eq!(worker.kills(), 1);
    setup.serves_one().await;
    assert_eq!(setup.starts(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_worker_with_too_much_memory_ends_sooner() {
    for (kilobytes_at_first, kilobytes_later, ends_at) in [
        (CEILING_KILOBYTES + 1, 0, HEAVY_IDLE_SHUTDOWN),
        (0, CEILING_KILOBYTES + 1, HEAVY_IDLE_SHUTDOWN),
        // Exactly at the limit is not over it.
        (CEILING_KILOBYTES, CEILING_KILOBYTES, IDLE_SHUTDOWN),
    ] {
        let setup = setup();
        let committed = &setup.outside.committed_kilobytes;
        committed.store(kilobytes_at_first, Ordering::Relaxed);
        setup.client.set_warm_hold(true);
        let worker = setup.serves_one().await;
        advance(HEAVY_IDLE_SHUTDOWN * 3).await;
        assert_eq!(worker.kills(), 0);
        setup.client.set_warm_hold(false);
        committed.store(kilobytes_later, Ordering::Relaxed);
        advance(HEAVY_IDLE_SHUTDOWN - MILLISECOND).await;
        assert_eq!(worker.kills(), 0);
        advance(MILLISECOND).await;
        if ends_at > HEAVY_IDLE_SHUTDOWN {
            assert_eq!(worker.kills(), 0);
            advance(ends_at - HEAVY_IDLE_SHUTDOWN).await;
        }
        assert_eq!(worker.kills(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn waits_for_questions_and_not_for_the_background() {
    let setup = setup();
    setup.client.wait_for_interactive_idle().await;
    let batch = setup.embeds_in_background("batch");
    setup.client.wait_for_interactive_idle().await;
    let question = setup.asks("question", None);
    // Also while the model still loads.
    let idle = tokio::spawn(setup.client.wait_for_interactive_idle());
    settle().await;
    assert!(!idle.is_finished());
    let worker = setup.worker();
    worker.is_ready().await;
    assert!(!idle.is_finished());
    let (id, _, _) = worker
        .requests()
        .into_iter()
        .find(|(_, _, is_query)| *is_query)
        .unwrap();
    let vectors = vec![vec![0.3]];
    worker.says(EmbedReply::Result { id, vectors }).await;
    idle.await.unwrap();
    assert_eq!(question.await.unwrap(), Some(vec![vec![0.3]]));
    assert!(!batch.is_finished());
}

#[tokio::test(start_paused = true)]
async fn says_what_the_worker_printed_before_it_crashed() {
    let setup = setup();
    let answer = setup.asks("x", None);
    let worker = setup.worker();
    let mut stderr = worker.stderr.lock().await.take().unwrap();
    stderr
        .write_all(b"Error: Cannot find module 'onnxruntime-common'\nRequire stack:\n")
        .await
        .unwrap();
    settle().await;
    worker.exits(Some(1)).await;
    assert_eq!(answer.await.unwrap(), None);
    assert_eq!(
        setup.client.crash_reason().as_deref(),
        Some("exited with code 1: Error: Cannot find module 'onnxruntime-common'")
    );
    assert!(!setup.client.has_load_failed());
}

#[tokio::test(start_paused = true)]
async fn a_library_that_does_not_load_is_not_tried_again_in_this_run() {
    let setup = setup();
    let answer = setup.asks("x", None);
    let worker = setup.worker();
    let mut stderr = worker.stderr.lock().await.take().unwrap();
    stderr
        .write_all(
            b"Error: The specified module could not be found.\n  code: 'ERR_DLOPEN_FAILED'\n",
        )
        .await
        .unwrap();
    drop(stderr);
    settle().await;
    worker.exits(Some(1)).await;
    assert_eq!(answer.await.unwrap(), None);
    let reason = "exited with code 1: Error: The specified module could not be found.";
    for wait in [0, 30_000, 10 * 60_000] {
        setup.passes(wait);
        assert!(setup.client.is_crashed() && setup.client.has_load_failed());
        assert_eq!(setup.asks("x", None).await.unwrap(), None);
    }
    setup.client.prewarm().await;

    let rebuilt = setup.clients.client(resolve_embedding_model(None), Cpu);
    let answer = rebuilt.embed(vec!["x".to_owned()], EmbedOptions::default());
    assert_eq!(answer.await, Ok(None));
    assert!(rebuilt.is_crashed() && rebuilt.has_load_failed());
    assert_eq!(rebuilt.crash_reason().as_deref(), Some(reason));
    assert_eq!(setup.starts(), 1);

    let reports = setup.outside.crash_reports.lock().unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].message,
        "kangentic-embeddings worker could not load a native module (ERR_DLOPEN_FAILED)"
    );
}

#[tokio::test(start_paused = true)]
async fn a_start_that_fails_is_one_crash() {
    let setup = setup();
    setup.outside.failing_launches.store(1, Ordering::Relaxed);
    assert_eq!(setup.asks("x", None).await.unwrap(), None);
    assert!(!setup.client.is_crashed());
    let crashes = setup.outside.crashes.lock().unwrap().clone();
    assert_eq!(crashes.len(), 1);
    assert_eq!(crashes[0]["cause"], "fork_failed");
}

#[tokio::test(start_paused = true)]
async fn a_worker_that_is_gone_as_its_model_loads_is_asked_nothing() {
    let setup = setup();
    let answer = setup.asks("x", None);
    settle().await;
    let worker = setup.worker();
    // Both arrive before the waiting request runs again.
    let device = "cpu".to_owned();
    let _ = worker
        .events
        .send(EmbedWorkerEvent::Reply(EmbedReply::Ready { device }));
    let _ = worker.events.send(EmbedWorkerEvent::Exited(Some(1)));
    assert_eq!(answer.await.unwrap(), None);
    assert_eq!(worker.requests(), []);
}

#[tokio::test(start_paused = true)]
async fn a_worker_that_was_let_go_of_cannot_say_it_is_ready() {
    let setup = setup();
    let worker = setup.serves_one().await;
    advance(IDLE_SHUTDOWN).await;
    assert_eq!(worker.kills(), 1);
    worker.is_ready().await;
    assert_eq!(setup.client.active_device(), None);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_is_gone_stops_listening_to_its_worker() {
    let setup = setup();
    let worker = setup.serves_one().await;
    let events = worker.events.clone();
    drop(setup.client);
    drop(setup.clients);
    worker.is_ready().await;
    assert!(events.is_closed());
}

#[tokio::test(start_paused = true)]
async fn a_client_answers_with_the_facts_of_its_model() {
    let setup = setup();
    let model = resolve_embedding_model(Some("bge-small"));
    assert_eq!(setup.client.dimensions(), 384);
    assert_eq!(setup.client.model_tag(), model.model_tag);
    assert!((setup.client.noise_floor() - model.noise_floor).abs() < f64::EPSILON);
    assert!(setup.client.noise_floor() > 0.0);
    assert_eq!(setup.starts(), 0);
}

#[test]
fn prefers_the_graphics_card() {
    let chains = [Cpu, Auto, Gpu].map(|acceleration| {
        [Platform::Windows, Platform::MacOs, Platform::Linux]
            .map(|platform| resolve_device_chain(acceleration, platform))
    });
    let (cpu, dml, webgpu) = (vec!["cpu"], vec!["dml", "cpu"], vec!["webgpu", "cpu"]);
    assert_eq!(chains[0], [cpu.clone(), cpu.clone(), cpu]);
    assert_eq!(chains[1], [dml.clone(), webgpu.clone(), webgpu.clone()]);
    assert_eq!(chains[2], [dml, webgpu.clone(), webgpu]);
}
