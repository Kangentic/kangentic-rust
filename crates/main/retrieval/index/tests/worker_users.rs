//! What the app asks of the search worker in the background: the cases of the original's
//! `checkpoint-driver.test.ts` and `graph-facade.test.ts`. The test plays the worker's side.

#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_config::outside::Later;
use kangentic_retrieval_index::calls::{CallError, CallTimeout, RetrievalCalls};
use kangentic_retrieval_index::checkpoint_driver::{
    CHECKPOINT_INTERVAL, CheckpointDatabases, CheckpointDriver,
};
use kangentic_retrieval_index::graph_facade::GraphService;
use kangentic_retrieval_index::retrieval_client::{
    RetrievalEvent, RetrievalEvents, RetrievalListener,
};
use kangentic_shared_content::retrieval::index_summary::{NO_SUMMARY_ACTIVITY, SummaryActivity};
use kangentic_shared_types::{
    KnowledgeGraphBuildProgress, KnowledgeGraphSummaryCountsState, Number, SummaryChoice,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

type Answer = Result<Value, CallError>;

/// Answers each call the same, or when the test says so.
struct Worker {
    answer: Mutex<Answer>,
    waits_for: Mutex<Option<oneshot::Receiver<()>>>,
    calls: Mutex<Vec<(&'static str, Value, CallTimeout)>>,
    listeners: Mutex<Vec<RetrievalListener>>,
}

impl Worker {
    fn new(answer: Answer) -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(answer),
            waits_for: Mutex::default(),
            calls: Mutex::default(),
            listeners: Mutex::default(),
        })
    }

    fn answers(&self, answer: Answer) {
        *self.answer.lock().unwrap() = answer;
    }

    fn tells(&self, event: &RetrievalEvent) {
        let listeners = self.listeners.lock().unwrap().clone();
        for listener in listeners {
            listener(event);
        }
    }

    fn calls(&self) -> Vec<(&'static str, Value, CallTimeout)> {
        self.calls.lock().unwrap().clone()
    }

    fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl RetrievalCalls for Worker {
    fn send(&self, method: &'static str, params: Value, timeout: CallTimeout) -> Later<Answer> {
        self.calls.lock().unwrap().push((method, params, timeout));
        let answer = self.answer.lock().unwrap().clone();
        let waits_for = self.waits_for.lock().unwrap().take();
        Box::pin(async move {
            if let Some(waits_for) = waits_for {
                let _ = waits_for.await;
            }
            answer
        })
    }

    fn notify_running(&self, _method: &'static str, _params: Value) {}

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

impl RetrievalEvents for Worker {
    fn listen(&self, listener: RetrievalListener) {
        self.listeners.lock().unwrap().push(listener);
    }
}

fn restarting() -> CallError {
    CallError::Unavailable("The retrieval worker is restarting".to_owned())
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

async fn advance(time: Duration) {
    settle().await;
    tokio::time::advance(time).await;
    settle().await;
}

#[derive(Default)]
struct OpenDatabases {
    ids: Mutex<Vec<String>>,
    limits: Mutex<Vec<Option<u32>>>,
}

impl CheckpointDatabases for OpenDatabases {
    fn open_project_ids(&self) -> Vec<String> {
        self.ids.lock().unwrap().clone()
    }

    fn set_wal_auto_checkpoint(&self, pages: Option<u32>) {
        self.limits.lock().unwrap().push(pages);
    }
}

fn driver(answer: Answer, ids: &[&str]) -> (Arc<Worker>, Arc<OpenDatabases>, CheckpointDriver) {
    let worker = Worker::new(answer);
    let databases = Arc::new(OpenDatabases::default());
    *databases.ids.lock().unwrap() = ids.iter().map(|&id| id.to_owned()).collect();
    let driver = CheckpointDriver::attach(
        Arc::clone(&worker) as _,
        &*worker,
        Arc::clone(&databases) as _,
        Handle::current(),
    );
    (worker, databases, driver)
}

#[tokio::test(start_paused = true)]
async fn has_the_worker_checkpoint_while_it_runs() {
    let (worker, databases, driver) = driver(Ok(json!([])), &["project-1", "project-2"]);
    worker.tells(&RetrievalEvent::Ready);
    assert_eq!(*databases.limits.lock().unwrap(), [Some(0)]);
    assert_eq!(worker.call_count(), 0);

    advance(CHECKPOINT_INTERVAL).await;
    let params = json!({ "projectIds": ["project-1", "project-2"] });
    assert_eq!(
        worker.calls(),
        [("db.checkpoint", params, CallTimeout::Never)]
    );
    advance(CHECKPOINT_INTERVAL).await;
    assert_eq!(worker.call_count(), 2);

    // It is gone, so the app does it.
    worker.tells(&RetrievalEvent::Down);
    assert_eq!(*databases.limits.lock().unwrap(), [Some(0), None]);
    advance(CHECKPOINT_INTERVAL * 3).await;
    assert_eq!(worker.call_count(), 2);

    worker.tells(&RetrievalEvent::Ready);
    driver.stop();
    advance(CHECKPOINT_INTERVAL * 3).await;
    assert_eq!(worker.call_count(), 2);
}

#[tokio::test(start_paused = true)]
async fn starts_the_time_over_with_each_worker() {
    let (worker, _databases, _driver) = driver(Ok(json!([])), &["project-1"]);
    worker.tells(&RetrievalEvent::Ready);
    advance(CHECKPOINT_INTERVAL / 2).await;
    worker.tells(&RetrievalEvent::Ready);
    advance(CHECKPOINT_INTERVAL / 2).await;
    assert_eq!(worker.call_count(), 0);
    advance(CHECKPOINT_INTERVAL / 2).await;
    assert_eq!(worker.call_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn asks_for_one_checkpoint_at_a_time() {
    let (worker, _databases, _driver) = driver(Ok(json!([])), &["project-1"]);
    let (done, waits_for) = oneshot::channel();
    *worker.waits_for.lock().unwrap() = Some(waits_for);
    worker.tells(&RetrievalEvent::Ready);
    for _ in 0..4 {
        advance(CHECKPOINT_INTERVAL).await;
        assert_eq!(worker.call_count(), 1);
    }
    done.send(()).unwrap();
    advance(CHECKPOINT_INTERVAL).await;
    assert_eq!(worker.call_count(), 2);
}

#[tokio::test(start_paused = true)]
async fn asks_again_after_a_failure_and_not_for_nothing() {
    let (worker, databases, _driver) = driver(Err(restarting()), &["project-1"]);
    worker.tells(&RetrievalEvent::Ready);
    advance(CHECKPOINT_INTERVAL).await;
    advance(CHECKPOINT_INTERVAL).await;
    assert_eq!(worker.call_count(), 2);
    databases.ids.lock().unwrap().clear();
    advance(CHECKPOINT_INTERVAL).await;
    assert_eq!(worker.call_count(), 2);
}

const PROJECT_ID: &str = "project-1";

struct Map {
    worker: Arc<Worker>,
    service: GraphService,
    /// What the app heard, in order.
    heard: Arc<Mutex<Vec<String>>>,
}

impl Map {
    fn new(answer: Answer) -> Self {
        let worker = Worker::new(answer);
        let service = GraphService::new(Arc::clone(&worker) as _, &*worker, Handle::current());
        Self {
            worker,
            service,
            heard: Arc::default(),
        }
    }

    fn listen(&self) {
        let heard = Arc::clone(&self.heard);
        self.service.set_on_changed(Arc::new(move |project_id| {
            heard.lock().unwrap().push(format!("changed {project_id}"));
        }));
        let heard = Arc::clone(&self.heard);
        self.service
            .set_on_build_progress(Arc::new(move |project_id, progress| {
                let progress = serde_json::to_string(progress).unwrap();
                heard
                    .lock()
                    .unwrap()
                    .push(format!("{project_id} {progress}"));
            }));
    }

    fn heard(&self) -> Vec<String> {
        std::mem::take(&mut self.heard.lock().unwrap())
    }
}

fn first_build() -> Value {
    json!({ "pass": 3, "stage": "placing", "percent": 42 })
}

fn changed(project_id: &str) -> RetrievalEvent {
    RetrievalEvent::GraphChanged {
        project_id: project_id.to_owned(),
    }
}

#[tokio::test]
async fn passes_on_what_happens_to_a_map() {
    let map = Map::new(Ok(Value::Null));
    let progress = RetrievalEvent::GraphProgress {
        project_id: PROJECT_ID.to_owned(),
        progress: serde_json::from_value(first_build()).unwrap(),
    };
    // Nobody listens yet.
    map.worker.tells(&progress);
    map.worker.tells(&changed(PROJECT_ID));

    map.listen();
    map.worker.tells(&progress);
    assert_eq!(map.heard(), [format!("{PROJECT_ID} {}", first_build())]);
    map.worker.tells(&changed(PROJECT_ID));
    assert_eq!(map.heard(), ["changed project-1"]);
    map.service.notify_changed("project-2");
    assert_eq!(map.heard(), ["changed project-2"]);

    // Every map is read again after a restart.
    map.worker.tells(&RetrievalEvent::Respawned);
    assert!(map.heard().is_empty());
    map.service.set_project_ids(Arc::new(|| {
        vec!["project-a".to_owned(), "project-b".to_owned()]
    }));
    map.worker.tells(&RetrievalEvent::Ready);
    map.worker.tells(&RetrievalEvent::Respawned);
    assert_eq!(map.heard(), ["changed project-a", "changed project-b"]);

    // The last listener is the only one.
    map.service.set_on_changed(Arc::new(|_| {}));
    map.worker.tells(&changed(PROJECT_ID));
    assert!(map.heard().is_empty());
    assert_eq!(map.worker.call_count(), 0);
}

#[tokio::test]
async fn asks_for_a_map_to_be_built_again() {
    let map = Map::new(Ok(first_build()));
    let dimensions = Number::from(384_u32);
    let progress = map
        .service
        .mark_dirty(PROJECT_ID, "test-model", dimensions)
        .await;
    let expected: KnowledgeGraphBuildProgress = serde_json::from_value(first_build()).unwrap();
    assert_eq!(progress, Some(expected));

    // The setting is read at each call.
    let names_on = Arc::new(AtomicBool::new(true));
    let read = Arc::clone(&names_on);
    map.service
        .set_summary_names_on(Arc::new(move || read.load(Ordering::Relaxed)));
    for answer in [Ok(Value::Null), Err(restarting())] {
        map.worker.answers(answer);
        let progress = map
            .service
            .mark_dirty(PROJECT_ID, "test-model", dimensions)
            .await;
        assert_eq!(progress, None);
        names_on.store(false, Ordering::Relaxed);
    }
    let sent = |summary_names_on: bool| {
        let params = json!({ "projectId": PROJECT_ID, "modelTag": "test-model", "dimensions": 384,
                             "summaryNamesOn": summary_names_on });
        ("graph.refresh", params, CallTimeout::Interactive)
    };
    assert_eq!(map.worker.calls(), [sent(false), sent(true), sent(false)]);

    // Each is sent with the call, also when nobody waits for its answer.
    drop(map.service.mark_dirty(PROJECT_ID, "test-model", dimensions));
    drop(map.service.snapshot_wire(PROJECT_ID, "test-model", None));
    assert_eq!(map.worker.call_count(), 5);
}

#[tokio::test]
async fn asks_for_names_and_does_not_mind_a_failure() {
    let map = Map::new(Err(restarting()));
    map.service.set_summary_names_on(Arc::new(|| true));
    map.service.request_region_names(PROJECT_ID, true);
    settle().await;
    let params = json!({ "projectId": PROJECT_ID, "urgent": true, "summaryNamesOn": true });
    assert_eq!(
        map.worker.calls(),
        [("graph.requestRegionNames", params, CallTimeout::Interactive)]
    );
}

/// The worker's answer: its counts, and nothing of the app's scheduler.
fn wire(corpora: &Value, semantic_available: bool) -> Value {
    let none = json!({ "documents": 0, "chunks": 0, "tone": "neutral" });
    json!({
        "projectId": PROJECT_ID,
        "coverage": {
            "indexed": none, "sourceMissingButSearchable": none, "empty": none, "failed": none,
            "notYetIndexed": none, "totalDocumentsWithChunks": 0, "totalChunks": 0, "totalEmbeddedChunks": 0,
            "embeddedFraction": 0, "knownDocumentIdsMatched": 0,
        },
        "index": {
            "corpora": corpora,
            "summaries": { "written": 300, "finishedTasks": 412, "awaitingRewrite": 0, "writtenWith": [],
                           "skipped": 0, "state": "idle", "retryInMs": null, "choice": null },
            "storageBytes": 0,
        },
        "building": false,
        "buildProgress": null,
        "stale": false,
        "semanticAvailable": semantic_available,
    })
}

#[tokio::test]
async fn adds_what_the_scheduler_does_to_a_snapshot() {
    let map = Map::new(Ok(wire(&json!([]), true)));
    map.service.set_summary_names_on(Arc::new(|| true));
    let choice = json!({ "agent": "claude", "model": "claude-sonnet-5-5", "effort": "low" });
    let chosen: SummaryChoice = serde_json::from_value(choice.clone()).unwrap();
    map.service
        .set_summary_activity(Arc::new(move |project_id| {
            if project_id != PROJECT_ID {
                return NO_SUMMARY_ACTIVITY;
            }
            SummaryActivity {
                skipped: Number::from(7_u32),
                state: KnowledgeGraphSummaryCountsState::Writing,
                retry_in_ms: None,
                choice: Some(chosen.clone()),
            }
        }));
    let snapshot = map
        .service
        .snapshot_wire(PROJECT_ID, "test-model", Some("key-1"))
        .await
        .unwrap();
    let params = json!({ "projectId": PROJECT_ID, "modelTag": "test-model", "summaryNamesOn": true,
                         "knownProjectionKey": "key-1" });
    assert_eq!(
        map.worker.calls(),
        [("graph.snapshot", params, CallTimeout::Interactive)]
    );
    assert_eq!(
        serde_json::to_value(snapshot.index.summaries).unwrap(),
        json!({ "written": 300, "finishedTasks": 412, "awaitingRewrite": 0, "writtenWith": [], "skipped": 7,
                "state": "writing", "retryInMs": null, "choice": choice })
    );

    map.worker.answers(Err(restarting()));
    let refused = map
        .service
        .snapshot_wire(PROJECT_ID, "test-model", None)
        .await;
    assert_eq!(refused, Err(restarting()));
    assert_eq!(map.worker.calls()[1].1["knownProjectionKey"], Value::Null);
}

#[tokio::test]
async fn says_which_corpora_wait_for_vectors() {
    let corpus = |name: &str, chunks: u32, embedded: u32, embeds: bool| json!({ "corpus": name, "documents": 2, "chunks": chunks, "embeddedChunks": embedded, "embeds": embeds });
    let waiting = json!([
        corpus("task", 10, 4, true),
        corpus("code", 30, 0, true),
        corpus("conversation", 5, 5, true)
    ]);
    // Text that is never embedded does not wait.
    let caught_up = json!([
        corpus("conversation", 10, 10, true),
        corpus("commit", 4, 0, false)
    ]);
    for (corpora, semantic_available, expected) in [
        (&caught_up, true, vec![]),
        (&waiting, true, vec![json!([PROJECT_ID, ["task", "code"]])]),
        // Nothing can embed without the extension.
        (&waiting, false, vec![]),
    ] {
        let map = Map::new(Ok(wire(corpora, semantic_available)));
        let told: Arc<Mutex<Vec<Value>>> = Arc::default();
        let heard = Arc::clone(&told);
        map.service
            .set_on_embeddings_waiting(Arc::new(move |project_id, corpora| {
                heard.lock().unwrap().push(json!([project_id, corpora]));
            }));
        map.service
            .snapshot_wire(PROJECT_ID, "test-model", None)
            .await
            .unwrap();
        assert_eq!(*told.lock().unwrap(), expected);
    }
}
