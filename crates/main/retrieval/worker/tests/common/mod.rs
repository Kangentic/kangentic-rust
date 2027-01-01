//! A project's database for a test, and a clock the test moves.
#![allow(dead_code, reason = "each test file uses a part of it")]

pub mod agents;
pub mod process;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_config::databases::ConnectionClosed;
use kangentic_config::outside::{Later, SyncWorkTimer};
use kangentic_database::{Stamps, project_in_memory};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_retrieval_index::types::{EmbedError, EmbedOptions, Embedded, Embedder};
use kangentic_retrieval_worker::error::{WorkerDatabases, WorkerError};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::{Map, Value, json};

/// The time the recordings were made at.
pub struct RecordedStamps;

impl Stamps for RecordedStamps {
    fn now(&self) -> String {
        "2026-12-24T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        static MADE: AtomicU32 = AtomicU32::new(0);
        format!("id-{}", MADE.fetch_add(1, Ordering::Relaxed))
    }
}

/// One connection, which a test can close while work waits.
#[derive(Clone)]
pub struct Shared(Arc<Mutex<Option<Connection>>>);

impl Shared {
    pub fn new(connection: Connection) -> Self {
        Self(Arc::new(Mutex::new(Some(connection))))
    }

    /// An empty project with the app's own tables.
    pub fn project() -> Self {
        Self::new(project_in_memory(&RecordedStamps).unwrap())
    }

    pub fn close(&self) {
        self.0.lock().unwrap().take();
    }

    /// Work that cannot fail.
    pub fn on<T>(&self, work: impl FnOnce(&Connection) -> T) -> T {
        self.with(|connection| Ok(work(connection))).unwrap()
    }
}

impl IndexDatabase for Shared {
    fn with<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        work(held.as_ref().ok_or(ConnectionClosed)?)
    }
}

/// Knows the project `p`, and no other.
impl ProjectDatabases for Shared {
    type Database = Self;

    fn open(&self, project_id: &str) -> Option<Self> {
        (project_id == "p").then(|| self.clone())
    }
}

impl WorkerDatabases for Shared {
    fn open_or_fail(&self, project_id: &str) -> Result<Self, WorkerError> {
        self.open(project_id)
            .ok_or_else(|| WorkerError::ProjectClosed(project_id.to_owned()))
    }
}

/// Several projects by their ids.
#[derive(Clone, Default)]
pub struct Projects(Arc<Mutex<HashMap<String, Shared>>>);

impl Projects {
    pub fn new(ids: &[String]) -> Self {
        let projects = ids.iter().map(|id| (id.clone(), Shared::project()));
        Self(Arc::new(Mutex::new(projects.collect())))
    }

    pub fn of(&self, project_id: &str) -> Shared {
        self.0.lock().unwrap()[project_id].clone()
    }

    /// Shuts a project for good.
    pub fn close(&self, project_id: &str) {
        let project = self.0.lock().unwrap().remove(project_id);
        if let Some(project) = project {
            project.close();
        }
    }

    pub fn has(&self, project_id: &str) -> bool {
        self.0.lock().unwrap().contains_key(project_id)
    }
}

impl ProjectDatabases for Projects {
    type Database = Shared;

    fn open(&self, project_id: &str) -> Option<Shared> {
        self.0.lock().unwrap().get(project_id).cloned()
    }
}

impl WorkerDatabases for Projects {
    fn open_or_fail(&self, project_id: &str) -> Result<Shared, WorkerError> {
        self.open(project_id)
            .ok_or_else(|| WorkerError::ProjectClosed(project_id.to_owned()))
    }
}

pub fn no_timer() -> SyncWorkTimer {
    Arc::new(|_, _| {})
}

/// The rows of a query, as better-sqlite3 returns them.
pub fn query(connection: &Connection, sql: &str) -> rusqlite::Result<Value> {
    let mut statement = connection.prepare(sql)?;
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let mut members = Map::new();
        for (index, column) in columns.iter().enumerate() {
            let value = match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => json!(number),
                ValueRef::Real(number) => json!(number),
                ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                ValueRef::Blob(bytes) => json!(bytes),
            };
            members.insert(column.clone(), value);
        }
        Ok(Value::Object(members))
    })?;
    Ok(Value::Array(rows.collect::<Result<_, _>>()?))
}

/// A clock that stands still until something sleeps. Then it jumps to the first one that is due.
#[derive(Clone, Default)]
pub struct Timeline(Arc<Mutex<TimelineState>>);

#[derive(Default)]
struct TimelineState {
    now: f64,
    sleepers: Vec<(f64, tokio::sync::oneshot::Sender<()>)>,
}

impl Timeline {
    pub fn advance(&self, ms: f64) {
        self.0.lock().unwrap().now += ms;
    }

    /// Runs what was spawned until `done`, or until nothing sleeps.
    #[expect(clippy::panic, reason = "a helper of a test fails it by panicking")]
    pub async fn run(&self, done: impl Fn() -> bool) {
        for _ in 0..100_000 {
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            if done() {
                return;
            }
            let mut state = self.0.lock().unwrap();
            // Nobody waits for these any more.
            state.sleepers.retain(|(_, sleeper)| !sleeper.is_closed());
            let first = (0..state.sleepers.len())
                .min_by(|left, right| state.sleepers[*left].0.total_cmp(&state.sleepers[*right].0));
            let Some(first) = first else {
                return;
            };
            let (at, sleeper) = state.sleepers.remove(first);
            state.now = state.now.max(at);
            let _ = sleeper.send(());
        }
        panic!("it never ended");
    }
}

impl WorkClock for Timeline {
    fn now(&self) -> f64 {
        self.0.lock().unwrap().now
    }

    fn sleep(&self, ms: f64) -> Later<()> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let mut state = self.0.lock().unwrap();
        let at = state.now + ms;
        state.sleepers.push((at, sender));
        Box::pin(async move {
            let _ = receiver.await;
        })
    }

    fn yield_turn(&self) -> Later<()> {
        Box::pin(tokio::task::yield_now())
    }
}

/// `f32` has fewer digits than the numbers a recording was made from, so both go through it.
pub fn as_f32(vectors: Vec<Vec<f64>>) -> Vec<Vec<f32>> {
    #[expect(clippy::cast_possible_truncation, reason = "what Float32Array does")]
    let narrow = |vector: Vec<f64>| vector.into_iter().map(|value| value as f32).collect();
    vectors.into_iter().map(narrow).collect()
}

/// A model that answers the same whatever it is asked, and notes what that was.
pub struct Model {
    tag: String,
    dimensions: usize,
    noise_floor: f64,
    answer: Embedded,
    asked: Mutex<Vec<Value>>,
}

impl Model {
    /// `answer` is the vectors, null for none, or a text for a failure.
    pub fn new(tag: &str, dimensions: usize, noise_floor: f64, answer: Value) -> Self {
        Self {
            tag: tag.to_owned(),
            dimensions,
            noise_floor,
            answer: match answer {
                Value::Null => Ok(None),
                Value::String(_) => Err(EmbedError("timed out".to_owned())),
                vectors => Ok(Some(as_f32(serde_json::from_value(vectors).unwrap()))),
            },
            asked: Mutex::default(),
        }
    }

    pub fn asked(&self) -> Vec<Value> {
        self.asked.lock().unwrap().clone()
    }
}

impl Embedder for Model {
    fn embed(&self, texts: Vec<String>, options: EmbedOptions) -> Later<Embedded> {
        let mut noted = json!([texts, { "isQuery": options.is_query }]);
        if let Some(timeout_ms) = options.timeout_ms {
            noted[1] = json!({ "timeoutMs": timeout_ms, "isQuery": options.is_query });
        }
        self.asked.lock().unwrap().push(noted);
        Box::pin(std::future::ready(self.answer.clone()))
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn model_tag(&self) -> &str {
        &self.tag
    }

    fn noise_floor(&self) -> f64 {
        self.noise_floor
    }
}

/// What this thread writes to the log, from when it listens until this is gone.
pub struct Said {
    lines: Arc<Mutex<Vec<String>>>,
    _listening: tracing::subscriber::DefaultGuard,
}

struct Listener(Arc<Mutex<Vec<String>>>);

impl tracing::Subscriber for Listener {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        struct Line(String);
        impl tracing::field::Visit for Line {
            fn record_debug(&mut self, _: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0 = format!("{}{value:?}", self.0);
            }
        }
        let mut line = Line(String::new());
        event.record(&mut line);
        self.0.lock().unwrap().push(line.0);
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

impl Said {
    pub fn listen() -> Self {
        kangentic_port_fixtures::keep_every_line();
        let lines = Arc::new(Mutex::default());
        let listener = Listener(Arc::clone(&lines));
        Self {
            _listening: tracing::subscriber::set_default(listener),
            lines,
        }
    }

    pub fn says(&self, part: &str) -> bool {
        let lines = self.lines.lock().unwrap();
        lines.iter().any(|line| line.contains(part))
    }
}
