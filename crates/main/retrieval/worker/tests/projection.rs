//! Whole maps against what the original builds, with the order of its work and the length of every rest.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_config::outside::{Later, SyncWorkTimer};
use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::vec::mark_vec_capable;
use kangentic_retrieval_index::write_budget::WorkClock;
use kangentic_retrieval_worker::graph::neighbors::{Neighbor, NeighborList};
use kangentic_retrieval_worker::graph::projection::{
    DUTY_CYCLE, ProjectionPass, SCAN_BATCH, is_projection_fresh, node_neighbor_lists,
    projection_sleep_ms, read_cached_projection,
};
use kangentic_retrieval_worker::graph::service::{GraphDeps, GraphService, build_percent};
use kangentic_shared_types::{
    KnowledgeGraphBuildProgressStage as Stage, KnowledgeGraphProjection, Number,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::common;
use common::{RecordedStamps, Shared, Timeline, query};

fn recorded(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// What a timed piece of work takes, as in the recording.
const WORK_MS: f64 = 7.0;
/// 2026-12-24T09:08:07.654Z
const NOW_MS: f64 = 1_798_103_287_654.0;

type Trace = Arc<Mutex<Vec<Value>>>;

/// Another step, right after the `left`th piece of work with this label.
struct During {
    left: u64,
    label: String,
    step: Box<dyn FnOnce()>,
}

thread_local! {
    static DURING: RefCell<Option<During>> = const { RefCell::new(None) };
}

fn worked(label: &str) {
    let due = DURING.with_borrow_mut(|during| {
        during.take_if(|during| {
            if during.label == label {
                during.left -= 1;
            }
            during.left == 0
        })
    });
    if let Some(during) = due {
        (during.step)();
    }
}
type BeforeSleep = Box<dyn Fn(u32) + Send + Sync>;

/// The clock of the recording: it notes every sleep.
#[derive(Clone, Default)]
struct Recorded {
    timeline: Timeline,
    trace: Trace,
    sleeps: Arc<AtomicU32>,
    before_sleep: Arc<Mutex<Option<BeforeSleep>>>,
    /// What each step of the layout takes. Nothing in a recording.
    layout_step_ms: u32,
}

impl Recorded {
    fn note(&self, entry: Value) {
        self.trace.lock().unwrap().push(entry);
    }

    /// All neighbors are known, and the points have no place yet.
    fn is_laying_out(&self) -> bool {
        let trace = self.trace.lock().unwrap();
        let told = trace.iter().rfind(|entry| entry[0] == "at");
        told.is_some_and(|told| *told == json!(["at", "placing", 0.5]))
    }

    fn timer(&self) -> SyncWorkTimer {
        let own = self.clone();
        Arc::new(move |label, _| {
            own.note(json!(["work", label]));
            worked(label);
            own.timeline.advance(WORK_MS);
        })
    }
}

impl WorkClock for Recorded {
    fn now(&self) -> f64 {
        if self.layout_step_ms > 0 && self.is_laying_out() {
            self.timeline.advance(self.layout_step_ms.into());
        }
        self.timeline.now()
    }

    fn sleep(&self, ms: f64) -> Later<()> {
        let count = self.sleeps.fetch_add(1, Ordering::Relaxed) + 1;
        self.note(json!(["sleep", Number::new(ms)]));
        if let Some(before) = &*self.before_sleep.lock().unwrap() {
            before(count);
        }
        self.timeline.sleep(ms.round())
    }

    fn yield_turn(&self) -> Later<()> {
        self.timeline.yield_turn()
    }
}

fn agent_name(session_type: &str) -> Option<String> {
    (session_type == "claude_agent").then(|| "Claude Code".to_owned())
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PassOptions {
    model_tag: Option<String>,
    dimensions: Option<usize>,
    duty_cycle: Option<f64>,
    scan_batch: Option<usize>,
    abort_at: Option<u32>,
    sql_at: Option<(u32, String)>,
}

struct World {
    database: Shared,
    clock: Recorded,
    graph: GraphService<Shared>,
    last_key: RefCell<Option<String>>,
}

impl World {
    fn new() -> Self {
        let database = Shared::project();
        let clock = Recorded::default();
        let (changed, progressed, epoch) = (clock.clone(), clock.clone(), clock.clone());
        let graph = GraphService::new(GraphDeps {
            databases: Arc::new(database.clone()),
            clock: Arc::new(clock.clone()),
            epoch_ms: Box::new(move || NOW_MS + epoch.now()),
            timer: clock.timer(),
            stamps: Arc::new(RecordedStamps),
            agent_names: Arc::new(agent_name),
            on_changed: Box::new(move |project| changed.note(json!(["changed", project]))),
            on_build_progress: Box::new(move |project, progress| {
                progressed.note(json!(["progress", project, progress]));
            }),
        });
        Self {
            database,
            clock,
            graph,
            last_key: RefCell::new(None),
        }
    }

    async fn pass(&self, options: PassOptions) -> Value {
        let aborted = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.clock.sleeps.store(0, Ordering::Relaxed);
        let (database, abort) = (self.database.clone(), Arc::clone(&aborted));
        *self.clock.before_sleep.lock().unwrap() = Some(Box::new(move |count| {
            if options.abort_at == Some(count) {
                abort.store(true, Ordering::Relaxed);
            }
            if let Some((_, sql)) = options.sql_at.as_ref().filter(|(at, _)| *at == count) {
                database
                    .on(|connection| connection.execute_batch(sql))
                    .unwrap();
            }
        }));
        let answer: Rc<RefCell<Option<Value>>> = Rc::default();
        let (database, clock, result) = (
            self.database.clone(),
            self.clock.clone(),
            Rc::clone(&answer),
        );
        tokio::task::spawn_local(async move {
            let ran = ProjectionPass {
                database: &database,
                model_tag: options.model_tag.as_deref().unwrap_or("m@8"),
                dimensions: options.dimensions.unwrap_or(8),
                duty_cycle: options.duty_cycle.unwrap_or(DUTY_CYCLE),
                scan_batch: options.scan_batch.unwrap_or(SCAN_BATCH),
                waits_to_write: true,
                clock: &clock,
                timer: &clock.timer(),
                stamps: &RecordedStamps,
                agent_names: &agent_name,
                aborted: &|| aborted.load(Ordering::Relaxed),
                on_progress: &|stage, share| clock.note(json!(["at", stage, Number::new(share)])),
            }
            .run()
            .await;
            *result.borrow_mut() = Some(match ran {
                Ok(None) => Value::Null,
                Ok(Some((map, counts))) => json!({
                    "map": serde_json::to_string(&map).unwrap(),
                    "counts": {
                        "documents": counts.documents,
                        "documentsRead": counts.documents_read,
                        "vectorsRead": counts.vectors_read,
                    },
                }),
                Err(error) => json!({ "error": error.to_string() }),
            });
        });
        self.clock.timeline.run(|| answer.borrow().is_some()).await;
        *self.clock.before_sleep.lock().unwrap() = None;
        answer.take().unwrap()
    }

    /// `during` of the recording.
    fn put_off(&self, arguments: &[Value]) {
        let (graph, database) = (self.graph.clone(), self.database.clone());
        let step: Vec<Value> = serde_json::from_value(arguments[2].clone()).unwrap();
        let run = move || match step[0].as_str().unwrap() {
            "requestNames" => graph.request_region_names("p", step[1].as_bool().unwrap()),
            "forget" => graph.forget("p"),
            "sql" => database
                .on(|connection| connection.execute_batch(step[1].as_str().unwrap()))
                .unwrap(),
            other => unreachable!("no step {other}"),
        };
        DURING.set(Some(During {
            left: arguments[0].as_u64().unwrap(),
            label: arguments[1].as_str().unwrap().to_owned(),
            step: Box::new(run),
        }));
    }

    async fn step(&self, name: &str, arguments: &[Value]) -> Value {
        let text = |index: usize| arguments[index].as_str().unwrap();
        let answered = |result: Result<Value, String>| {
            result.unwrap_or_else(|error| json!({ "error": error }))
        };
        match name {
            "sql" => self
                .database
                .on(|connection| connection.execute_batch(text(0)))
                .unwrap(),
            "query" => {
                return self
                    .database
                    .on(|connection| query(connection, text(0)).unwrap());
            }
            "vectors" => {
                self.database.on(|connection| {
                    mark_vec_capable(connection);
                    connection
                        .execute_batch(
                            "CREATE TABLE memory_vec_conversation (rowid INTEGER PRIMARY KEY, embedding BLOB)",
                        )
                        .unwrap();
                });
                return self
                    .database
                    .on(|connection| json!(RetrievalStore::new(connection).has_vec()));
            }
            "pass" => {
                return self
                    .pass(serde_json::from_value(arguments[0].clone()).unwrap())
                    .await;
            }
            "advance" => self.clock.timeline.advance(arguments[0].as_f64().unwrap()),
            "settle" => self.clock.timeline.run(|| false).await,
            "namesOn" => self
                .graph
                .set_summary_names_on(arguments[0].as_bool().unwrap()),
            "refresh" => {
                let dimensions = Number::new(arguments[1].as_f64().unwrap());
                return json!(self.graph.mark_dirty("p", text(0), dimensions));
            }
            "snapshot" => {
                let last = self.last_key.borrow().clone();
                let known = match arguments[1].as_str() {
                    Some("last") => last,
                    known => known.map(str::to_owned),
                };
                let wire = self.graph.snapshot("p", text(0), known.as_deref());
                let wire = wire.map_err(|error| error.to_string());
                if let Ok(wire) = &wire {
                    self.last_key.replace(wire.projection_key.clone().flatten());
                }
                return answered(wire.map(|wire| json!(wire)));
            }
            "projection" => {
                let projection = self
                    .graph
                    .projection("p")
                    .map_err(|error| error.to_string());
                return answered(projection.map(|projection| json!(projection)));
            }
            "requestNames" => self
                .graph
                .request_region_names("p", arguments[0].as_bool().unwrap()),
            "forget" => self.graph.forget("p"),
            "during" => self.put_off(arguments),
            other => unreachable!("no step {other}"),
        }
        Value::Null
    }
}

async fn replay(fixture: &str) {
    for case in recorded(fixture) {
        let steps: Vec<Vec<Value>> = case.argument(0);
        let world = World::new();
        let mut made = Vec::new();
        for step in &steps {
            let answer = world.step(step[0].as_str().unwrap(), &step[1..]).await;
            let trace = std::mem::take(&mut *world.clock.trace.lock().unwrap());
            made.push(json!({ "answer": answer, "trace": trace }));
        }
        case.assert_returns(&made);
    }
}

#[tokio::test]
async fn a_pass_builds_the_map_of_the_original_in_its_order() {
    tokio::task::LocalSet::new()
        .run_until(replay("map-pass"))
        .await;
}

/// So a map of thousands of points leaves turns to whoever else asks the worker.
#[tokio::test]
async fn the_layout_rests_between_its_steps() {
    let laid_out = async {
        // The first recorded pass over 60 conversations.
        let steps: Vec<Vec<Value>> = recorded("map-pass").swap_remove(5).argument(0);
        let mut world = World::new();
        world.clock.layout_step_ms = 5;
        for step in &steps {
            world.step(step[0].as_str().unwrap(), &step[1..]).await;
        }
        let trace = world.clock.trace.lock().unwrap();
        let place = |share: f64| {
            let told = json!(["at", "placing", share]);
            trace.iter().position(|entry| *entry == told).unwrap()
        };
        let rests = &trace[place(0.5)..place(0.75)];
        rests.iter().filter(|entry| entry[0] == "sleep").count()
    };
    let rests = tokio::task::LocalSet::new().run_until(laid_out).await;
    // The layout has 200 steps, and 12 ms are over after at most three of them.
    assert!(rests > 60, "{rests} rests");
}

#[tokio::test]
async fn the_service_tells_and_keeps_what_the_original_does() {
    tokio::task::LocalSet::new()
        .run_until(replay("map-service"))
        .await;
}

#[test]
fn a_pass_rests_in_proportion_to_its_work() {
    for case in recorded("map-rest") {
        case.assert_returns(&projection_sleep_ms(case.argument(0), case.argument(1)));
    }
}

#[test]
fn a_build_never_says_it_is_whole() {
    for case in recorded("map-percent") {
        case.assert_returns(&build_percent(case.argument::<Stage>(0), case.argument(1)));
    }
}

#[test]
fn a_map_is_fresh_while_its_signature_holds() {
    let database = Shared::project();
    let map = r#"{"nodes":[],"clusterings":[],"edges":[],"nodeNeighbors":[],"signature":"","modelTag":"m","dimensions":1,"storageBytes":0,"builtAt":""}"#;
    let map: KnowledgeGraphProjection = serde_json::from_str(map).unwrap();
    for case in recorded("map-fresh") {
        let projection =
            case.argument::<Option<String>>(0)
                .map(|signature| KnowledgeGraphProjection {
                    signature,
                    ..map.clone()
                });
        let tag: String = case.argument(1);
        case.assert_returns(&is_projection_fresh(
            projection.as_ref(),
            &tag,
            case.argument(2),
            case.argument(3),
        ));
    }
    for case in recorded("map-unread") {
        let value: Option<String> = case.argument(0);
        let read = database.on(|connection| {
            connection.execute("DELETE FROM memory_meta", []).unwrap();
            let store = RetrievalStore::new(connection);
            if let Some(value) = &value {
                store.set_meta("graph_projection_v11", value).unwrap();
            }
            read_cached_projection(&store).unwrap().is_some()
        });
        case.assert_returns(&read);
    }
}

#[test]
fn a_node_has_the_nearest_of_its_own_row() {
    for case in recorded("map-near") {
        let neighbors: Vec<(usize, Vec<(usize, f64)>)> = case.argument(0);
        let neighbors: Vec<NeighborList> = neighbors
            .into_iter()
            .map(|(row, near)| NeighborList {
                row,
                neighbors: near
                    .into_iter()
                    .map(|(row, similarity)| Neighbor { row, similarity })
                    .collect(),
            })
            .collect();
        case.assert_returns(&node_neighbor_lists(
            &neighbors,
            case.argument(1),
            case.argument(2),
        ));
    }
}

/// `knowledge-graph-region-names.test.ts`: "names nothing for a project deleted while its naming waited".
#[tokio::test]
async fn a_closed_project_gets_no_names() {
    let work = async {
        let world = World::new();
        let told = Cell::new(false);
        world.graph.request_region_names("p", true);
        world.database.close();
        world.clock.timeline.run(|| false).await;
        told.set(
            world
                .clock
                .trace
                .lock()
                .unwrap()
                .iter()
                .any(|entry| entry[0] == "changed"),
        );
        assert!(!told.get());
        assert!(world.graph.projection("p").is_err());
        assert!(world.graph.projection("gone").is_err());
    };
    tokio::task::LocalSet::new().run_until(work).await;
}
