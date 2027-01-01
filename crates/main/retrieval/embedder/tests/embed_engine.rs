//! The engine that embeds in the background, its steps on a real index, and the worker's own loop. The cases are
//! those of the original's `embed-engine.test.ts`, `embed-store-access-closed-project.test.ts` and
//! `embed-worker.test.ts`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_config::outside::Later;
use kangentic_database::SystemStamps;
use kangentic_retrieval_embedder::embedder::messages::{EmbedInit, EmbedReply, EmbedRequest};
use kangentic_retrieval_embedder::embedder::worker::{EmbedWorker, LibraryFailure};
use kangentic_retrieval_embedder::embedder::{
    CentralEmbedEngine, EmbedEngineParts, EmbedNextBatch, EmbedPacing, EmbedStoreAccess,
    EmbedWorkerClient, EmbedWrite, LocalEmbedStore, ModelError, RATE_MIN_BATCHES,
    RECORD_PROGRESS_INTERVAL, SentenceModel, WorkerEmbedStore, compute_embed_sleep_ms,
};
use kangentic_retrieval_index::app::{Caught, KnownProjects, SearchSettings};
use kangentic_retrieval_index::retrieval_service::{
    EmbedEngine as _, EmbeddingModels, OnDownloadProgress,
};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::vec::load_vec_extension;
use kangentic_retrieval_index::store::write_budget::SystemWorkClock;
use kangentic_retrieval_index::store::{EmbeddingWrite, RetrievalStore};
use kangentic_retrieval_index::types::{
    ChunkInput, CorpusDocumentRef, EmbedError, EmbedOptions, Embedded, Embedder, StoredChunk,
};
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use kangentic_shared_content::retrieval::embedding_models::{
    EmbeddingDtype, EmbeddingModelDef, EmbeddingPooling,
};
use kangentic_shared_types::{
    AppConfig, AppConfigKnowledgeGraph, KnowledgeGraphAcceleration, OrUnknown, Project,
};
use rusqlite::Connection;

fn chunk(id: i64, corpus: &str) -> StoredChunk {
    StoredChunk {
        id,
        corpus: corpus.to_owned(),
        doc_id: "doc".to_owned(),
        seq: id,
        session_id: None,
        task_id: None,
        agent_session_id: None,
        role: "user".to_owned(),
        text: format!("text-{id}"),
        content_hash: format!("hash-{id}"),
        token_estimate: 1,
        ts_start: None,
        ts_end: None,
        turn_uuid_start: None,
        turn_uuid_end: None,
        embedded_model: None,
    }
}

/// What the test's worker does with a batch.
#[derive(Clone, Copy, PartialEq)]
enum Turn {
    Works,
    AnswersNothing,
    /// No vector for any text.
    AnswersShort,
    Fails,
}

struct FakeClient {
    model: &'static EmbeddingModelDef,
    is_crashed: bool,
    embed_time: Duration,
    /// The next answers. After them, it works.
    turns: Mutex<Vec<Turn>>,
    /// A question that never ends.
    question: AtomicBool,
    prewarms: AtomicUsize,
    disposals: AtomicUsize,
    /// `hold`, `release` and the texts of each batch, in order.
    log: Mutex<Vec<String>>,
}

impl FakeClient {
    fn new(model: &'static EmbeddingModelDef) -> Self {
        Self {
            model,
            is_crashed: false,
            embed_time: Duration::ZERO,
            turns: Mutex::default(),
            question: AtomicBool::new(false),
            prewarms: AtomicUsize::new(0),
            disposals: AtomicUsize::new(0),
            log: Mutex::default(),
        }
    }

    /// To let go of what is let go of already does nothing, so it counts once.
    fn log(&self) -> Vec<String> {
        let mut log = self.log.lock().unwrap().clone();
        log.dedup_by(|entry, before| entry == before && entry == "release");
        log
    }

    fn batches(&self) -> Vec<String> {
        let mut log = self.log();
        log.retain(|entry| entry.starts_with("text-"));
        log
    }
}

impl Embedder for FakeClient {
    fn embed(&self, _: Vec<String>, _: EmbedOptions) -> Later<Embedded> {
        panic!("the engine asks no questions");
    }

    fn dimensions(&self) -> usize {
        self.model.dimensions
    }

    fn model_tag(&self) -> &str {
        self.model.model_tag
    }

    fn noise_floor(&self) -> f64 {
        self.model.noise_floor
    }
}

impl EmbedWorkerClient for FakeClient {
    fn embed_in_background(&self, texts: Vec<String>) -> Later<Embedded> {
        self.log.lock().unwrap().push(texts.join(" "));
        let mut turns = self.turns.lock().unwrap();
        let turn = if turns.is_empty() {
            Turn::Works
        } else {
            turns.remove(0)
        };
        let embed_time = self.embed_time;
        Box::pin(async move {
            tokio::time::sleep(embed_time).await;
            match turn {
                Turn::Works => Ok(Some(vec![vec![0.5]; texts.len()])),
                Turn::AnswersNothing => Ok(None),
                Turn::AnswersShort => Ok(Some(Vec::new())),
                Turn::Fails => Err(EmbedError("it blew up".to_owned())),
            }
        })
    }

    fn set_warm_hold(&self, hold: bool) {
        let word = if hold { "hold" } else { "release" };
        self.log.lock().unwrap().push(word.to_owned());
    }

    fn prewarm(&self) -> Later<()> {
        self.prewarms.fetch_add(1, Ordering::Relaxed);
        Box::pin(std::future::ready(()))
    }

    fn wait_for_interactive_idle(&self) -> Later<()> {
        if self.question.load(Ordering::Relaxed) {
            Box::pin(std::future::pending())
        } else {
            Box::pin(std::future::ready(()))
        }
    }

    fn dispose(&self) {
        self.disposals.fetch_add(1, Ordering::Relaxed);
    }

    fn is_crashed(&self) -> bool {
        self.is_crashed
    }

    fn crash_reason(&self) -> Option<String> {
        self.is_crashed
            .then(|| "exited with code 1: Error: Cannot find module 'sharp'".to_owned())
    }

    fn has_load_failed(&self) -> bool {
        self.is_crashed
    }

    fn active_device(&self) -> Option<String> {
        Some("cpu".to_owned())
    }
}

/// Runs once, while the engine looks at the files of the model.
type DuringLook = Box<dyn FnOnce() + Send>;

/// The app around the engine, all of it.
struct FakeApp {
    settings: Mutex<AppConfigKnowledgeGraph>,
    open_project: Mutex<Option<String>>,
    is_supported: bool,
    is_present: AtomicBool,
    during_look: Mutex<Option<DuringLook>>,
    /// What happens as the next client is made.
    as_made: Mutex<Option<DuringLook>>,
    /// The passages of each project that wait.
    waiting: Mutex<HashMap<String, Vec<StoredChunk>>>,
    visits: Mutex<Vec<String>>,
    written: Mutex<Vec<i64>>,
    read_errors: Mutex<Vec<CallError>>,
    write_errors: Mutex<Vec<CallError>>,
    clients: Mutex<Vec<Arc<FakeClient>>>,
}

struct App(Arc<FakeApp>);

impl SearchSettings for App {
    fn app(&self) -> AppConfig {
        AppConfig {
            knowledge_graph: Some(self.0.settings.lock().unwrap().clone()),
            ..AppConfig::default()
        }
    }

    fn of_project(&self, _: &str) -> AppConfig {
        panic!("the engine goes by the app's own settings");
    }
}

impl KnownProjects for App {
    fn list(&self) -> Result<Vec<Project>, Caught> {
        panic!("not asked");
    }

    fn get(&self, _: &str) -> Result<Option<Project>, Caught> {
        panic!("not asked");
    }

    fn open_project_id(&self) -> Option<String> {
        self.0.open_project.lock().unwrap().clone()
    }
}

impl EmbeddingModels for App {
    fn is_supported(&self) -> bool {
        self.0.is_supported
    }

    fn is_present(&self, _: &EmbeddingModelDef) -> bool {
        let during_look = self.0.during_look.lock().unwrap().take();
        if let Some(during_look) = during_look {
            during_look();
        }
        self.0.is_present.load(Ordering::Relaxed)
    }

    fn download(
        &self,
        _: &'static EmbeddingModelDef,
        _: OnDownloadProgress,
    ) -> Later<Result<(), Caught>> {
        panic!("the engine downloads nothing");
    }
}

impl EmbedStoreAccess for App {
    fn next_batch(
        &self,
        request: EmbedNextBatch,
    ) -> Later<Result<Option<Vec<StoredChunk>>, CallError>> {
        let mut errors = self.0.read_errors.lock().unwrap();
        let answer = if errors.is_empty() {
            self.0
                .visits
                .lock()
                .unwrap()
                .push(request.project_id.clone());
            let waiting = self.0.waiting.lock().unwrap();
            // A project that is not in the list cannot keep vectors.
            Ok(waiting
                .get(&request.project_id)
                .map(|chunks| chunks.iter().take(request.limit).cloned().collect()))
        } else {
            Err(errors.remove(0))
        };
        Box::pin(std::future::ready(answer))
    }

    fn write(&self, request: EmbedWrite) -> Later<Result<(), CallError>> {
        let mut errors = self.0.write_errors.lock().unwrap();
        let answer = if errors.is_empty() {
            let mut waiting = self.0.waiting.lock().unwrap();
            for row in request.rows {
                assert_eq!(row.content_hash, format!("hash-{}", row.chunk_id));
                self.0.written.lock().unwrap().push(row.chunk_id);
                let chunks = waiting.get_mut(&request.project_id).unwrap();
                chunks.retain(|chunk| chunk.id != row.chunk_id);
            }
            Ok(())
        } else {
            Err(errors.remove(0))
        };
        Box::pin(std::future::ready(answer))
    }
}

struct Setup {
    app: Arc<FakeApp>,
    engine: CentralEmbedEngine,
}

struct Options {
    projects: Vec<(&'static str, Vec<StoredChunk>)>,
    batch_size: usize,
    is_supported: bool,
    client: fn(&'static EmbeddingModelDef) -> FakeClient,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            projects: Vec::new(),
            batch_size: 1,
            is_supported: true,
            client: FakeClient::new,
        }
    }
}

fn setup(options: Options) -> Setup {
    let projects = options.projects.into_iter();
    let app = Arc::new(FakeApp {
        settings: Mutex::new(AppConfigKnowledgeGraph {
            enabled: Some(true),
            ..AppConfigKnowledgeGraph::default()
        }),
        open_project: Mutex::new(Some("open".to_owned())),
        is_supported: options.is_supported,
        is_present: AtomicBool::new(true),
        during_look: Mutex::default(),
        as_made: Mutex::default(),
        waiting: Mutex::new(
            projects
                .map(|(id, chunks)| (id.to_owned(), chunks))
                .collect(),
        ),
        visits: Mutex::default(),
        written: Mutex::default(),
        read_errors: Mutex::default(),
        write_errors: Mutex::default(),
        clients: Mutex::default(),
    });
    let part = || Arc::new(App(Arc::clone(&app)));
    let (clients, make) = (Arc::clone(&app), options.client);
    let engine = CentralEmbedEngine::new(EmbedEngineParts {
        settings: part(),
        projects: part(),
        models: part(),
        store: part(),
        create_client: Box::new(move |model, _| {
            // The real one takes the runtime it is made in.
            tokio::runtime::Handle::current();
            let client = Arc::new(make(model));
            clients.clients.lock().unwrap().push(Arc::clone(&client));
            let as_made = clients.as_made.lock().unwrap().take();
            if let Some(as_made) = as_made {
                as_made();
            }
            client
        }),
        pacing: EmbedPacing {
            drain_batch_size: options.batch_size,
            ..EmbedPacing::default()
        },
    });
    Setup { app, engine }
}

impl Setup {
    fn client(&self, index: usize) -> Arc<FakeClient> {
        Arc::clone(&self.app.clients.lock().unwrap()[index])
    }

    fn clients(&self) -> usize {
        self.app.clients.lock().unwrap().len()
    }

    fn visits(&self) -> Vec<String> {
        self.app.visits.lock().unwrap().clone()
    }

    fn written(&self) -> Vec<i64> {
        self.app.written.lock().unwrap().clone()
    }

    /// Runs the loop with these projects marked until nothing more happens.
    async fn drains(&self, projects: &[&str]) {
        self.engine.attach();
        for project in projects {
            self.engine.mark_dirty(project);
        }
        self.goes_on().await;
    }

    /// The time stands still while there is work, so it only passes when all wait.
    async fn goes_on(&self) {
        tokio::time::sleep(Duration::from_secs(3_600)).await;
    }

    /// Collects the projects the listener hears of, with how much of each still waits.
    fn listens(&self) -> Arc<Mutex<Vec<(String, usize)>>> {
        let heard: Arc<Mutex<Vec<(String, usize)>>> = Arc::default();
        let (told, app) = (Arc::clone(&heard), Arc::clone(&self.app));
        self.engine
            .set_on_records_embedded(Arc::new(move |project| {
                let left = app.waiting.lock().unwrap()[project].len();
                told.lock().unwrap().push((project.to_owned(), left));
            }));
        heard
    }
}

fn conversation(ids: impl IntoIterator<Item = i64>) -> Vec<StoredChunk> {
    ids.into_iter()
        .map(|id| chunk(id, "conversation"))
        .collect()
}

fn records(ids: impl IntoIterator<Item = i64>) -> Vec<StoredChunk> {
    ids.into_iter().map(|id| chunk(id, "task")).collect()
}

fn unavailable() -> CallError {
    CallError::Unavailable("The retrieval worker exited".to_owned())
}

#[test]
fn rests_in_proportion_to_the_batch() {
    let cases = [
        (100.0, 0.2, 400.0),
        (1_000.0, 0.2, 4_000.0),
        (0.0, 0.2, 0.0),
        (100.0, 1.0, 0.0),
        (100.0, 2.0, 0.0),
        (100.0, 0.0, 0.0),
        (100.0, -1.0, 0.0),
    ];
    for (batch_ms, duty_cycle, expected) in cases {
        assert!((compute_embed_sleep_ms(batch_ms, duty_cycle) - expected).abs() < 1e-9);
    }
}

/// The app may change a setting or ask a question on any thread of its own.
#[tokio::test]
async fn a_thread_outside_the_runtime_may_ask() {
    let setup = setup(Options::default());
    let engine = setup.engine.clone();
    std::thread::spawn(move || {
        engine.attach();
        engine.reconcile();
        engine.prewarm();
        assert!(engine.embedder().is_some());
        engine.dispose();
    })
    .join()
    .unwrap();
    assert_eq!(setup.clients(), 1);
}

#[tokio::test(start_paused = true)]
async fn takes_the_projects_in_turns_and_their_oldest_passage_first() {
    let setup = setup(Options {
        projects: vec![("a", conversation([1, 2])), ("b", conversation([3, 4]))],
        ..Options::default()
    });
    setup.drains(&["a", "b"]).await;
    assert_eq!(setup.visits(), ["a", "b", "a", "b", "a", "b"]);
    assert_eq!(setup.written(), [1, 3, 2, 4]);
    // The hold is there for every batch, and goes when both are done.
    let log = setup.client(0).log();
    assert_eq!(
        log,
        [
            "hold", "text-1", "hold", "text-3", "hold", "text-2", "hold", "text-4", "release"
        ]
    );
    assert_eq!(setup.clients(), 1);

    // A look that finds nothing takes no hold.
    setup.drains(&["a", "a"]).await;
    assert_eq!(setup.client(0).log(), log);
}

#[tokio::test(start_paused = true)]
async fn knows_its_speed_after_three_batches() {
    let slow = |model| FakeClient {
        embed_time: Duration::from_millis(100),
        ..FakeClient::new(model)
    };
    for (batches, expected) in [
        (RATE_MIN_BATCHES - 1, None),
        (RATE_MIN_BATCHES, Some(240.0)),
    ] {
        let setup = setup(Options {
            projects: vec![("a", conversation(1..=2 * i64::try_from(batches).unwrap()))],
            batch_size: 2,
            client: slow,
            ..Options::default()
        });
        setup.drains(&["a"]).await;
        // Two passages in 100 ms and 400 ms of rest.
        let rate = setup
            .engine
            .state()
            .chunks_per_minute
            .map(|rate| rate.get());
        assert_eq!(rate, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn tries_again_while_the_search_worker_starts() {
    let setup = setup(Options {
        projects: vec![("a", conversation([20, 21]))],
        ..Options::default()
    });
    setup.app.read_errors.lock().unwrap().push(unavailable());
    setup.app.write_errors.lock().unwrap().push(unavailable());
    setup.drains(&["a"]).await;
    assert_eq!(setup.written(), [20, 21]);
    assert_eq!(setup.client(0).batches(), ["text-20", "text-20", "text-21"]);
}

#[tokio::test(start_paused = true)]
async fn waits_two_seconds_after_a_batch_that_got_no_answer() {
    let setup = setup(Options {
        projects: vec![("a", conversation([10, 11]))],
        batch_size: 2,
        client: |model| FakeClient {
            turns: Mutex::new(vec![Turn::AnswersNothing]),
            ..FakeClient::new(model)
        },
        ..Options::default()
    });
    setup.engine.attach();
    setup.engine.mark_dirty("a");
    tokio::time::sleep(Duration::from_millis(1_999)).await;
    assert_eq!(setup.client(0).batches().len(), 1);
    tokio::time::sleep(Duration::from_millis(2)).await;
    assert_eq!(
        setup.client(0).batches(),
        ["text-10 text-11", "text-10 text-11"]
    );
    setup.goes_on().await;
    assert_eq!(setup.written(), [10, 11]);
}

/// A project that fails for another reason loses its turn until something marks it again.
#[tokio::test(start_paused = true)]
async fn leaves_a_project_that_fails() {
    let failure = || {
        CallError::Failed(WorkerFailure {
            message: "database disk image is malformed".to_owned(),
            name: None,
            code: None,
        })
    };
    let setup = setup(Options {
        projects: vec![("a", conversation([40]))],
        client: |model| FakeClient {
            turns: Mutex::new(vec![Turn::Fails]),
            ..FakeClient::new(model)
        },
        ..Options::default()
    });
    setup.app.read_errors.lock().unwrap().push(failure());
    setup.app.write_errors.lock().unwrap().push(failure());
    setup.drains(&["a"]).await;
    assert!(setup.client(0).batches().is_empty());
    for expected in [1, 2] {
        setup.drains(&["a"]).await;
        assert_eq!(setup.client(0).batches().len(), expected);
        assert_eq!(setup.client(0).log().last().unwrap(), "release");
        assert!(setup.written().is_empty());
    }
    setup.drains(&["a"]).await;
    assert_eq!(setup.written(), [40]);
    // One that cannot keep vectors is left as well.
    setup.drains(&["no vectors"]).await;
    assert_eq!(setup.visits().last().unwrap(), "no vectors");
    assert_eq!(setup.client(0).batches().len(), 3);
}

/// Without a vector for each text, the original fails while it writes.
#[tokio::test(start_paused = true)]
async fn leaves_a_project_when_vectors_are_missing() {
    let setup = setup(Options {
        projects: vec![("a", conversation([1]))],
        client: |model| FakeClient {
            embed_time: Duration::from_secs(1),
            turns: Mutex::new(vec![Turn::AnswersShort]),
            ..FakeClient::new(model)
        },
        ..Options::default()
    });
    setup.drains(&["a"]).await;
    assert_eq!(
        (setup.client(0).batches().len(), setup.written().len()),
        (1, 0)
    );
    setup.drains(&["a"]).await;
    assert_eq!(setup.written(), [1]);
}

#[tokio::test(start_paused = true)]
async fn leaves_a_project_while_the_model_is_not_there() {
    let setup = setup(Options {
        projects: vec![("a", conversation([1])), ("open", conversation([2]))],
        ..Options::default()
    });
    setup.app.is_present.store(false, Ordering::Relaxed);
    setup.drains(&["a"]).await;
    setup.engine.reconcile();
    setup.goes_on().await;
    assert_eq!((setup.clients(), setup.visits().len()), (0, 0));

    // It is not looked at again until it is marked.
    setup.app.is_present.store(true, Ordering::Relaxed);
    setup.engine.reconcile();
    setup.goes_on().await;
    assert_eq!(setup.written(), [2]);
    setup.drains(&["a"]).await;
    assert_eq!(setup.written(), [2, 1]);
}

/// The original looks at the files and makes the client in one go. Here a setting can change in between.
#[tokio::test(start_paused = true)]
async fn goes_by_the_settings_after_the_look_at_the_model() {
    let one = setup(Options {
        projects: vec![("a", conversation([1]))],
        ..Options::default()
    });
    let (app, engine) = (Arc::clone(&one.app), one.engine.clone());
    *one.app.during_look.lock().unwrap() = Some(Box::new(move || {
        app.settings.lock().unwrap().enabled = Some(false);
        engine.reconcile();
    }));
    one.drains(&["a"]).await;
    assert_eq!((one.clients(), one.visits().len()), (0, 0));
    one.app.settings.lock().unwrap().enabled = Some(true);
    one.engine.reconcile();
    one.goes_on().await;
    assert_eq!(one.written(), [1]);

    let other = setup(Options {
        projects: vec![("a", conversation([1]))],
        ..Options::default()
    });
    let (app, engine) = (Arc::clone(&other.app), other.engine.clone());
    *other.app.during_look.lock().unwrap() = Some(Box::new(move || {
        app.settings.lock().unwrap().acceleration =
            Some(OrUnknown::Known(KnowledgeGraphAcceleration::Cpu));
        engine.embedder().unwrap();
    }));
    other.drains(&["a"]).await;
    assert_eq!(other.written(), [1]);
    assert_eq!(other.clients(), 1);
    assert_eq!(other.client(0).disposals.load(Ordering::Relaxed), 0);
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_question_and_not_for_ever() {
    let setup = setup(Options {
        projects: vec![("a", conversation([1]))],
        client: |model| FakeClient {
            question: AtomicBool::new(true),
            ..FakeClient::new(model)
        },
        ..Options::default()
    });
    setup.engine.attach();
    setup.engine.mark_dirty("a");
    tokio::time::sleep(Duration::from_millis(299)).await;
    assert!(setup.client(0).batches().is_empty());
    tokio::time::sleep(Duration::from_millis(2)).await;
    assert_eq!(setup.client(0).batches().len(), 1);
    setup.goes_on().await;
    assert_eq!(setup.written(), [1]);
}

#[tokio::test(start_paused = true)]
async fn waits_with_a_crashed_worker_and_goes_on_with_the_next() {
    let setup = setup(Options {
        projects: vec![("open", conversation([20])), ("b", conversation([21]))],
        client: |model| FakeClient {
            is_crashed: model.id == "granite-r2",
            ..FakeClient::new(model)
        },
        ..Options::default()
    });
    setup.drains(&["b"]).await;
    assert!(setup.visits().is_empty());
    let state = setup.engine.state();
    assert!(state.worker_crashed && state.worker_load_failed);
    assert_eq!(state.active_device.as_deref(), Some("cpu"));
    assert_eq!(
        state.worker_crash_reason.as_deref(),
        Some("exited with code 1: Error: Cannot find module 'sharp'")
    );

    setup.app.settings.lock().unwrap().local_model = Some("bge-small".to_owned());
    setup.engine.reconcile();
    setup.goes_on().await;
    assert_eq!(setup.client(0).disposals.load(Ordering::Relaxed), 1);
    assert_eq!(setup.written(), [21, 20]);
}

/// Projects that were marked before the crash was seen do not wake the loop once more, which would turn them around.
#[tokio::test(start_paused = true)]
async fn keeps_the_order_of_the_projects_over_a_crash() {
    let setup = setup(Options {
        projects: vec![
            ("a", conversation([1])),
            ("b", conversation([2])),
            ("open", conversation([3])),
        ],
        client: |model| FakeClient {
            is_crashed: model.id == "granite-r2",
            ..FakeClient::new(model)
        },
        ..Options::default()
    });
    setup.drains(&["a", "b"]).await;
    setup.app.settings.lock().unwrap().local_model = Some("bge-small".to_owned());
    setup.engine.reconcile();
    setup.goes_on().await;
    assert_eq!(setup.written(), [2, 1, 3]);
}

#[tokio::test(start_paused = true)]
async fn tells_of_records_and_not_of_conversations() {
    let setup = setup(Options {
        projects: vec![
            ("records", [records([50, 51]), conversation([52])].concat()),
            ("turn", conversation([60, 61])),
            ("idle", Vec::new()),
        ],
        ..Options::default()
    });
    let heard = setup.listens();
    setup.drains(&["records", "turn", "idle"]).await;
    assert_eq!(*heard.lock().unwrap(), [("records".to_owned(), 0)]);
    setup.drains(&["records", "idle"]).await;
    assert_eq!(heard.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn tells_how_far_a_long_run_is() {
    assert_eq!(RECORD_PROGRESS_INTERVAL, Duration::from_secs(30));
    // With the rest after it, a batch takes 20 seconds. The first is told of after 4 of them.
    let setup = setup(Options {
        projects: vec![("a", records(70..=75))],
        client: |model| FakeClient {
            embed_time: Duration::from_secs(4),
            ..FakeClient::new(model)
        },
        ..Options::default()
    });
    let heard = setup.listens();
    setup.drains(&["a"]).await;
    let left: Vec<usize> = heard
        .lock()
        .unwrap()
        .iter()
        .map(|(_, left)| *left)
        .collect();
    assert_eq!(left, [3, 1, 0]);
}

#[tokio::test(start_paused = true)]
async fn does_nothing_while_it_is_off() {
    let setup = setup(Options {
        projects: vec![("a", conversation([30]))],
        ..Options::default()
    });
    setup.app.settings.lock().unwrap().enabled = Some(false);
    setup.drains(&["a"]).await;
    assert!(setup.engine.embedder().is_none());
    assert_eq!((setup.clients(), setup.visits().len()), (0, 0));

    // It still knows that the project waits.
    setup.app.settings.lock().unwrap().enabled = Some(true);
    setup.engine.reconcile();
    setup.goes_on().await;
    assert_eq!(setup.written(), [30]);
}

#[tokio::test(start_paused = true)]
async fn makes_no_client_where_the_model_does_not_run() {
    let setup = setup(Options {
        projects: vec![("open", conversation([40]))],
        is_supported: false,
        ..Options::default()
    });
    assert!(setup.engine.embedder().is_none());
    setup.engine.prewarm();
    setup.engine.reconcile();
    setup.drains(&["open"]).await;
    assert_eq!((setup.clients(), setup.visits().len()), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn gives_a_question_the_client_and_warms_it() {
    let one = setup(Options::default());
    one.app.is_present.store(false, Ordering::Relaxed);
    assert!(one.engine.embedder().is_none());
    one.engine.prewarm();
    assert_eq!(one.clients(), 0);

    one.app.is_present.store(true, Ordering::Relaxed);
    assert_eq!(
        one.engine.embedder().unwrap().model_tag(),
        "granite-r2@q8-cls"
    );
    one.engine.prewarm();
    one.goes_on().await;
    assert_eq!(one.client(0).prewarms.load(Ordering::Relaxed), 1);
    assert!(one.client(0).log().is_empty());

    let crashed = setup(Options {
        client: |model| FakeClient {
            is_crashed: true,
            ..FakeClient::new(model)
        },
        ..Options::default()
    });
    assert_eq!(crashed.engine.state().worker_crash_reason, None);
    assert!(crashed.engine.embedder().is_none());
    crashed.engine.prewarm();
    crashed.goes_on().await;
    assert_eq!(crashed.client(0).prewarms.load(Ordering::Relaxed), 0);
}

#[tokio::test(start_paused = true)]
async fn makes_a_new_client_for_another_model_or_acceleration() {
    let setup = setup(Options::default());
    let disposals = |index: usize| setup.client(index).disposals.load(Ordering::Relaxed);
    let set = |acceleration| {
        setup.app.settings.lock().unwrap().acceleration = Some(OrUnknown::Known(acceleration));
        setup.engine.embedder().unwrap();
    };
    setup.engine.embedder().unwrap();
    setup.engine.reconcile();
    // Not to say so is the same as to say auto.
    set(KnowledgeGraphAcceleration::Auto);
    assert_eq!((setup.clients(), disposals(0)), (1, 0));
    set(KnowledgeGraphAcceleration::Cpu);
    assert_eq!((setup.clients(), disposals(0)), (2, 1));
    setup.app.settings.lock().unwrap().local_model = Some("bge-small".to_owned());
    assert_eq!(setup.engine.embedder().unwrap().dimensions(), 384);
    assert_eq!((setup.clients(), disposals(1)), (3, 1));

    // Neither without a project nor when it is off may there be one.
    *setup.app.open_project.lock().unwrap() = None;
    setup.engine.reconcile();
    assert_eq!(disposals(2), 1);
    setup.engine.embedder().unwrap();
    *setup.app.open_project.lock().unwrap() = Some("open".to_owned());
    setup.app.settings.lock().unwrap().enabled = Some(false);
    setup.engine.reconcile();
    assert_eq!((setup.clients(), disposals(3)), (4, 1));

    // A word the app does not know is another setting, too.
    setup.app.settings.lock().unwrap().enabled = Some(true);
    setup.app.settings.lock().unwrap().acceleration = Some(OrUnknown::Unknown("npu".to_owned()));
    setup.engine.embedder().unwrap();
    set(KnowledgeGraphAcceleration::Auto);
    assert_eq!((setup.clients(), disposals(4)), (6, 1));
}

#[tokio::test(start_paused = true)]
async fn ends_with_the_app() {
    let setup = setup(Options {
        projects: vec![("a", conversation([1, 2]))],
        client: |model| FakeClient {
            embed_time: Duration::from_secs(5),
            ..FakeClient::new(model)
        },
        ..Options::default()
    });
    setup.engine.attach();
    setup.engine.mark_dirty("a");
    tokio::time::sleep(Duration::from_secs(1)).await;
    setup.engine.dispose();
    assert_eq!(setup.client(0).disposals.load(Ordering::Relaxed), 1);
    setup.drains(&["a"]).await;
    assert_eq!(setup.client(0).batches().len(), 1);
    assert!(setup.engine.embedder().is_none());
    assert_eq!(setup.clients(), 1);
}

/// One project on a real index.
struct OneProject {
    connection: Arc<Mutex<Connection>>,
    /// How many times it can be opened before it is closed for good.
    opens_left: AtomicUsize,
}

struct SharedConnection(Arc<Mutex<Connection>>);

impl IndexDatabase for SharedConnection {
    fn with<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        work(&self.0.lock().unwrap())
    }
}

impl ProjectDatabases for OneProject {
    type Database = SharedConnection;

    fn open(&self, _: &str) -> Option<SharedConnection> {
        let left = self.opens_left.load(Ordering::Relaxed).checked_sub(1)?;
        self.opens_left.store(left, Ordering::Relaxed);
        Some(SharedConnection(Arc::clone(&self.connection)))
    }
}

fn index_with_two_passages(loads_vec: bool) -> LocalEmbedStore<OneProject> {
    let connection = kangentic_database::project_in_memory(&SystemStamps).unwrap();
    if loads_vec {
        load_vec_extension(&connection).unwrap();
    }
    let document = CorpusDocumentRef {
        corpus: "task".to_owned(),
        doc_id: "t1".to_owned(),
        session_id: None,
        task_id: None,
        agent_session_id: None,
        meta_json: None,
    };
    let chunks = [0, 1].map(|seq| ChunkInput {
        seq,
        text: format!("passage {seq}"),
        content_hash: format!("hash {seq}"),
        token_estimate: 2,
        role: "document".to_owned(),
        ts_start: None,
        ts_end: None,
        turn_uuid_start: None,
        turn_uuid_end: None,
    });
    RetrievalStore::new(&connection)
        .upsert_document(&document, &chunks, 0, &SystemStamps)
        .unwrap();
    LocalEmbedStore {
        projects: OneProject {
            connection: Arc::new(Mutex::new(connection)),
            opens_left: AtomicUsize::new(usize::MAX),
        },
        clock: Arc::new(SystemWorkClock),
        timer: Arc::new(|label, _| assert_eq!(label, "embed:writeEmbeddings")),
    }
}

fn next_batch(dimensions: usize, model_tag: &str) -> EmbedNextBatch {
    EmbedNextBatch {
        project_id: "p".to_owned(),
        dimensions,
        model_tag: model_tag.to_owned(),
        limit: 8,
    }
}

#[tokio::test(start_paused = true)]
async fn keeps_vectors_of_one_model_only() {
    let store = index_with_two_passages(true);
    // Another model, one of the same width, and one of another width: each starts from nothing.
    for (dimensions, model_tag) in [(4, "one@4"), (4, "two@4"), (3, "three@3")] {
        let request = next_batch(dimensions, model_tag);
        let batch = store.next_batch(&request).await.unwrap().unwrap();
        let texts: Vec<_> = batch.iter().map(|chunk| chunk.text.as_str()).collect();
        assert_eq!(texts, ["passage 0", "passage 1"], "{model_tag}");
        let rows = batch.iter().map(|chunk| EmbeddingWrite {
            chunk_id: chunk.id,
            vector: vec![0.5; dimensions],
            content_hash: chunk.content_hash.clone(),
        });
        let write = EmbedWrite {
            project_id: "p".to_owned(),
            rows: rows.collect(),
            model_tag: model_tag.to_owned(),
        };
        store.write(&write).unwrap();
        assert_eq!(store.next_batch(&request).await.unwrap(), Some(Vec::new()));
        let connection = store.projects.connection.lock().unwrap();
        let index = RetrievalStore::new(&connection);
        let (model, width) = (
            index.meta("vec_model").unwrap(),
            index.meta("vec_dims").unwrap(),
        );
        assert_eq!(model.as_deref(), Some(model_tag));
        assert_eq!(width, Some(dimensions.to_string()));
    }
}

#[tokio::test(start_paused = true)]
async fn an_index_without_vectors_has_no_batch() {
    let store = index_with_two_passages(false);
    assert_eq!(
        store.next_batch(&next_batch(4, "one@4")).await.unwrap(),
        None
    );
}

#[tokio::test(start_paused = true)]
async fn says_that_a_project_was_closed_meanwhile() {
    let store = index_with_two_passages(true);
    store.projects.opens_left.store(1, Ordering::Relaxed);
    let closed = store.next_batch(&next_batch(4, "one@4")).await.unwrap_err();
    assert!(matches!(closed, IndexError::Closed(_)), "{closed:?}");
}

/// A switch that lands while a question looks for the model wins over the question.
#[tokio::test(start_paused = true)]
async fn a_question_gets_no_client_from_an_engine_that_ended_or_was_switched_off_meanwhile() {
    let ended = setup(Options::default());
    let engine = ended.engine.clone();
    *ended.app.during_look.lock().unwrap() = Some(Box::new(move || engine.dispose()));
    assert!(ended.engine.embedder().is_none());
    assert_eq!(ended.clients(), 0);

    let off = setup(Options::default());
    let app = Arc::clone(&off.app);
    *off.app.during_look.lock().unwrap() = Some(Box::new(move || {
        app.settings.lock().unwrap().enabled = Some(false);
    }));
    assert!(off.engine.embedder().is_none());
    assert_eq!(off.clients(), 1);
    assert_eq!(off.client(0).disposals.load(Ordering::Relaxed), 1);
}

/// The project whose client was let go of as it was made still waits when the switch is on again.
#[tokio::test(start_paused = true)]
async fn a_project_switched_off_as_its_client_is_made_is_embedded_later() {
    let setup = setup(Options {
        projects: vec![("a", conversation([1]))],
        ..Options::default()
    });
    let app = Arc::clone(&setup.app);
    *setup.app.as_made.lock().unwrap() = Some(Box::new(move || {
        app.settings.lock().unwrap().enabled = Some(false);
    }));
    setup.drains(&["a"]).await;
    assert!(setup.written().is_empty());
    setup.app.settings.lock().unwrap().enabled = Some(true);
    setup.engine.reconcile();
    setup.goes_on().await;
    assert_eq!(setup.written(), [1]);
}

#[derive(Default)]
struct Asked(Mutex<Vec<(&'static str, CallTimeout)>>);

impl RetrievalCalls for Asked {
    fn send(
        &self,
        method: &'static str,
        _: serde_json::Value,
        timeout: CallTimeout,
    ) -> Later<Result<serde_json::Value, CallError>> {
        self.0.lock().unwrap().push((method, timeout));
        Box::pin(std::future::ready(Ok(serde_json::Value::Null)))
    }

    fn notify_running(&self, _: &'static str, _: serde_json::Value) {
        panic!("both calls wait for their answer");
    }

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

/// The first batch of another model empties the tables, which takes as long as the index is large.
#[tokio::test]
async fn the_batch_is_waited_for_without_a_limit_and_the_write_with_one() {
    let asked = Arc::new(Asked::default());
    let store = WorkerEmbedStore(asked.clone());
    assert_eq!(
        store.next_batch(next_batch(4, "one@4")).await.unwrap(),
        None
    );
    let write = EmbedWrite {
        project_id: "p".to_owned(),
        rows: Vec::new(),
        model_tag: "one@4".to_owned(),
    };
    store.write(write).await.unwrap();
    let expected = [
        ("embed.nextBatch", CallTimeout::Never),
        ("embed.write", CallTimeout::Interactive),
    ];
    assert_eq!(*asked.0.lock().unwrap(), expected);
}

/// Without its table of vectors a project keeps none, and the engine leaves it.
#[tokio::test(start_paused = true)]
async fn an_index_whose_vector_table_cannot_be_made_has_no_batch() {
    let store = index_with_two_passages(true);
    let request = next_batch(4, "one@4");
    assert!(store.next_batch(&request).await.unwrap().is_some());
    {
        let connection = store.projects.connection.lock().unwrap();
        let table: String = connection
            .query_row(
                "SELECT name FROM sqlite_master
                 WHERE sql LIKE 'CREATE VIRTUAL TABLE%vec0%' AND name LIKE '%conversation%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        // An index takes the name, so the table cannot be made again.
        connection
            .execute_batch(&format!(
                "DROP TABLE {table}; CREATE INDEX {table} ON memory_chunks (id);"
            ))
            .unwrap();
    }
    assert_eq!(store.next_batch(&request).await.unwrap(), None);
}

#[test]
fn the_two_calls_look_as_the_original_worker_reads_them() {
    let request = serde_json::to_value(next_batch(4, "one@4")).unwrap();
    assert_eq!(
        request,
        serde_json::json!({ "projectId": "p", "dimensions": 4, "modelTag": "one@4", "limit": 8 })
    );
    let write = EmbedWrite {
        project_id: "p".to_owned(),
        rows: vec![EmbeddingWrite {
            chunk_id: 7,
            vector: vec![0.5, -1.0],
            content_hash: "hash".to_owned(),
        }],
        model_tag: "one@4".to_owned(),
    };
    assert_eq!(
        serde_json::to_value(write).unwrap(),
        serde_json::json!({
            "projectId": "p",
            "rows": [{ "chunkId": 7, "vector": [0.5, -1.0], "contentHash": "hash" }],
            "modelTag": "one@4",
        })
    );
}

/// A model that answers with the texts it was given.
struct EchoModel(Arc<Mutex<Vec<String>>>);

impl SentenceModel for EchoModel {
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        if texts[0] == "bad" {
            return Err(ModelError::UnexpectedOutput);
        }
        self.0.lock().unwrap().extend_from_slice(texts);
        Ok(vec![vec![1.0]; texts.len()])
    }
}

fn init(devices: &[&str], query_prefix: &str) -> EmbedRequest {
    EmbedRequest::Init(EmbedInit {
        model_id: "test-model".to_owned(),
        model_dir: "models".into(),
        library_dir: "library".into(),
        dtype: EmbeddingDtype::Q8,
        pooling: EmbeddingPooling::Mean,
        query_prefix: query_prefix.to_owned(),
        devices: devices.iter().map(|device| (*device).to_owned()).collect(),
    })
}

fn embed(id: u64, text: &str, is_query: bool) -> EmbedRequest {
    EmbedRequest::Embed {
        id,
        texts: vec![text.to_owned()],
        is_query,
    }
}

fn error(id: Option<u64>, message: &str) -> Result<Option<EmbedReply>, LibraryFailure> {
    let message = message.to_owned();
    Ok(Some(EmbedReply::Error { id, message }))
}

#[test]
fn the_worker_takes_the_first_device_that_works() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let texts = Arc::clone(&seen);
    let mut worker = EmbedWorker::new(Box::new(move |_, device| match device {
        "cpu" => Ok(Box::new(EchoModel(Arc::clone(&texts)))),
        "missing" => Err(ModelError::Library(
            "The specified module could not be found.".to_owned(),
        )),
        other => Err(ModelError::Runtime(format!("{other} unavailable"))),
    }));
    assert_eq!(
        worker.answer(embed(7, "hello", false)),
        error(Some(7), "embed before init")
    );

    let failed = "Error: webgpu unavailable";
    assert_eq!(
        worker.answer(init(&["dml", "webgpu"], "")),
        error(None, failed)
    );
    assert_eq!(
        worker.answer(embed(8, "hello", false)),
        error(Some(8), failed)
    );
    assert_eq!(
        worker.answer(init(&[], "")),
        error(None, "Error: no embedding execution provider available")
    );

    let ready = |device: &str| {
        let device = device.to_owned();
        Ok(Some(EmbedReply::Ready { device }))
    };
    assert_eq!(
        worker.answer(init(&["dml", "cpu"], "query: ")),
        ready("cpu")
    );
    let vectors = vec![vec![1.0]];
    assert_eq!(
        worker.answer(embed(9, "alpha", true)),
        Ok(Some(EmbedReply::Result { id: 9, vectors }))
    );
    worker.answer(embed(10, "beta", false)).unwrap();
    worker.answer(init(&["cpu"], "")).unwrap();
    worker.answer(embed(11, "gamma", true)).unwrap();
    assert_eq!(*seen.lock().unwrap(), ["query: alpha", "beta", "gamma"]);

    // A batch that fails is one answer, and the next one works.
    let broken = "Error: the model's answer has no sentence in it";
    assert_eq!(
        worker.answer(embed(12, "bad", false)),
        error(Some(12), broken)
    );
    assert!(matches!(
        worker.answer(embed(13, "good", false)),
        Ok(Some(EmbedReply::Result { .. }))
    ));

    // No other device helps when the library itself is not there.
    let missing = LibraryFailure("The specified module could not be found.".to_owned());
    assert_eq!(worker.answer(init(&["missing", "cpu"], "")), Err(missing));
    assert_eq!(worker.answer(EmbedRequest::Shutdown), Ok(None));
}
