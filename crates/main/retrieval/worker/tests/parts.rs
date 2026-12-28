//! The parts of the worker that keep something between two requests, against the original.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use std::cell::RefCell;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Projects, Timeline};
use futures_util::FutureExt as _;
use kangentic_config::databases::ConnectionClosed;
use kangentic_config::outside::Later;
use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_index::connection::IndexError;
use kangentic_retrieval_index::retrieval_service::ReadIndexStatus;
use kangentic_retrieval_index::write_budget::WorkClock;
use kangentic_retrieval_worker::error::WorkerError;
use kangentic_retrieval_worker::worker::checkpoints::{CheckpointPacer, is_checkpoint_hold_line};
use kangentic_retrieval_worker::worker::failures::closed_project_failure;
use kangentic_retrieval_worker::worker::history_reads::{HistoryReadLimits, HistoryReadQueue};
use kangentic_retrieval_worker::worker::index_status::{IndexStatusReader, totals_kept_ms};
use kangentic_shared_types::Number;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::task::LocalSet;
use tokio::time::{Instant, sleep};

fn recorded(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// Notes the work and the turns, and lets a turn take as long as the step says.
#[derive(Clone, Default)]
struct StatusClock {
    timeline: Timeline,
    trace: Arc<Mutex<Vec<Value>>>,
    turn_ms: Arc<Mutex<f64>>,
}

impl WorkClock for StatusClock {
    fn now(&self) -> f64 {
        self.timeline.now()
    }

    fn sleep(&self, ms: f64) -> Later<()> {
        self.timeline.sleep(ms)
    }

    fn yield_turn(&self) -> Later<()> {
        self.trace.lock().unwrap().push(json!(["turn"]));
        self.timeline.advance(*self.turn_ms.lock().unwrap());
        Box::pin(std::future::ready(()))
    }
}

#[tokio::test]
async fn the_status_is_read_in_turns_and_kept() {
    for case in recorded("index-status") {
        let projects = Projects::new(&case.argument::<Vec<String>>(0));
        let clock = StatusClock::default();
        let timed = clock.clone();
        let reader = IndexStatusReader::new(
            Arc::new(clock.clone()),
            Arc::new(move |label, _| {
                timed.trace.lock().unwrap().push(json!(["work", label]));
                timed.timeline.advance(7.0);
            }),
        );
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(1) {
            let text = |index: usize| step[index].as_str().unwrap();
            let mut answer = Value::Null;
            match text(0) {
                "sql" => projects
                    .of(text(1))
                    .on(|connection| connection.execute_batch(text(2)).unwrap()),
                "turn" => *clock.turn_ms.lock().unwrap() = step[1].as_f64().unwrap(),
                "advance" => clock.timeline.advance(step[1].as_f64().unwrap()),
                "forget" => reader.forget(text(1)),
                _ => {
                    let options = step.get(2);
                    let is_on = |name: &str| options.is_some_and(|options| options[name] == true);
                    let tag = options.and_then(|options| options["modelTag"].as_str());
                    let request = ReadIndexStatus {
                        project_ids: serde_json::from_value(step[1].clone()).unwrap(),
                        model_tag: tag.unwrap_or("m@8").to_owned(),
                        semantic: is_on("semantic"),
                        summaries: is_on("summaries"),
                    };
                    answer = json!(reader.read_all(&projects, &request, || None).await);
                    // The method adds this one.
                    answer.as_object_mut().unwrap().shift_remove("vecError");
                }
            }
            let trace = std::mem::take(&mut *clock.trace.lock().unwrap());
            answers.push(json!([answer, trace]));
        }
        case.assert_returns(&answers);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    max_depth: usize,
    max_wait_ms: u64,
    max_total_ms: u64,
}

type Log = Rc<RefCell<Vec<(u64, String, String)>>>;

/// One ask of a story: when, by which name, for which view, and how long the read takes.
async fn ask(
    reads: Rc<HistoryReadQueue>,
    (at, name, key, takes): (u64, String, Option<String>, u64),
    log: Log,
) {
    let started = Instant::now();
    let note = move |name: &str, what: &str| {
        let at = u64::try_from(started.elapsed().as_millis()).unwrap();
        log.borrow_mut()
            .push((at, name.to_owned(), what.to_owned()));
    };
    sleep(Duration::from_millis(at)).await;
    let (began, reading) = (note.clone(), name.clone());
    let read = async move {
        began(&reading, "began");
        sleep(Duration::from_millis(takes)).await;
    };
    let outcome = reads.run(key.as_deref(), read).await;
    note(&name, outcome.map_or_else(|why| why.as_str(), |()| "read"));
}

/// What happened in the same millisecond has no order anybody can see.
#[tokio::test(start_paused = true)]
async fn one_read_of_the_history_runs_at_a_time() {
    for case in recorded("history-queue") {
        let limits: Limits = case.argument(1);
        let reads = Rc::new(HistoryReadQueue::new(HistoryReadLimits {
            max_depth: limits.max_depth,
            max_wait: Duration::from_millis(limits.max_wait_ms),
            max_total: Duration::from_millis(limits.max_total_ms),
        }));
        let log = Log::default();
        let story = LocalSet::new();
        for asked in case.argument::<Vec<_>>(0) {
            story.spawn_local(ask(Rc::clone(&reads), asked, Rc::clone(&log)));
        }
        story.await;
        let mut happened = log.take();
        happened.sort();
        case.assert_returns(&happened);
    }
}

/// The original hands on what a read threw.
#[tokio::test]
async fn a_read_of_the_history_that_panics_fails_whoever_asked() {
    let work = async {
        let reads = HistoryReadQueue::default();
        let broken = reads.run(None, async { unreachable!("it broke") });
        let broken: Result<Result<(), _>, _> = AssertUnwindSafe(broken).catch_unwind().await;
        assert!(broken.is_err());
        assert_eq!(reads.run(None, async { 5 }).await, Ok(5));
    };
    LocalSet::new().run_until(work).await;
}

#[test]
fn a_database_is_copied_once_a_second() {
    for case in recorded("checkpoint-pacing") {
        let pacer = CheckpointPacer::default();
        let commits: Vec<(f64, String)> = case.argument(0);
        let copied = commits
            .into_iter()
            .filter(|(at, name)| pacer.is_due(Path::new(name), *at));
        let copied: Vec<_> = copied.map(|(at, name)| (Number::new(at), name)).collect();
        case.assert_returns(&copied);
    }
}

#[test]
fn the_small_answers_are_the_ones_of_the_original() {
    for case in recorded("checkpoint-line") {
        case.assert_returns(&is_checkpoint_hold_line(&case.argument::<String>(0)));
    }
    for case in recorded("totals-kept") {
        case.assert_returns(&Number::new(totals_kept_ms(&case.argument::<String>(0))));
    }
    for case in recorded("closed-failure") {
        let error = match case.argument::<String>(0).as_str() {
            "shut" => IndexError::from(ConnectionClosed).into(),
            "closed" => WorkerError::ProjectClosed("a".to_owned()),
            _ => WorkerError::Read("x".to_owned()),
        };
        let method: String = case.argument(1);
        let judged = closed_project_failure(error, &method, case.raw_argument(2).unwrap(), |id| {
            id == "a"
        });
        case.assert_returns(&judged.to_string());
    }
}
