//! Whole maps against what the original builds, with the order of its work and the length of every rest.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_config::outside::{Later, SyncWorkTimer};
use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::vec::mark_vec_capable;
use kangentic_retrieval_index::store::write_budget::WorkClock;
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
        if let Some(told) = told {
            return *told == json!(["at", "placing", 0.5]);
        }
        // A service says it in percent, and only some of the time.
        let told = trace.iter().rfind(|entry| entry[0] == "progress");
        told.is_some_and(|told| told[1]["stage"] == "placing")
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
    /// Ends the pass once it has asked this many times whether it may go on.
    stop_after: Option<u32>,
    sql_at: Option<(u32, String)>,
}

struct World {
    database: Shared,
    clock: Recorded,
    graph: GraphService<Shared>,
    last_key: RefCell<Option<String>>,
    /// How often the last pass asked whether it has to stop.
    asked: Rc<Cell<u32>>,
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
            asked: Rc::default(),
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
        let (stop_after, asked) = (options.stop_after, Rc::clone(&self.asked));
        asked.set(0);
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
                aborted: &|| {
                    asked.set(asked.get() + 1);
                    aborted.load(Ordering::Relaxed)
                        || stop_after.is_some_and(|after| asked.get() > after)
                },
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

/// A world with the 60 conversations of a recorded pass, before any pass ran.
async fn sixty_conversations() -> World {
    let steps: Vec<Vec<Value>> = recorded("map-pass").swap_remove(5).argument(0);
    let world = World::new();
    for step in steps.iter().take_while(|step| step[0] != "pass") {
        world.step(step[0].as_str().unwrap(), &step[1..]).await;
    }
    world
}

/// How often a pass over the 60 conversations, of one piece each, asks whether it has to stop.
const TIMES_ASKED: u32 = {
    // Before the one page of kept sums, which is empty.
    let kept_sums = 1;
    // Before its piece, before the vector, before the look for more pieces, and before its sum is kept.
    let conversations = 60 * 4;
    let all_read = 1;
    // Before every 32 rows.
    let neighbors = 2;
    // The clock stands still meanwhile, so the layout and the count of each set of regions are one slice.
    let layout = 1;
    // Before 50 conversations, the other 10, and a page with none.
    let metadata = 3;
    let regions = 3;
    kept_sums + conversations + all_read + neighbors + layout + metadata + regions
};

#[tokio::test]
async fn a_pass_that_is_stopped_at_any_point_builds_no_map() {
    let work = async {
        let world = sixty_conversations().await;
        for stop_after in 0..=TIMES_ASKED {
            let options = PassOptions {
                stop_after: Some(stop_after),
                ..PassOptions::default()
            };
            let answer = world.pass(options).await;
            let asked = world.asked.get();
            if stop_after < TIMES_ASKED {
                // It ends at the first yes.
                assert_eq!((answer, asked), (Value::Null, stop_after + 1));
            } else {
                // Nobody told this one to stop.
                assert!(answer.get("map").is_some(), "{answer}");
                assert_eq!(asked, TIMES_ASKED);
            }
            // The next pass finds no sums of this one, and so asks at the same points.
            world
                .database
                .on(|connection| connection.execute("DELETE FROM memory_doc_sums", []))
                .unwrap();
        }
    };
    tokio::task::LocalSet::new().run_until(work).await;
}

/// The map that cannot be kept is told as a failed build. Names that cannot be kept leave the map.
#[tokio::test]
async fn a_build_says_which_of_its_writes_failed_and_tells_the_app() {
    let work = async {
        for (key, said, has_map) in [
            ("graph_projection_v11", "projection pass failed", false),
            ("graph_region_names", "region names failed", true),
        ] {
            let log = common::Said::listen();
            let world = sixty_conversations().await;
            world.database.on(|connection| {
                connection
                    .execute_batch(&format!(
                        "CREATE TRIGGER keep BEFORE INSERT ON memory_meta WHEN NEW.key = '{key}'
                           BEGIN SELECT RAISE(ABORT, 'kept'); END"
                    ))
                    .unwrap();
            });
            world.graph.mark_dirty("p", "m@8", Number::new(8.0));
            world.clock.timeline.run(|| false).await;
            assert!(log.says(said), "{key}");
            let kept = world.database.on(|connection| {
                read_cached_projection(&RetrievalStore::new(connection))
                    .unwrap()
                    .is_some()
            });
            assert_eq!(kept, has_map, "{key}");
            let trace = world.clock.trace.lock().unwrap();
            assert!(trace.iter().any(|entry| entry[0] == "changed"), "{key}");
        }
    };
    tokio::task::LocalSet::new().run_until(work).await;
}

/// It does not wait to be tried again at once, and the app hears that there is no map to wait for.
#[tokio::test]
async fn a_build_that_fails_at_once_is_not_started_again_right_away() {
    let work = async {
        let log = common::Said::listen();
        let world = sixty_conversations().await;
        world.database.on(|connection| {
            connection
                .execute_batch("ALTER TABLE memory_doc_sums RENAME TO renamed")
                .unwrap();
        });
        let dimensions = Number::new(8.0);
        assert!(world.graph.mark_dirty("p", "m@8", dimensions).is_some());
        assert!(log.says("projection pass failed"));
        assert!(world.graph.mark_dirty("p", "m@8", dimensions).is_none());
        let trace = world.clock.trace.lock().unwrap();
        assert!(trace.iter().any(|entry| entry[0] == "changed"));
    };
    tokio::task::LocalSet::new().run_until(work).await;
}

#[tokio::test]
async fn a_project_that_is_forgotten_while_its_map_is_built_gets_no_map() {
    let work = async {
        let world = sixty_conversations().await;
        world.graph.mark_dirty("p", "m@8", Number::new(8.0));
        world.graph.forget("p");
        world.clock.trace.lock().unwrap().clear();
        world.clock.timeline.run(|| false).await;
        let kept = world.database.on(|connection| {
            read_cached_projection(&RetrievalStore::new(connection))
                .unwrap()
                .is_some()
        });
        assert!(!kept);
        let trace = world.clock.trace.lock().unwrap();
        let told = |entry: &Value| entry[0] == "changed" || entry[0] == "progress";
        assert!(!trace.iter().any(told), "{trace:?}");
    };
    tokio::task::LocalSet::new().run_until(work).await;
}

/// The pass no longer looks during its last rest, and the service does before it writes.
#[tokio::test]
async fn a_project_that_is_forgotten_in_the_last_rest_of_its_build_gets_no_map() {
    let work = async {
        let dimensions = Number::new(8.0);
        let whole = sixty_conversations().await;
        whole.graph.mark_dirty("p", "m@8", dimensions);
        whole.clock.timeline.run(|| false).await;
        let rests = whole.clock.sleeps.load(Ordering::Relaxed);

        let world = sixty_conversations().await;
        world.graph.mark_dirty("p", "m@8", dimensions);
        let sleeps = Arc::clone(&world.clock.sleeps);
        let is_in_last_rest = move || sleeps.load(Ordering::Relaxed) == rests;
        world.clock.timeline.run(is_in_last_rest).await;
        assert_eq!(world.clock.sleeps.load(Ordering::Relaxed), rests);
        world.graph.forget("p");
        world.clock.timeline.run(|| false).await;

        let kept = world.database.on(|connection| {
            read_cached_projection(&RetrievalStore::new(connection))
                .unwrap()
                .is_some()
        });
        assert!(!kept);
    };
    tokio::task::LocalSet::new().run_until(work).await;
}

/// The names a build makes count as made then: the next ones wait the whole time again.
#[tokio::test]
async fn names_asked_for_after_a_build_wait_from_the_build() {
    let work = async {
        let world = sixty_conversations().await;
        world.graph.request_region_names("p", false);
        world.clock.timeline.run(|| false).await;
        world.clock.timeline.advance(240_000.0);
        world.graph.mark_dirty("p", "m@8", Number::new(8.0));
        world.clock.timeline.run(|| false).await;

        world.clock.trace.lock().unwrap().clear();
        world.graph.request_region_names("p", false);
        let waits = world.clock.trace.lock().unwrap()[0].clone();
        assert_eq!(waits[0], "sleep");
        // Five minutes. Counted from the names before the build it would be at most one.
        assert!(waits[1].as_f64().unwrap() > 240_000.0, "{waits}");
    };
    tokio::task::LocalSet::new().run_until(work).await;
}

/// A layout whose steps are slow says how far it is at each one, without waiting for the next quarter second.
#[tokio::test]
async fn a_slow_build_keeps_saying_how_far_it_is() {
    let work = async {
        let mut world = sixty_conversations().await;
        world.clock.layout_step_ms = 300;
        // The service has a clone of the clock it was made with, so this one is made with the slow one.
        let (progressed, epoch) = (world.clock.clone(), world.clock.clone());
        world.graph = GraphService::new(GraphDeps {
            databases: Arc::new(world.database.clone()),
            clock: Arc::new(world.clock.clone()),
            epoch_ms: Box::new(move || NOW_MS + epoch.now()),
            timer: world.clock.timer(),
            stamps: Arc::new(RecordedStamps),
            agent_names: Arc::new(agent_name),
            on_changed: Box::new(|_| {}),
            on_build_progress: Box::new(move |_, progress| {
                progressed.note(json!(["progress", progress]));
            }),
        });
        world.graph.mark_dirty("p", "m@8", Number::new(8.0));
        world.clock.timeline.run(|| false).await;
        let trace = world.clock.trace.lock().unwrap();
        let placing = trace
            .iter()
            .filter(|entry| entry[0] == "progress" && entry[1]["stage"] == "placing");
        let placing = placing.count();
        assert!(placing > 2, "{placing}");
    };
    tokio::task::LocalSet::new().run_until(work).await;
}
