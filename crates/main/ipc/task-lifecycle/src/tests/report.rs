//! `fixtures/record/report.ts`

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_config::outside::Later;
use kangentic_retrieval_index::remote_targets::RemoteExecutionAgents;
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use kangentic_shared_types::ResolvedExecutionTarget;
use kangentic_workflows::agent::agent_app::Background;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::bench::{Answer, Bench, Values, replay};
use super::world::{FakeApp, World};
use crate::app::Failure;
use crate::tasks::task_report::{TaskReportReadOptions, TaskReports};

thread_local! {
    /// The app of the list that runs. The search worker's stand-in has to be `Send`, so it cannot hold the app.
    static APP: RefCell<Option<Rc<FakeApp>>> = const { RefCell::new(None) };
}

struct FakeIndex;

impl RetrievalCalls for FakeIndex {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        let app = APP.with_borrow(|app| app.clone().unwrap());
        let timeout = match timeout {
            CallTimeout::After(time) => json!(u64::try_from(time.as_millis()).unwrap()),
            CallTimeout::Interactive => Value::Null,
            CallTimeout::Never => unreachable!(),
        };
        let reading = app.later("index", json!([method, params, timeout]));
        let (tell, told) = oneshot::channel();
        app.bench.spawn(Box::pin(async move {
            let answer = reading.await.map_err(|error| {
                CallError::Failed(WorkerFailure {
                    message: error.to_string(),
                    name: None,
                    code: None,
                })
            });
            // The one who asked may be gone.
            let _ = tell.send(answer);
        }));
        Box::pin(async move { told.await.unwrap() })
    }

    fn notify_running(&self, _: &'static str, _: Value) {
        unreachable!()
    }

    fn unavailable_reason(&self) -> Option<String> {
        unreachable!()
    }
}

impl RemoteExecutionAgents for FakeApp {
    fn names(&self) -> Vec<String> {
        self.quiet("agent-names", "").unwrap_or_default()
    }

    fn known_targets(&self, agent: &str) -> Vec<(String, ResolvedExecutionTarget)> {
        self.quiet("known-targets", agent).unwrap_or_default()
    }

    fn adopt_targets(&self, _: &str, _: Vec<(String, ResolvedExecutionTarget)>) {
        unreachable!()
    }
}

fn app(bench: &Rc<Bench>, world: World) -> (Rc<FakeApp>, TaskReports) {
    let fake = FakeApp::new(bench, world);
    APP.set(Some(fake.clone()));
    let reports = TaskReports {
        repos: fake.repos(),
        settings: fake.clone(),
        retrieval: Arc::new(FakeIndex),
        remote_agents: fake.clone(),
        reports: fake.clone(),
        timers: bench.timers.clone(),
        background: bench.clone(),
    };
    (fake, reports)
}

fn options_of(options: &Value) -> TaskReportReadOptions {
    let mut read = TaskReportReadOptions::default();
    if let Some(limit) = options["commitLimit"].as_f64() {
        read.commit_limit = limit.into();
    }
    if let Some(include) = options["includeLedger"].as_bool() {
        read.include_ledger = include;
    }
    if let Some(include) = options["includeIndex"].as_bool() {
        read.include_index = include;
    }
    read
}

fn call((fake, reports): &(Rc<FakeApp>, TaskReports), method: &str, values: &Values<'_>) -> Answer {
    match method {
        "now" => fake.now_answers(&values.text(0), values.get(1)),
        "close" => fake.close(&values.text(0)),
        "report" => {
            let (reports, project, task) = (reports.clone(), values.text(0), values.text(1));
            let options = options_of(&values.get(2));
            return Answer::later(async move {
                let report = reports.read(&project, &task, options).await?;
                Ok(serde_json::to_value(report)?)
            });
        }
        "route" => {
            let route = reports.route(&values.text(0), &values.text(1));
            return Answer::Now(route.map(|route| json!(route)));
        }
        "message" => {
            let (reports, project, task) = (reports.clone(), values.text(0), values.text(1));
            return Answer::later(async move {
                let message = reports.last_message(&project, &task).await?;
                Ok::<_, Failure>(serde_json::to_value(message)?)
            });
        }
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn reports_on_a_finished_task() {
    replay("task-reports", app, call);
    replay("newer/task-reports-on-boards", app, call);
}

#[test]
fn reads_the_last_message_of_an_agent() {
    replay("last-messages", app, call);
}
