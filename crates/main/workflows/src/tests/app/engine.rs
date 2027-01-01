//! The part of the made-up app that the engine asks: `fixtures/record/engine-app.ts` for the port.

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, poll_fn};
use kangentic_db_repositories::CappedColumnTask;
use kangentic_shared_types::{Swimlane, Task};
use rusqlite::{Connection, ffi};
use serde_json::{Value, json};

use super::FakeApp;
use super::launch::soon;
use crate::WorkflowError;
use crate::engine::engine_app::{
    ColumnLimits, ColumnRoom, CoreIntent, EngineCore, EventLoop, Fetches, PassInput, TaskStarts,
};
use crate::error::Result;

/// What the engine's part of the app keeps between calls.
#[derive(Default)]
pub(super) struct EngineWorld {
    /// What the original's core answered in the call that is made now, one for each pass.
    plans: RefCell<VecDeque<Value>>,
    /// The thread's own clock, which moves only at the end of a pass.
    precise_ms: Cell<f64>,
    is_pass_over: Cell<bool>,
}

/// The `plan` events of a recording: by case, and by the calls that are in it.
pub(super) fn recorded_plans(fixture: &str) -> Vec<Vec<VecDeque<Value>>> {
    if !fixture.starts_with("engine-") {
        return Vec::new();
    }
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(format!("{fixture}.json"));
    let recording: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let plans_of = |entry: &Value| {
        let events = list(&entry["events"]).into_iter();
        events.filter(|event| event[0] == "plan").collect()
    };
    let cases = list(&recording["cases"]).into_iter();
    cases
        .map(|case| list(&case["output"]).iter().map(plans_of).collect())
        .collect()
}

impl FakeApp {
    pub(super) fn expect_plans(&self, plans: Option<&VecDeque<Value>>) {
        let plans = plans.cloned().unwrap_or_default();
        let left = self.engine.plans.replace(plans);
        assert!(
            left.is_empty(),
            "the original looked once more, at {left:?}"
        );
    }

    /// Reads a database that the app has not opened.
    pub(super) fn read_unopened(
        &self,
        project_id: &str,
        connection: &Rc<Connection>,
    ) -> Result<Rc<Connection>> {
        let problem: Option<String> = self.turns.of("unreadable", project_id);
        match problem.as_deref() {
            Some("locked") => {
                let busy = ffi::Error::new(ffi::SQLITE_BUSY);
                Err(
                    rusqlite::Error::SqliteFailure(busy, Some("database is locked".to_owned()))
                        .into(),
                )
            }
            Some(_) => Err(WorkflowError::App("This is no database.".into())),
            None => Ok(connection.clone()),
        }
    }

    pub(super) fn slots(&self) -> f64 {
        self.turns.get("freeSlots").unwrap_or(5.0)
    }

    pub(super) fn claims(&self, project_id: &str) -> HashSet<String> {
        self.turns.of("claims", project_id).unwrap_or_default()
    }

    /// Ready once this much time has passed.
    pub(super) async fn wait(&self, milliseconds: u64) {
        let is_over = Rc::new(Cell::new(false));
        let over = is_over.clone();
        self.timers
            .after(Duration::from_millis(milliseconds), move || over.set(true));
        // Each look at the jobs asks again.
        poll_fn(|_| {
            if is_over.get() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

/// The engine's core is stood in for. Its answers are the original's, for the same questions.
impl EngineCore for FakeApp {
    fn would_create_cycle(
        &self,
        links: &[(&str, &str)],
        blocker_id: &str,
        blocked_id: &str,
    ) -> bool {
        let mut reached = vec![blocked_id];
        let mut next = 0;
        while let Some(&task_id) = reached.get(next) {
            if task_id == blocker_id {
                return true;
            }
            for (blocker, blocked) in links {
                if *blocker == task_id && !reached.contains(blocked) {
                    reached.push(blocked);
                }
            }
            next += 1;
        }
        false
    }

    fn plan_pass(
        &self,
        input: PassInput<'_>,
        room: &mut ColumnRoom<'_>,
    ) -> Result<Vec<CoreIntent>> {
        let recorded = self.engine.plans.borrow_mut().pop_front();
        // A test that does not count the passes lets one that it gave nothing for plan nothing.
        if recorded.is_none() && self.turns.get::<bool>("idlePasses") == Some(true) {
            return Ok(Vec::new());
        }
        let recorded =
            recorded.unwrap_or_else(|| panic!("the original plans nothing for {input:?}"));
        let mut rooms = Vec::new();
        for asked in recorded[1]["rooms"].as_array().unwrap() {
            let (project_id, column_id) = (asked[0].as_str().unwrap(), asked[1].as_str().unwrap());
            let room = kangentic_shared_types::Number::new(room(project_id, column_id)?);
            rooms.push(json!([project_id, column_id, room]));
        }
        let keys = input.in_flight.iter();
        let mut in_flight: Vec<String> = keys
            .map(|key| format!("{}\n{}", key.project_id, key.task_id))
            .collect();
        in_flight.sort();
        let asked = json!({
            "workflows": input.workflows, "freeSlots": kangentic_shared_types::Number::new(input.free_slots),
            "inFlight": in_flight, "rooms": rooms,
        });
        self.log.push(json!(["plan", asked, recorded[2]]));
        self.meanwhile("plan");
        Ok(serde_json::from_value(recorded[2].clone()).unwrap())
    }
}

impl ColumnLimits for FakeApp {
    fn room(
        &self,
        column: &Swimlane,
        capped: &[CappedColumnTask],
        claimed: &HashSet<String>,
    ) -> f64 {
        let holds = |task: &&CappedColumnTask| {
            task.swimlane_id == column.id && claimed.contains(&task.task_id)
        };
        let limit = column.max_agents.map_or(f64::INFINITY, |limit| limit.get());
        capped
            .iter()
            .filter(holds)
            .fold(limit, |room, _| room - 1.0)
            .max(0.0)
    }
}

impl Fetches for FakeApp {
    fn forget_recent(&self, project_path: &str) {
        self.log.push(json!(["forget-fetches", project_path]));
    }
}

impl TaskStarts for FakeApp {
    fn start_blocked(&self, project_id: &str, task: &Task, error: &WorkflowError) -> Result<()> {
        let event = json!([
            "start-blocked",
            project_id,
            task.id,
            error.to_string(),
            "workflow"
        ]);
        self.log.push(event);
        self.fail_if_told("notice")
    }
}

impl EventLoop for FakeApp {
    fn next_turn(&self) -> LocalBoxFuture<'static, ()> {
        self.meanwhile("look");
        soon(())
    }

    fn precise_ms(&self) -> f64 {
        if self
            .engine
            .is_pass_over
            .replace(!self.engine.is_pass_over.get())
        {
            let took = self.turns.next("passMs").and_then(|took| took.as_f64());
            self.engine
                .precise_ms
                .set(self.engine.precise_ms.get() + took.unwrap_or(0.0));
        }
        self.engine.precise_ms.get()
    }
}
