//! The summaries of the finished tasks against recordings of the original.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use common::{RecordedStamps, Shared, StillClock, no_timer};
use jiff::tz::TimeZone;
use kangentic_agent_common::clock::Clock;
use kangentic_config::outside::Later;
use kangentic_database::Stamps;
use kangentic_port_fixtures::Case;
use kangentic_retrieval_embedder::summary::pass::{
    SummaryPass, SummaryPassResult, run_summary_pass, summary_passes,
};
use kangentic_retrieval_embedder::summary::pass_store::{
    LocalSummaryStore, ReadSummaryCandidates, SaveSummaries, SummaryPassStore, WorkerSummaryStore,
};
use kangentic_retrieval_embedder::summary::prompt::{
    SummaryInput, build_summary_prompt, describe_reply_gaps, parse_summary_reply,
    summary_input_block, summary_input_hash, without_number_refs,
};
use kangentic_retrieval_embedder::summary::scheduler::{
    CancelTimer, RuntimeTimers, SummarySchedulerParts, Timers, create_summary_scheduler,
};
use kangentic_retrieval_embedder::summary::sources::{
    SummaryCandidate, changed_files_of, last_assistant_message, rank_changed_files,
    read_summary_fingerprint, task_change_texts,
};
use kangentic_retrieval_embedder::summary::store::{IndexedTaskRecords, SummaryRow, SummaryStore};
use kangentic_retrieval_index::app::Caught;
use kangentic_retrieval_index::calls::{CallError, CallTimeout, RetrievalCalls, WorkerFailure};
use kangentic_retrieval_index::connection::{IndexDatabase, IndexError};
use kangentic_retrieval_index::index_counts::SummaryCountSource;
use kangentic_retrieval_index::retrieval_service::{SummaryScheduler, SummaryWork, SummaryWriter};
use kangentic_retrieval_index::task_knowledge::{TaskKnowledgeLimits, read_task_knowledge};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{KnowledgeGraphSummaryCountsState, SummaryChoice};
use rusqlite::Connection;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};

fn load(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}

fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn asks_for_a_task_as_the_original_does() {
    for case in load("summary-block") {
        let input: SummaryInput = case.argument(0);
        case.assert_returns(
            &json!({ "block": summary_input_block(&input), "hash": summary_input_hash(&input) }),
        );
    }
    for case in load("summary-prompt") {
        case.assert_returns(&build_summary_prompt(
            &case.argument::<Vec<SummaryInput>>(0),
        ));
    }
}

#[test]
fn reads_a_reply() {
    for case in load("number-refs") {
        case.assert_returns(&without_number_refs(&case.argument::<String>(0)));
    }
    for case in load("summary-reply") {
        let (reply, count) = (case.argument::<String>(0), case.argument(1));
        let summaries: Vec<_> = parse_summary_reply(&reply, count).into_iter().collect();
        case.assert_returns(
            &json!({ "summaries": summaries, "gaps": describe_reply_gaps(&reply, count) }),
        );
    }
}

#[test]
fn reads_what_a_session_said_and_changed() {
    for case in load("last-message") {
        case.assert_returns(&last_assistant_message(&case.argument::<String>(0)));
    }
    for case in load("files-of-changes") {
        case.assert_returns(&changed_files_of(&case.argument::<String>(0)));
    }
    for case in load("ranked-files") {
        case.assert_returns(&rank_changed_files(&case.argument::<Vec<String>>(0)));
    }
}

fn local_store(database: &Shared) -> LocalSummaryStore<Shared> {
    LocalSummaryStore {
        projects: database.clone(),
        clock: Arc::new(StillClock::default()),
        timer: no_timer(),
        zone: TimeZone::UTC,
    }
}

fn recorded(answer: Result<impl Serialize, IndexError>) -> Value {
    match answer {
        Ok(answer) => serde_json::to_value(answer).unwrap(),
        Err(IndexError::Closed(_)) => json!({ "error": "no such project" }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

async fn table_step(database: &Shared, step: &[Value]) -> Value {
    let store = local_store(database);
    let text = |index: usize| step[index].as_str().unwrap();
    let on = |work: &dyn Fn(&Connection) -> Result<Value, IndexError>| {
        recorded(database.with(|connection| work(connection)))
    };
    match text(0) {
        "sql" => {
            database.on(|connection| connection.execute_batch(text(1)).unwrap());
            Value::Null
        }
        "candidates" => {
            let (project_id, skip) = (text(1).to_owned(), read(&step[2]));
            recorded(
                store
                    .candidates(&ReadSummaryCandidates { project_id, skip })
                    .await,
            )
        }
        "save" => {
            let (project_id, rows) = (text(1).to_owned(), read(&step[2]));
            recorded(store.save(&SaveSummaries { project_id, rows }))
        }
        "hashes" => on(&|connection| {
            let hashes = SummaryStore::new(connection).input_hashes()?;
            Ok(json!(hashes.into_iter().collect::<BTreeMap<_, _>>()))
        }),
        "for" => on(&|connection| {
            let summaries =
                SummaryStore::new(connection).summaries_for(&read::<Vec<_>>(&step[1]))?;
            Ok(json!(summaries.into_iter().collect::<Vec<_>>()))
        }),
        name @ ("entries" | "all") => on(&|connection| {
            let store = SummaryStore::new(connection);
            let entries = if name == "all" {
                let mut all = store.all()?;
                all.sort_keys();
                all
            } else {
                store.entries_for(&read::<Vec<_>>(&step[1]))?
            };
            let entries = entries
                .into_iter()
                .map(|(id, entry)| (id, entry.text, entry.written_at));
            Ok(json!(entries.collect::<Vec<_>>()))
        }),
        "writtenWith" => on(&|connection| Ok(json!(SummaryStore::new(connection).written_with()?))),
        "mark" => on(&|connection| {
            let (store, choice) = (
                SummaryStore::new(connection),
                read::<SummaryChoice>(&step[1]),
            );
            let count = store.count_not_written_with(&choice)?;
            Ok(json!([count, store.mark_for_rewrite(&choice)?]))
        }),
        "counts" => on(&|connection| {
            let store = SummaryStore::new(connection);
            Ok(json!([
                store.count()?,
                store.awaiting_rewrite()?,
                store.fingerprint()?
            ]))
        }),
        "orphans" => on(&|connection| Ok(json!(SummaryStore::new(connection).remove_orphans()?))),
        "fingerprint" => on(&|connection| Ok(json!(read_summary_fingerprint(connection)?))),
        "knowledge" => on(&|connection| {
            let (ids, limits) = (read::<Vec<_>>(&step[1]), TaskKnowledgeLimits::default());
            Ok(json!(read_task_knowledge(
                connection,
                &ids,
                limits,
                &IndexedTaskRecords
            )?))
        }),
        "texts" => on(&|connection| Ok(json!(task_change_texts(connection, text(1))?))),
        name => panic!("no step {name}"),
    }
}

#[tokio::test]
async fn keeps_and_finds_summaries_as_the_original_does() {
    for case in load("summary-table") {
        let database = Shared::project();
        database.on(|connection| {
            connection
                .pragma_update(None, "foreign_keys", false)
                .unwrap()
        });
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            answers.push(table_step(&database, &step).await);
        }
        case.assert_returns(&answers);
    }
}

thread_local! {
    static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Keeps the lines about replies, each thread its own. It is there for the whole process, because `tracing`
/// remembers of a line that nobody listens.
struct Lines;

fn listen_to_lines() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(Lines))
            .unwrap();
    });
}

impl<S: tracing::Subscriber> Layer<S> for Lines {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        struct Message(String);
        impl tracing::field::Visit for Message {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    write!(self.0, "{value:?}").unwrap();
                }
            }
        }
        let mut message = Message(String::new());
        event.record(&mut message);
        if message.0.starts_with("[retrieval] summary reply") {
            LINES.with_borrow_mut(|lines| lines.push(message.0));
        }
    }
}

fn locked() -> CallError {
    CallError::Failed(WorkerFailure {
        message: "database is locked".to_owned(),
        name: None,
        code: None,
    })
}

fn caught(message: &str) -> Caught {
    Box::new(CaughtError {
        message: message.to_owned(),
        ..CaughtError::default()
    })
}

/// A board with this many tasks.
#[derive(Default)]
struct ScriptedStore {
    tasks: Option<usize>,
    save_fails: bool,
    skipped: Mutex<Vec<String>>,
    saved: Mutex<Option<Vec<SummaryRow>>>,
}

impl SummaryPassStore for ScriptedStore {
    fn candidates(
        &self,
        request: ReadSummaryCandidates,
    ) -> Later<Result<Vec<SummaryCandidate>, CallError>> {
        *self.skipped.lock().unwrap() = request.skip;
        let candidate = |index| SummaryCandidate {
            input: SummaryInput {
                task_id: format!("t{index}"),
                title: format!("Task {index}"),
                description: String::new(),
                changed_files: Vec::new(),
                commits: Vec::new(),
                closing_messages: Vec::new(),
            },
            hash: format!("hash-{index}"),
            last_activity_ms: 0,
        };
        let tasks = self.tasks.map(|tasks| (0..tasks).map(candidate).collect());
        Box::pin(std::future::ready(tasks.ok_or_else(locked)))
    }

    fn save(&self, request: SaveSummaries) -> Later<Result<usize, CallError>> {
        let count = request.rows.len();
        *self.saved.lock().unwrap() = Some(request.rows);
        let answer = if self.save_fails {
            Err(locked())
        } else {
            Ok(count)
        };
        Box::pin(std::future::ready(answer))
    }
}

struct PassStamps;

impl Stamps for PassStamps {
    fn now(&self) -> String {
        "2026-12-01T00:00:00.000Z".to_owned()
    }

    fn new_id(&self) -> String {
        RecordedStamps.new_id()
    }
}

#[tokio::test]
async fn writes_the_summaries_of_a_pass() {
    listen_to_lines();
    for case in load("summary-pass") {
        let script: Value = case.argument(0);
        let replies = |name: &str| -> VecDeque<Option<String>> {
            script.get(name).map(read).unwrap_or_default()
        };
        let waiting = Mutex::new((replies("replies"), replies("lone")));
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let goings = Arc::new(AtomicUsize::new(0));
        let times = script["times"]
            .as_u64()
            .map_or(usize::MAX, |times| usize::try_from(times).unwrap());
        let store = ScriptedStore {
            tasks: read(&script["tasks"]),
            save_fails: script.get("saves").is_some(),
            ..ScriptedStore::default()
        };
        let (heard, counted) = (Arc::clone(&asked), Arc::clone(&goings));
        let pass = SummaryPass {
            project_id: "p".to_owned(),
            writer: SummaryWriter {
                agent: "claude".to_owned(),
                model: Some("sonnet".to_owned()),
                effort: None,
                write: Arc::new(move |prompt| {
                    let titles = prompt
                        .lines()
                        .filter_map(|line| line.strip_prefix("Title: Task "));
                    heard
                        .lock()
                        .unwrap()
                        .push(titles.collect::<Vec<_>>().join(" "));
                    let mut waiting = waiting.lock().unwrap();
                    let batch = waiting.0.pop_front();
                    let reply = batch.or_else(|| waiting.1.pop_front());
                    let reply = reply.unwrap_or_else(|| Some("D1: Alone.".to_owned()));
                    Box::pin(std::future::ready(reply.ok_or_else(|| caught("quota"))))
                }),
            },
            max_batches: read(&script["maxBatches"]),
            should_continue: Arc::new(move || counted.fetch_add(1, Ordering::Relaxed) < times),
            skip: script.get("skip").map(read).unwrap_or_default(),
        };
        let result = run_summary_pass(&pass, &store, &PassStamps).await;
        case.assert_returns(&json!({
            "result": result,
            "asked": *asked.lock().unwrap(),
            "saved": *store.saved.lock().unwrap(),
            "skipped": *store.skipped.lock().unwrap(),
            "lines": LINES.take(),
            "goings": goings.load(Ordering::Relaxed),
        }));
    }
}

// "runs the batches of a pass side by side" and "asks at most maxBatches tasks at once" of the original's
// `task-summaries.test.ts`.
#[tokio::test(start_paused = true)]
async fn asks_side_by_side() {
    let in_flight = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
    let counted = Arc::clone(&in_flight);
    let write = Arc::new(move |prompt: String| -> Later<Result<String, Caught>> {
        let counted = Arc::clone(&counted);
        Box::pin(async move {
            let now = counted.0.fetch_add(1, Ordering::Relaxed) + 1;
            counted.1.fetch_max(now, Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(5)).await;
            counted.0.fetch_sub(1, Ordering::Relaxed);
            let is_batch_that_misses = prompt.contains("\"D10\"") && prompt.contains("Task 0\n");
            let tasks = prompt.matches("<task label=").count();
            let labels = (1..=tasks).map(|label| format!("D{label}: Summary."));
            Ok(if is_batch_that_misses {
                "No.".to_owned()
            } else {
                labels.collect::<Vec<_>>().join("\n")
            })
        })
    });
    let writer = SummaryWriter {
        agent: "claude".to_owned(),
        model: None,
        effort: None,
        write,
    };
    let store = ScriptedStore {
        tasks: Some(30),
        ..ScriptedStore::default()
    };
    let started = tokio::time::Instant::now();
    let run = summary_passes(Arc::new(store), Arc::new(PassStamps));
    let result = run(SummaryPass {
        project_id: "p".to_owned(),
        writer,
        max_batches: 3,
        should_continue: Arc::new(|| true),
        skip: Vec::new(),
    })
    .await;
    assert_eq!((result.written, result.remaining), (30, 0));
    // One round for the three batches, and four for the ten tasks of the batch that missed.
    assert_eq!(started.elapsed(), Duration::from_secs(25));
    assert_eq!(in_flight.1.load(Ordering::Relaxed), 3);
}

/// Answers from the store of the worker, as `summary.candidates` and `summary.save` arrive there.
struct Worker {
    database: Shared,
    asked: Mutex<Vec<(&'static str, CallTimeout)>>,
}

impl RetrievalCalls for Worker {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        self.asked.lock().unwrap().push((method, timeout));
        let store = local_store(&self.database);
        Box::pin(async move {
            Ok(match method {
                "summary.candidates" => json!(store.candidates(&read(&params)).await.unwrap()),
                "summary.save" => json!(store.save(&read(&params)).unwrap()),
                _ => panic!("no method {method}"),
            })
        })
    }

    fn notify_running(&self, _: &'static str, _: Value) {}

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

#[tokio::test]
async fn a_pass_reads_and_writes_through_the_worker() {
    let database = Shared::project();
    database.on(|connection| {
        connection
            .execute_batch(
                "DELETE FROM swimlanes; INSERT INTO swimlanes (id, name, role, position, created_at) VALUES ('done', 'Done', 'done', 0, 't');
                 INSERT INTO tasks (id, title, description, swimlane_id, position, created_at, updated_at) VALUES ('t1', 'One', '', 'done', 0, 't', 't')",
            )
            .unwrap();
    });
    let worker = Arc::new(Worker {
        database: database.clone(),
        asked: Mutex::default(),
    });
    let run = summary_passes(
        Arc::new(WorkerSummaryStore(worker.clone())),
        Arc::new(PassStamps),
    );
    let pass = || SummaryPass {
        project_id: "p".to_owned(),
        writer: SummaryWriter {
            agent: "claude".to_owned(),
            model: None,
            effort: Some("low".to_owned()),
            write: Arc::new(|_| Box::pin(std::future::ready(Ok("D1: It is done.".to_owned())))),
        },
        max_batches: 3,
        should_continue: Arc::new(|| true),
        skip: Vec::new(),
    };
    assert_eq!(run(pass()).await.written, 1);
    // It is current now.
    assert_eq!(run(pass()).await, SummaryPassResult::default());
    assert_eq!(
        *worker.asked.lock().unwrap(),
        [
            ("summary.candidates", CallTimeout::Never),
            ("summary.save", CallTimeout::Never),
            ("summary.candidates", CallTimeout::Never),
        ]
    );
}

const PROJECTS: [&str; 3] = ["a", "b", "c"];

type Fire = Box<dyn FnOnce() + Send>;

/// The delay in milliseconds, and what it runs. `None` once it fired or was ended.
type HandTimer = Option<(u128, Fire)>;

/// Timers that a step fires.
#[derive(Clone, Default)]
struct HandTimers(Arc<Mutex<Vec<HandTimer>>>);

impl HandTimers {
    fn live(&self) -> Vec<(usize, u128)> {
        let timers = self.0.lock().unwrap();
        let live = timers.iter().enumerate();
        live.filter_map(|(index, timer)| Some((index, timer.as_ref()?.0)))
            .collect()
    }

    fn fire(&self, pick: usize) {
        let live = self.live();
        if let Some((index, _)) = live.get(pick % live.len().max(1)) {
            let timer = self.0.lock().unwrap()[*index].take();
            (timer.unwrap().1)();
        }
    }
}

impl Timers for HandTimers {
    fn after(&self, delay: Duration, fire: Fire) -> CancelTimer {
        let mut timers = self.0.lock().unwrap();
        timers.push(Some((delay.as_millis(), fire)));
        let (index, all) = (timers.len() - 1, self.clone());
        Box::new(move || all.0.lock().unwrap()[index] = None)
    }
}

type Gate = Option<(String, Vec<tokio::sync::oneshot::Sender<()>>)>;

/// The service around the scheduler, as the steps set it.
struct ScriptedWork {
    is_enabled: AtomicBool,
    writer: Mutex<String>,
    before: Mutex<String>,
    fingerprints: Mutex<HashMap<String, Option<String>>>,
    held: Mutex<Gate>,
    pushes: Mutex<Vec<String>>,
    asks: Arc<Mutex<Vec<String>>>,
    /// The one that asks, for what its listener reads.
    scheduler: OnceLock<Weak<dyn SummaryScheduler>>,
}

impl Default for ScriptedWork {
    fn default() -> Self {
        let print = |project: &str| (project.to_owned(), Some(format!("{project}1")));
        Self {
            is_enabled: AtomicBool::new(true),
            writer: Mutex::new("ok".to_owned()),
            before: Mutex::new("ok".to_owned()),
            fingerprints: Mutex::new(PROJECTS.into_iter().map(print).collect()),
            held: Mutex::default(),
            pushes: Mutex::default(),
            asks: Arc::default(),
            scheduler: OnceLock::new(),
        }
    }
}

impl ScriptedWork {
    /// Notes the question, and answers once the gate is open.
    fn at<T: Send + 'static>(&self, stage: &str, project_id: &str, answer: T) -> Later<T> {
        self.asks
            .lock()
            .unwrap()
            .push(format!("{stage} {project_id}"));
        let mut gate = None;
        if let Some((_, waiting)) = self
            .held
            .lock()
            .unwrap()
            .as_mut()
            .filter(|(held, _)| held == stage)
        {
            let (open, opened) = tokio::sync::oneshot::channel();
            waiting.push(open);
            gate = Some(opened);
        }
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            answer
        })
    }

    fn release(&self) {
        let held = self.held.lock().unwrap().take();
        for open in held.into_iter().flat_map(|(_, waiting)| waiting) {
            let _ = open.send(());
        }
    }
}

fn unavailable() -> CallError {
    CallError::Unavailable("not now".to_owned())
}

impl SummaryWork for ScriptedWork {
    fn is_enabled(&self) -> bool {
        self.is_enabled.load(Ordering::Relaxed)
    }

    fn read_fingerprint(&self, project_id: &str) -> Later<Result<Option<String>, CallError>> {
        let print = self.fingerprints.lock().unwrap()[project_id].clone();
        let answer = match print.as_deref() {
            Some("fails") => Err(unavailable()),
            _ => Ok(print),
        };
        self.at("print", project_id, answer)
    }

    fn resolve_writer(&self, project_id: &str) -> Later<Result<Option<SummaryWriter>, Caught>> {
        let answer = match self.writer.lock().unwrap().as_str() {
            "fails" => Err(caught("no agent")),
            "none" => Ok(None),
            _ => Ok(Some(SummaryWriter {
                agent: "claude".to_owned(),
                model: None,
                effort: None,
                write: Arc::new(|_| Box::pin(std::future::ready(Ok(String::new())))),
            })),
        };
        self.at("writer", project_id, answer)
    }

    fn before_pass(&self, project_id: &str) -> Later<Result<(), CallError>> {
        let fails = *self.before.lock().unwrap() == "fails";
        let answer = if fails { Err(unavailable()) } else { Ok(()) };
        self.at("before", project_id, answer)
    }

    fn on_written(&self, project_id: &str, caught_up: bool) {
        let scheduler = self.scheduler.get().and_then(Weak::upgrade).unwrap();
        let skipped = scheduler.skipped(project_id);
        let written = format!("written {project_id} {caught_up} {skipped}");
        self.asks.lock().unwrap().push(written);
    }

    fn on_status_changed(&self, project_id: &str) {
        self.pushes.lock().unwrap().push(project_id.to_owned());
    }
}

#[derive(Default)]
struct HandClock(AtomicI64);

impl Clock for HandClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

type Running = (
    tokio::sync::oneshot::Sender<SummaryPassResult>,
    Arc<dyn Fn() -> bool + Send + Sync>,
);

/// A scheduler with everything around it in the hand of the steps.
struct Stage {
    scheduler: Arc<dyn SummaryScheduler>,
    work: Arc<ScriptedWork>,
    timers: HandTimers,
    clock: Arc<HandClock>,
    running: Arc<Mutex<VecDeque<Running>>>,
}

impl Stage {
    fn new() -> Self {
        let work = Arc::new(ScriptedWork::default());
        let clock = Arc::new(HandClock(AtomicI64::new(1_000)));
        let (timers, running) = (
            HandTimers::default(),
            Arc::<Mutex<VecDeque<Running>>>::default(),
        );
        let (passes, asks) = (Arc::clone(&running), Arc::clone(&work.asks));
        let parts = SummarySchedulerParts {
            run_pass: Arc::new(move |pass| {
                let line = format!(
                    "pass {} {} [{}]",
                    pass.project_id,
                    pass.max_batches,
                    pass.skip.join(" ")
                );
                asks.lock().unwrap().push(line);
                let (finish, finished) = tokio::sync::oneshot::channel();
                passes
                    .lock()
                    .unwrap()
                    .push_back((finish, pass.should_continue));
                Box::pin(async move { finished.await.unwrap() })
            }),
            timers: Arc::new(timers.clone()),
            clock: clock.clone(),
            runtime: Handle::current(),
        };
        let scheduler = create_summary_scheduler(parts)(work.clone());
        assert!(work.scheduler.set(Arc::downgrade(&scheduler)).is_ok());
        Self {
            scheduler,
            work,
            timers,
            clock,
            running,
        }
    }

    fn step(&self, step: &[Value]) {
        let text = |index: usize| step[index].as_str().unwrap();
        let count = |value: &Value| {
            value
                .as_u64()
                .map_or(0, |count| usize::try_from(count).unwrap())
        };
        match text(0) {
            "request" => self.scheduler.request(text(1)),
            "invalidate" => self.scheduler.invalidate(text(1)),
            "endBackoff" => self.scheduler.end_backoff(text(1)),
            "dispose" => self.scheduler.dispose(),
            "finish" => {
                let nothing = json!({});
                let given = step.get(1).unwrap_or(&nothing);
                let result = SummaryPassResult {
                    written: count(&given["written"]),
                    remaining: count(&given["remaining"]),
                    unanswered: given.get("unanswered").map(read).unwrap_or_default(),
                    failed: given["failed"] == true,
                    call_failed: given["callFailed"] == true,
                };
                let pass = self.running.lock().unwrap().pop_front();
                if let Some((finish, _)) = pass {
                    finish.send(result).unwrap();
                }
            }
            "fire" => self.timers.fire(count(&step[1])),
            "clock" => {
                self.clock.0.fetch_add(read(&step[1]), Ordering::Relaxed);
            }
            "enable" => self
                .work
                .is_enabled
                .store(read(&step[1]), Ordering::Relaxed),
            "answer" => {
                for (name, answer) in step[1].as_object().unwrap() {
                    let held = if name == "writer" {
                        &self.work.writer
                    } else {
                        &self.work.before
                    };
                    *held.lock().unwrap() = read(answer);
                }
            }
            "print" => {
                let print = read(&step[2]);
                self.work
                    .fingerprints
                    .lock()
                    .unwrap()
                    .insert(text(1).to_owned(), print);
            }
            "hold" => {
                self.work.release();
                *self.work.held.lock().unwrap() = Some((text(1).to_owned(), Vec::new()));
            }
            "release" => self.work.release(),
            name => panic!("no step {name}"),
        }
    }

    /// How the scheduler stands, as the recording writes it.
    fn shown(&self) -> String {
        let status = PROJECTS.map(|project| {
            let status = self.scheduler.status(project);
            let name = match status.state {
                KnowledgeGraphSummaryCountsState::Idle => "i",
                KnowledgeGraphSummaryCountsState::Writing => "w",
                KnowledgeGraphSummaryCountsState::Retrying => "r",
            };
            let retry_at = status
                .retry_at_ms
                .map(|at| at.to_string())
                .unwrap_or_default();
            format!("{name}{retry_at}/{}", self.scheduler.skipped(project))
        });
        let rate = self.scheduler.written_per_minute();
        let rate = rate
            .map(|rate| js::stringify(&json!(rate)))
            .unwrap_or_default();
        let pushes = std::mem::take(&mut *self.work.pushes.lock().unwrap());
        let timers = self.timers.live();
        let timers = timers
            .iter()
            .map(|(index, delay)| format!("{index}:{delay}"));
        let running = self.running.lock().unwrap();
        let going = running
            .iter()
            .map(|(_, goes_on)| if goes_on() { '+' } else { '-' });
        format!(
            "{} | {rate} | {} | {} | {}",
            status.join(" "),
            pushes.join(" "),
            timers.collect::<Vec<_>>().join(" "),
            going.collect::<String>()
        )
    }
}

#[tokio::test]
async fn runs_the_passes_when_the_original_does() {
    for case in load("summary-scheduler") {
        let stage = Stage::new();
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            stage.step(&step);
            answers.push(stage.shown());
            for _ in 0..30 {
                tokio::task::yield_now().await;
            }
            let shown = stage.shown();
            let asks = std::mem::take(&mut *stage.work.asks.lock().unwrap());
            answers.push(format!("{shown} | {}", asks.join(", ")));
        }
        case.assert_returns(&answers);
    }
}

#[tokio::test(start_paused = true)]
async fn the_timers_of_the_runtime_fire_once_and_can_be_ended() {
    let fired = Arc::new(AtomicUsize::new(0));
    let count = || -> Fire {
        let fired = Arc::clone(&fired);
        Box::new(move || {
            fired.fetch_add(1, Ordering::Relaxed);
        })
    };
    let timers = RuntimeTimers(Handle::current());
    let _kept = timers.after(Duration::from_secs(1), count());
    timers.after(Duration::from_secs(1), count())();
    tokio::time::sleep(Duration::from_millis(999)).await;
    assert_eq!(fired.load(Ordering::Relaxed), 0);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(fired.load(Ordering::Relaxed), 1);
}

/// Asked by many threads at once, it still runs one pass at a time and ends with nothing left to do.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn runs_one_pass_at_a_time_on_many_threads() {
    let (now, most, passes) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    );
    let counted = (Arc::clone(&now), Arc::clone(&most), Arc::clone(&passes));
    let parts = SummarySchedulerParts {
        run_pass: Arc::new(move |_| {
            let (now, most, passes) = counted.clone();
            Box::pin(async move {
                most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::task::yield_now().await;
                now.fetch_sub(1, Ordering::SeqCst);
                let pass = passes.fetch_add(1, Ordering::SeqCst);
                SummaryPassResult {
                    failed: pass % 3 == 0,
                    call_failed: pass % 6 == 0,
                    ..SummaryPassResult::default()
                }
            })
        }),
        timers: Arc::new(HandTimers::default()),
        clock: Arc::new(HandClock::default()),
        runtime: Handle::current(),
    };
    let work = Arc::new(ScriptedWork::default());
    let scheduler = create_summary_scheduler(parts)(work);
    let asking = (0..8).map(|index: usize| {
        let scheduler = Arc::clone(&scheduler);
        tokio::spawn(async move {
            for turn in 0..200 {
                let project = PROJECTS[(index + turn) % 3];
                scheduler.request(project);
                scheduler.status(project);
                if turn % 5 == 0 {
                    scheduler.invalidate(project);
                }
                tokio::task::yield_now().await;
            }
        })
    });
    for asked in asking.collect::<Vec<_>>() {
        asked.await.unwrap();
    }
    let is_busy = || {
        let writing = KnowledgeGraphSummaryCountsState::Writing;
        PROJECTS.iter().any(|project| {
            scheduler.end_backoff(project);
            scheduler.status(project).state == writing
        })
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        while is_busy() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(most.load(Ordering::SeqCst), 1);
    assert!(passes.load(Ordering::SeqCst) > 10);
}

/// The app may change a setting on any thread of its own, and the service asks for a pass right there.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_thread_outside_the_runtime_may_ask() {
    let passes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&passes);
    let parts = SummarySchedulerParts {
        run_pass: Arc::new(move |_| {
            let remaining = usize::from(counted.fetch_add(1, Ordering::SeqCst) == 0);
            Box::pin(std::future::ready(SummaryPassResult {
                remaining,
                ..SummaryPassResult::default()
            }))
        }),
        timers: Arc::new(RuntimeTimers(Handle::current())),
        clock: Arc::new(HandClock::default()),
        runtime: Handle::current(),
    };
    std::thread::spawn(move || {
        let scheduler = create_summary_scheduler(parts)(Arc::new(ScriptedWork::default()));
        scheduler.request("a");
        // The second pass is the one the timer starts.
        let started = std::time::Instant::now();
        while passes.load(Ordering::SeqCst) < 2 {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "no second pass"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        scheduler.invalidate("a");
        scheduler.dispose();
    })
    .join()
    .unwrap();
}
