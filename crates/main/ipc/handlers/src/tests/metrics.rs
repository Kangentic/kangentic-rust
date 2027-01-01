//! `fixtures/record/metrics.ts`

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use kangentic_shared_types::{Number, PerToolStat, Session, SessionUsage};
use kangentic_transition_engine::messages::injection_plan::EffortReports;
use kangentic_workflows::app::{Database, Databases};
use kangentic_workflows::{AgentEfforts, WorkflowError};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::bench::{Answer, Bench, Values, replay};
use super::world::{FakeApp, World};
use crate::app::Background;
use crate::register_all::answers::{OpenRecords as _, RecordsInApp};
use crate::sessions::session_metrics::{
    MeteredSessions, SessionMetrics, SessionMetricsParts, TranscriptAgents, TranscriptReads,
};

impl EffortReports for FakeApp {
    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        self.quiet("usage", session_id)
    }

    fn first_reported_effort(&self, session_id: &str) -> Option<String> {
        self.quiet("first-effort", session_id)
    }
}

impl MeteredSessions for FakeApp {
    fn tool_call_count(&self, session_id: &str) -> Number {
        self.quiet("tool-calls", session_id).unwrap_or(Number::ZERO)
    }

    fn tool_breakdown(&self, session_id: &str) -> Vec<PerToolStat> {
        self.quiet("tools", session_id).unwrap_or_default()
    }

    fn compaction_count(&self, session_id: &str) -> Number {
        self.quiet("compactions", session_id)
            .unwrap_or(Number::ZERO)
    }

    fn remote_transcript_settled(&self, session_id: &str) -> Option<LocalBoxFuture<'static, ()>> {
        let is_remote: bool = self.quiet("is-remote", session_id).unwrap_or_default();
        is_remote.then(|| {
            self.later("last-copy", json!([session_id]))
                .map(drop)
                .boxed_local()
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an ability of its own"
)]
struct Reads {
    agent: String,
    session_type: String,
    #[serde(default)]
    usage: bool,
    #[serde(default)]
    tool_counts: bool,
    #[serde(default)]
    tool_result_tokens: bool,
    #[serde(default)]
    scopes_by_time: bool,
}

impl From<Reads> for TranscriptReads {
    fn from(reads: Reads) -> Self {
        Self {
            agent: reads.agent,
            session_type: reads.session_type,
            usage: reads.usage,
            tool_counts: reads.tool_counts,
            tool_result_tokens: reads.tool_result_tokens,
            scopes_by_time: reads.scopes_by_time,
        }
    }
}

impl TranscriptAgents for FakeApp {
    fn by_name(&self, name: &str) -> Option<TranscriptReads> {
        self.quiet::<Reads>("agents", name).map(Into::into)
    }

    fn by_session_type(&self, session_type: &str) -> Option<TranscriptReads> {
        self.quiet::<Reads>("agent-types", session_type)
            .map(Into::into)
    }
}

thread_local! {
    /// The app of the list that runs. The search worker's stand-in has to be `Send`, so it cannot hold the app.
    static APP: RefCell<Option<Rc<FakeApp>>> = const { RefCell::new(None) };
}

struct FakeWorker;

impl RetrievalCalls for FakeWorker {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> kangentic_config::outside::Later<Result<Value, CallError>> {
        let app = APP.with_borrow(|app| app.clone().unwrap());
        let limit = match timeout {
            CallTimeout::Never => "never",
            CallTimeout::Interactive | CallTimeout::After(_) => "default",
        };
        let reading = app.later("index", json!([method, params, limit]));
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
        None
    }
}

/// The databases of the app, until its project is deleted.
pub(super) struct Closing {
    fake: Rc<FakeApp>,
    is_closed: Cell<bool>,
}

impl Closing {
    pub(super) fn new(fake: &Rc<FakeApp>) -> Rc<Self> {
        Rc::new(Self {
            fake: fake.clone(),
            is_closed: Cell::new(false),
        })
    }

    pub(super) fn close(&self) {
        self.is_closed.set(true);
    }
}

impl Databases for Closing {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        self.open(project_id).ok_or(WorkflowError::DatabaseClosed)
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(self.open(project_id))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        let is_open = !self.is_closed.get();
        is_open
            .then(|| Databases::open(&*self.fake, project_id))
            .flatten()
    }

    fn peek(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
}

struct App {
    fake: Rc<FakeApp>,
    databases: Rc<Closing>,
    efforts: Rc<AgentEfforts>,
    metrics: Rc<SessionMetrics>,
}

/// The metrics of an app, as the ones that use them have them.
pub(super) fn metrics_of(fake: &Rc<FakeApp>) -> SessionMetricsParts {
    APP.set(Some(fake.clone()));
    SessionMetricsParts {
        sessions: fake.clone(),
        repos: fake.repos(),
        agents: fake.clone(),
        worker: Arc::new(FakeWorker),
        efforts: Rc::default(),
        reports: fake.clone(),
        background: fake.bench.clone(),
        timers: fake.bench.timers.clone(),
    }
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    let databases = Closing::new(&fake);
    let mut parts = metrics_of(&fake);
    parts.repos.databases = databases.clone();
    App {
        efforts: parts.efforts.clone(),
        metrics: SessionMetrics::new(parts),
        databases,
        fake,
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let App { fake, metrics, .. } = app;
    let optional = |index: usize| values.get::<Option<String>>(index);
    match method {
        "now" => fake.now_answers(&values.text(0), values.get(1)),
        "sql" => fake.execute("p", &values.text(0)),
        "rows" => return Answer::Now(Ok(fake.rows("p", &values.text(0)))),
        "close" => app.databases.close(),
        "effort" => app.efforts.record(&values.text(0), optional(1).as_deref()),
        "capture" => metrics.capture_session_metrics(
            "p",
            &values.text(0),
            &values.text(1),
            &values.text(2),
            optional(3).as_deref(),
        ),
        "workflow" => metrics.capture_workflow_agent_usage("p", &values.get(0)),
        "tokens" => metrics.refine_transcript_tokens("p", &values.text(0), &values.text(1)),
        "counts" => metrics.refine_transcript_tool_counts("p", &values.text(0), &values.text(1)),
        "results" => {
            let (metrics, session_id) = (metrics.clone(), values.text(0));
            let project = values.get::<Option<bool>>(1).unwrap_or(true).then_some("p");
            return Answer::later(async move {
                let read = metrics.read_transcript_tool_result_tokens(project, &session_id);
                Ok(json!(read.await))
            });
        }
        "fill" => {
            let (metrics, session_id, is_queued) = (metrics.clone(), values.text(0), values.get(1));
            return Answer::later(async move {
                let filled = metrics.fill_earlier_run_result_tokens("p", &session_id, is_queued);
                Ok(json!(filled.await))
            });
        }
        _ => unreachable!("{method}"),
    }
    Answer::Nothing
}

#[test]
fn what_a_session_used_is_written_down() {
    replay("session-usage", app, call);
}

#[test]
fn what_a_workflow_agent_used_is_written_down() {
    replay("workflow-agent-usage", app, call);
}

#[test]
fn a_transcript_is_read_when_its_session_ends() {
    replay("transcript-reads", app, call);
}

#[test]
fn the_tokens_of_results_are_read_from_transcripts() {
    replay("tool-result-tokens", app, call);
}

/// Totals that cannot be read are an error, and never taken for a task that had no earlier runs.
#[test]
fn earlier_runs_that_cannot_be_read_are_an_error() {
    let bench = Bench::new();
    let world: World =
        serde_json::from_value(json!({ "sql": { "p": ["DROP TABLE sessions"] } })).unwrap();
    let app = app(&bench, world);
    let records = RecordsInApp {
        databases: app.databases.clone(),
        stamps: app.fake.repos().stamps,
        metrics: app.metrics.clone(),
        background: app.fake.bench.clone(),
    };
    let session = json!({
        "id": "s", "taskId": "t", "projectId": "p", "pid": null, "status": "running", "shell": "bash",
        "cwd": "/p", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
    });
    let session: Session = serde_json::from_value(session).unwrap();

    assert!(records.is_open("p"));
    assert!(records.earlier_tool_totals(&session, None).is_err());
}

/// The session manager asks about every session, also one of a project that was closed or removed.
#[test]
fn a_project_that_is_not_open_has_no_earlier_runs() {
    let bench = Bench::new();
    let app = app(&bench, World::default());
    app.databases.close();
    let records = RecordsInApp {
        databases: app.databases.clone(),
        stamps: app.fake.repos().stamps,
        metrics: app.metrics.clone(),
        background: app.fake.bench.clone(),
    };
    let session = json!({
        "id": "s", "taskId": "t", "projectId": "p", "pid": null, "status": "running", "shell": "bash",
        "cwd": "/p", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
    });
    let session: Session = serde_json::from_value(session).unwrap();

    assert!(!records.is_open("p"));
    assert!(matches!(
        records.earlier_tool_totals(&session, None),
        Ok(None)
    ));
}
