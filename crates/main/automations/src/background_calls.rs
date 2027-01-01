//! `src/main/background-calls/record-background-call.ts`: a run of an agent that the app makes by itself, written
//! down with what it cost.

use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_activity_tracking::Timers;
use kangentic_database::Stamps;
use kangentic_db_repositories::RecordBackgroundCallInput;
use kangentic_shared_types::{AgentCallUsage, BackgroundCallJob, BackgroundCallOutcome, Number};
use kangentic_workflows::agent::agent_app::Background;

use crate::app::{CallRecords, Failure, OnUsage};
use crate::runner::started::Started;

/// What a run is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundCallMeta {
    /// `None` leaves the run out of the record.
    pub project_id: Option<String>,
    pub job: BackgroundCallJob,
    pub task_id: Option<String>,
    pub swimlane_id: Option<String>,
    pub agent: String,
    pub requested_model: Option<String>,
    pub effort: Option<String>,
}

/// A run that has started.
#[derive(Debug)]
pub struct RecordedCall<T> {
    pub call_id: String,
    /// Its answer. The run goes on, and is written down, when nobody waits.
    pub done: Started<Result<T, Failure>>,
}

/// What Kangentic's own runners say when the time is up.
const RUNNER_TIMEOUT_MESSAGES: [&str; 2] =
    ["the agent timed out", "antigravity print run timed out"];

/// Starts runs and writes them down.
#[derive(Clone)]
pub struct BackgroundCalls {
    pub(crate) records: Rc<dyn CallRecords>,
    pub(crate) background: Rc<dyn Background>,
    pub(crate) stamps: Rc<dyn Stamps>,
    pub(crate) timers: Rc<Timers>,
}

impl BackgroundCalls {
    #[must_use]
    pub fn new(
        records: Rc<dyn CallRecords>,
        background: Rc<dyn Background>,
        stamps: Rc<dyn Stamps>,
        timers: Rc<Timers>,
    ) -> Self {
        Self {
            records,
            background,
            stamps,
            timers,
        }
    }

    /// `startRecordedCall`. Its id is known before the run ends, for the rows that name it.
    pub fn start<T: 'static, Run>(
        &self,
        meta: BackgroundCallMeta,
        run: impl FnOnce(OnUsage) -> Run,
    ) -> RecordedCall<T>
    where
        Run: Future<Output = Result<T, Failure>> + 'static,
    {
        let call_id = self.stamps.new_id();
        let started_at = self.stamps.now();
        let started_ms = self.timers.now_ms();
        let usage: Arc<Mutex<Option<AgentCallUsage>>> = Arc::default();
        let reported = usage.clone();
        let work = run(Box::new(move |usage| {
            *reported.lock().unwrap_or_else(PoisonError::into_inner) = Some(usage);
        }));
        let (records, timers, id) = (self.records.clone(), self.timers.clone(), call_id.clone());
        let done = Started::new(&*self.background, async move {
            let answer = work.await;
            let Some(project_id) = meta.project_id.filter(|project_id| !project_id.is_empty())
            else {
                return answer;
            };
            let (outcome, detail) = match &answer {
                Ok(_) => (BackgroundCallOutcome::Succeeded, None),
                Err(error) => failed(error.to_string()),
            };
            let call = RecordBackgroundCallInput {
                id,
                job: meta.job,
                task_id: meta.task_id,
                swimlane_id: meta.swimlane_id,
                agent: meta.agent,
                requested_model: meta.requested_model,
                effort: meta.effort,
                usage: usage.lock().unwrap_or_else(PoisonError::into_inner).take(),
                duration_ms: Number::new(timers.now_ms() - started_ms),
                outcome,
                detail,
                started_at,
            };
            if let Err(error) = records.record(&project_id, &call) {
                let job = call.job.as_str();
                tracing::warn!("[BACKGROUND_CALLS] could not record a {job} call: {error}");
            }
            answer
        });
        RecordedCall { call_id, done }
    }
}

impl fmt::Debug for BackgroundCalls {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BackgroundCalls")
            .finish_non_exhaustive()
    }
}

fn failed(message: String) -> (BackgroundCallOutcome, Option<String>) {
    let is_timeout = RUNNER_TIMEOUT_MESSAGES.contains(&message.as_str());
    let outcome = if is_timeout {
        BackgroundCallOutcome::TimedOut
    } else {
        BackgroundCallOutcome::Failed
    };
    (outcome, Some(message))
}
