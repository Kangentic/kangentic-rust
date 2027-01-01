//! `session-metrics.ts`: what a session cost and did, written down when it ends, and what its agent's own transcript
//! says of that later.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, join, join_all};
use indexmap::{IndexMap, IndexSet};
use jiff::tz::TimeZone;
use kangentic_agent_common::agent::cli::cli_target::parse_stored_cli_target;
use kangentic_db_repositories::{
    EarlierRunRecord, RecordSessionUsageInput, RepositoryError, SessionMetricsInput,
    SessionRepository, ToolCallTotals, UsageHistoryRepository, parse_tool_breakdown,
};
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, RetrievalRequest, call,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::is_context_occupancy_known;
use kangentic_shared_types::{
    Number, PerToolStat, Session, SessionRecord, SessionUsage, StoredCliTarget,
    TranscriptToolCounts, TranscriptUsage,
};
use kangentic_transition_engine::messages::injection_plan::EffortReports;
use kangentic_usage_stats::{merge_tool_breakdowns, sum_tool_result_tokens};
use kangentic_workflows::AgentEfforts;
use rusqlite::Connection;
use serde::Serialize;
use tokio::sync::Mutex;

use crate::app::{Background, Failure, HANDLER_STEP, Reports, Sessions, Timers};
use crate::register_all::detached::detach;

/// `FAILED_FILL_RETRY_MS`: how long a read that failed keeps its answer. The window that asks does so at every tool
/// call of the agent.
pub const FAILED_FILL_RETRY_MS: f64 = 10_000.0;

/// `sessionManager`, for what a session has used so far.
pub trait MeteredSessions: Sessions + EffortReports {
    /// `getToolCallCount`
    fn tool_call_count(&self, session_id: &str) -> Number;

    /// `getToolBreakdown`
    fn tool_breakdown(&self, session_id: &str) -> Vec<PerToolStat>;

    /// `getCompactionCount`
    fn compaction_count(&self, session_id: &str) -> Number;

    /// `remoteTranscriptSettled`: the last copy of a transcript from another computer is here. `None` when there is
    /// nothing to wait for.
    fn remote_transcript_settled(&self, session_id: &str) -> Option<LocalBoxFuture<'static, ()>>;
}

/// What the search worker can read in the transcripts of an agent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an ability of its own"
)]
pub struct TranscriptReads {
    pub agent: String,
    pub session_type: String,
    /// `transcriptUsage`
    pub usage: bool,
    /// `transcriptToolCounts`
    pub tool_counts: bool,
    /// `transcriptToolResultTokens`
    pub tool_result_tokens: bool,
    /// `scopesTranscriptReadsByTime`: it can read one run of a conversation, and not only the whole of it.
    pub scopes_by_time: bool,
}

/// `agentRegistry`, for the transcripts of its agents.
pub trait TranscriptAgents {
    /// `get`
    fn by_name(&self, name: &str) -> Option<TranscriptReads>;

    /// `getBySessionType`
    fn by_session_type(&self, session_type: &str) -> Option<TranscriptReads>;
}

/// Where a transcript is.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptPlace {
    agent_name: String,
    transcript_path: Option<String>,
    agent_session_id: Option<String>,
    cwd: Option<String>,
    cli_target: Option<StoredCliTarget>,
}

#[derive(Serialize)]
#[serde(transparent)]
struct ReadUsage(TranscriptPlace);

impl RetrievalRequest for ReadUsage {
    const METHOD: &'static str = "transcript.usage";
    type Answer = Option<TranscriptUsage>;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadToolCounts {
    #[serde(flatten)]
    place: TranscriptPlace,
    since_ms: Option<i64>,
    until_ms: Number,
}

impl RetrievalRequest for ReadToolCounts {
    const METHOD: &'static str = "transcript.toolCounts";
    type Answer = Option<TranscriptToolCounts>;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadToolResultTokens {
    #[serde(flatten)]
    place: TranscriptPlace,
    since_ms: Option<i64>,
    /// Left out for a run that goes on.
    #[serde(skip_serializing_if = "Option::is_none")]
    until_ms: Option<i64>,
}

impl RetrievalRequest for ReadToolResultTokens {
    const METHOD: &'static str = "transcript.toolResultTokens";
    type Answer = Option<IndexMap<String, Number>>;
}

/// A session whose transcript can be read.
struct RunTranscript {
    place: TranscriptPlace,
    record: Option<SessionRecord>,
    scopes_by_time: bool,
}

/// `ResultTokenFill`: one read of an earlier run.
#[derive(Default)]
struct Fill {
    /// Whether the session's record changed.
    settled: OnceCell<Shared<LocalBoxFuture<'static, bool>>>,
    /// It waits behind the reads of other sessions, and one a user waits for overtakes it.
    is_waiting: Cell<bool>,
    failed_at: Cell<Option<f64>>,
}

/// `SessionTrack`: a task's own conversation, or the one of a column.
struct Track {
    task_id: String,
    isolated_swimlane_id: Option<String>,
}

/// `EarlierRunWindow`: a run that lacks its tokens, and when it ran.
struct EarlierRun {
    record_id: String,
    agent_session_id: String,
    agent_name: String,
    since_ms: i64,
    until_ms: i64,
    /// Where to look for its transcript. A conversation moves to a new folder when its worktree is renamed.
    folders: IndexSet<String>,
    cli_target: Option<StoredCliTarget>,
}

/// What the metrics ask of the app.
#[derive(Clone)]
pub struct SessionMetricsParts {
    pub sessions: Rc<dyn MeteredSessions>,
    pub repos: ProjectRepos,
    pub agents: Rc<dyn TranscriptAgents>,
    /// The search worker.
    pub worker: Arc<dyn RetrievalCalls>,
    /// `workflowAgentEffort`
    pub efforts: Rc<AgentEfforts>,
    pub reports: Rc<dyn Reports>,
    pub background: Rc<dyn Background>,
    pub timers: Rc<Timers>,
}

/// Writes down what sessions used. The app has one.
pub struct SessionMetrics {
    parts: SessionMetricsParts,
    /// `transcriptReadQueue`: one transcript after the other, however many sessions end together.
    reads: Mutex<()>,
    /// `resultTokenFills`: the earlier runs that were read since the app started, by the id of their record.
    fills: RefCell<HashMap<String, Rc<Fill>>>,
}

/// `Date.parse`
fn time_of(text: &str) -> Option<i64> {
    js::parse_date(text, &TimeZone::system())
}

fn given(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn json<T: Serialize>(value: &T) -> Result<String, Failure> {
    Ok(js::stringify(&serde_json::to_value(value)?))
}

impl SessionMetrics {
    #[must_use]
    pub fn new(parts: SessionMetricsParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            reads: Mutex::default(),
            fills: RefCell::default(),
        })
    }

    fn report(&self, error: &(dyn Error + 'static), step: &'static str) {
        let tags = [("area", "session_metrics"), ("step", step)];
        self.parts.reports.report(HANDLER_STEP, error, &tags, &[]);
    }

    /// Writes to the sessions of a project whose database is still open. It is closed when the project is deleted,
    /// and the sessions are gone with it: `None`.
    fn when_open<T>(
        &self,
        project_id: &str,
        work: impl FnOnce(&SessionRepository<'_>) -> Result<T, RepositoryError>,
    ) -> Result<Option<T>, RepositoryError> {
        let repos = &self.parts.repos;
        let Some(database) = repos.databases.open(project_id) else {
            return Ok(None);
        };
        work(&SessionRepository::new(&database, &*repos.stamps)).map(Some)
    }

    /// `captureSessionMetrics`: writes what the app knows a session has used on its record, and in the history that
    /// outlives the task. It has to run before the session is removed.
    ///
    /// Without a word from the agent the cost stays empty, and is no zero: the totals pass over an empty one.
    pub fn capture_session_metrics(
        &self,
        project_id: &str,
        session_id: &str,
        record_id: &str,
        session_started_at: &str,
        session_type: Option<&str>,
    ) {
        let database = self.parts.repos.databases.get(project_id);
        let captured = database.map_err(Failure::from).and_then(|database| {
            self.capture(
                &database,
                session_id,
                record_id,
                session_started_at,
                session_type,
            )
        });
        self.report_capture(captured, "metrics_capture");
    }

    /// A capture that fails is reported, and stops nothing.
    pub(crate) fn report_capture(&self, captured: Result<(), Failure>, step: &'static str) {
        if let Err(error) = captured {
            self.report(&*error, step);
        }
    }

    pub(crate) fn capture(
        &self,
        database: &Connection,
        session_id: &str,
        record_id: &str,
        session_started_at: &str,
        session_type: Option<&str>,
    ) -> Result<(), Failure> {
        let live = &self.parts.sessions;
        let usage = live.usage(session_id);
        let tool_call_count = live.tool_call_count(session_id);
        let tool_breakdown = live.tool_breakdown(session_id);
        let compaction_count = live.compaction_count(session_id);
        let tool_breakdown = if tool_breakdown.is_empty() {
            None
        } else {
            Some(json(&tool_breakdown)?)
        };
        let of = usage.as_ref();
        let used_percentage = of.map(|usage| &usage.context_window).filter(|window| {
            is_context_occupancy_known(
                window.context_window_size.get(),
                window.used_tokens.get(),
                window.used_percentage.get(),
            )
        });
        let metrics = SessionMetricsInput {
            total_cost_usd: of.map(|usage| usage.cost.total_cost_usd),
            total_input_tokens: of.map(|usage| usage.context_window.total_input_tokens),
            total_output_tokens: of.map(|usage| usage.context_window.total_output_tokens),
            model_id: of.map(|usage| usage.model.id.clone()),
            model_display_name: of.map(|usage| usage.model.display_name.clone()),
            total_duration_ms: of.map(|usage| usage.cost.total_duration_ms),
            tool_call_count: Some(tool_call_count),
            tool_breakdown,
            compaction_count,
            used_percentage: used_percentage.map(|window| window.used_percentage),
        };
        let sessions = SessionRepository::new(database, &*self.parts.repos.stamps);
        sessions.update_metrics(record_id, &metrics)?;
        let Some(usage) = usage else {
            return Ok(());
        };
        let record = sessions.find_by_any_id(record_id)?;
        let (conversation_id, effort) = record.map_or((None, None), |record| {
            (record.agent_session_id, record.applied_effort)
        });
        self.record_usage(
            database,
            RecordSessionUsageInput {
                session_record_id: record_id.to_owned(),
                session_started_at: session_started_at.to_owned(),
                session_type: session_type.map(str::to_owned),
                conversation_id,
                tool_call_count,
                compaction_count,
                agent: live.agent_name(session_id),
                effort,
                ..used_by(&usage)
            },
        )
    }

    fn record_usage(
        &self,
        database: &Connection,
        input: RecordSessionUsageInput,
    ) -> Result<(), Failure> {
        UsageHistoryRepository::new(database, &*self.parts.repos.stamps)
            .record_session_usage(&input)?;
        Ok(())
    }

    /// `captureWorkflowAgentUsage`: what a workflow's own agent has used so far. It has no record of its own, so only
    /// the history has it, under the id of its session.
    pub fn capture_workflow_agent_usage(&self, project_id: &str, session: &Session) {
        let database = self.parts.repos.databases.get(project_id);
        let captured = database
            .map_err(Failure::from)
            .and_then(|database| self.capture_workflow_agent(&database, session));
        self.report_capture(captured, "workflow_usage_capture");
    }

    pub(crate) fn capture_workflow_agent(
        &self,
        database: &Connection,
        session: &Session,
    ) -> Result<(), Failure> {
        let live = &self.parts.sessions;
        // Without its conversation, every run would count the whole of it again.
        let conversation_id = given(session.agent_session_id.as_deref());
        let (Some(usage), Some(conversation_id)) = (live.usage(&session.id), conversation_id)
        else {
            return Ok(());
        };
        let agent = live.agent_name(&session.id);
        let reads = given(agent.as_deref()).and_then(|agent| self.parts.agents.by_name(agent));
        let effort = usage.model.effort.clone();
        let input = RecordSessionUsageInput {
            session_record_id: session.id.clone(),
            session_started_at: session.started_at.clone(),
            session_type: reads.map(|reads| reads.session_type),
            conversation_id: Some(conversation_id.to_owned()),
            tool_call_count: live.tool_call_count(&session.id),
            compaction_count: live.compaction_count(&session.id),
            agent,
            effort: effort.or_else(|| self.parts.efforts.get(&session.id)),
            ..used_by(&usage)
        };
        self.record_usage(database, input)
    }

    /// `locateRunTranscript`: where a session's transcript is. `None` for an agent whose transcripts have no such
    /// answer, and when nothing says where it is.
    fn locate(
        &self,
        sessions: Option<&SessionRepository<'_>>,
        session_id: &str,
        record_id: &str,
        can_read: impl Fn(&TranscriptReads) -> bool,
    ) -> Result<Option<RunTranscript>, RepositoryError> {
        let live = &self.parts.sessions;
        let Some(agent_name) = live.agent_name(session_id).filter(|name| !name.is_empty()) else {
            return Ok(None);
        };
        let Some(reads) = self.parts.agents.by_name(&agent_name).filter(can_read) else {
            return Ok(None);
        };
        let transcript_path = live
            .usage(session_id)
            .and_then(|usage| usage.transcript_path);
        let record = match sessions {
            Some(sessions) => sessions.find_by_any_id(record_id)?,
            None => None,
        };
        let of = record.as_ref();
        let place = TranscriptPlace {
            agent_name,
            transcript_path,
            agent_session_id: of.and_then(|record| record.agent_session_id.clone()),
            cwd: of.map(|record| record.cwd.clone()),
            cli_target: parse_stored_cli_target(of.and_then(|record| record.cli_target.as_deref())),
        };
        let is_named = given(place.agent_session_id.as_deref()).is_some()
            && given(place.cwd.as_deref()).is_some();
        let is_located = is_named || given(place.transcript_path.as_deref()).is_some();
        Ok(is_located.then_some(RunTranscript {
            place,
            record,
            scopes_by_time: reads.scopes_by_time,
        }))
    }

    /// Reads when it is its turn, and not before the last copy of a transcript from another computer is here.
    async fn read_in_turn<Request: RetrievalRequest>(
        &self,
        settled: Option<LocalBoxFuture<'static, ()>>,
        request: Request,
    ) -> Result<Request::Answer, CallError> {
        if let Some(settled) = settled {
            settled.await;
        }
        let _turn = self.reads.lock().await;
        call(&*self.parts.worker, &request, CallTimeout::Never).await
    }

    /// `refineTranscriptTokens`: puts the tokens of the whole conversation on a session's record, from its transcript.
    /// What [`capture_session_metrics`](Self::capture_session_metrics) wrote is only the context it ended with.
    /// Nobody waits for it, and where the transcript is, is looked up now.
    pub fn refine_transcript_tokens(
        self: &Rc<Self>,
        project_id: &str,
        session_id: &str,
        record_id: &str,
    ) {
        const STEP: &str = "transcript_tokens";
        let located = (|| -> Result<_, Failure> {
            let repos = self.parts.repos.of(Some(project_id))?;
            Ok(
                self.locate(Some(&repos.sessions()), session_id, record_id, |reads| {
                    reads.usage
                })?,
            )
        })();
        let place = match located {
            Ok(Some(located)) => located.place,
            Ok(None) => return,
            Err(error) => return self.report(&*error, STEP),
        };
        let settled = self.parts.sessions.remote_transcript_settled(session_id);
        let (app, project_id, record_id) =
            (self.clone(), project_id.to_owned(), record_id.to_owned());
        detach(&*self.parts.background, async move {
            match app.read_in_turn(settled, ReadUsage(place)).await {
                Ok(Some(usage)) => {
                    let written = app.when_open(&project_id, |sessions| {
                        sessions.update_transcript_tokens(
                            &record_id,
                            usage.input_tokens,
                            usage.output_tokens,
                        )
                    });
                    if let Err(error) = written {
                        app.report(&error, STEP);
                    }
                }
                Ok(None) => {}
                Err(error) => app.report(&error, STEP),
            }
        });
    }

    /// `runStartMs`: when this run of a session began. The newest earlier run ends at the same number, or a tool call
    /// between the two would count twice, or not at all.
    fn run_start(&self, session_id: &str, record: Option<&SessionRecord>) -> Option<i64> {
        let session = self.parts.sessions.get(session_id);
        let started_at = session.map(|session| session.started_at);
        time_of(&started_at.or_else(|| record.map(|record| record.started_at.clone()))?)
    }

    /// `readTranscriptToolResultTokens`: how many tokens the results of each tool had, in all runs of a session. The
    /// runs that lack them are read first.
    pub async fn read_transcript_tool_result_tokens(
        self: &Rc<Self>,
        project_id: Option<&str>,
        session_id: &str,
    ) -> Option<IndexMap<String, Number>> {
        let live = self.read_live_run(project_id, session_id);
        let earlier = self.read_earlier_runs(project_id, session_id);
        let (live, earlier) = join(live, earlier).await;
        sum_tool_result_tokens(&[earlier, live])
    }

    /// `readLiveRunToolResultTokens`. It does not wait for its turn, because a user waits for it.
    async fn read_live_run(
        &self,
        project_id: Option<&str>,
        session_id: &str,
    ) -> Option<IndexMap<String, Number>> {
        let request = (|| -> Result<_, Failure> {
            let repos = project_id
                .map(|id| self.parts.repos.of(Some(id)))
                .transpose()?;
            let sessions = repos.as_ref().map(|repos| repos.sessions());
            let can_read = |reads: &TranscriptReads| reads.tool_result_tokens;
            let located = self.locate(sessions.as_ref(), session_id, session_id, can_read)?;
            Ok(located.map(|located| ReadToolResultTokens {
                since_ms: self.run_start(session_id, located.record.as_ref()),
                until_ms: None,
                place: located.place,
            }))
        })();
        let read = match request {
            Ok(None) => return None,
            Ok(Some(request)) => {
                let read = call(&*self.parts.worker, &request, CallTimeout::Never);
                read.await.map_err(Failure::from)
            }
            Err(error) => Err(error),
        };
        read.unwrap_or_else(|error| {
            self.report(&*error, "live_result_tokens");
            None
        })
    }

    /// `readEarlierRunToolResultTokens`
    async fn read_earlier_runs(
        self: &Rc<Self>,
        project_id: Option<&str>,
        session_id: &str,
    ) -> Option<IndexMap<String, Number>> {
        let project_id = project_id?;
        let read = async {
            let Some(track) = self.track_of(project_id, session_id)? else {
                return Ok(None);
            };
            self.fill_track(project_id, session_id, &track, false).await;
            // Read after that, which may just have written some.
            let rows = self.when_open(project_id, |sessions| {
                let isolated = track.isolated_swimlane_id.as_deref();
                sessions.get_earlier_run_tool_totals(
                    &track.task_id,
                    isolated,
                    session_id,
                    &|groups| merge_tool_breakdowns(&groups),
                )
            })?;
            let rows = rows.into_iter().flat_map(|totals| totals.tool_breakdown);
            let estimates: IndexMap<String, Number> = rows
                .filter_map(|row| Some((row.tool_name, row.result_tokens?)))
                .collect();
            Ok::<_, Failure>(Some(estimates).filter(|estimates| !estimates.is_empty()))
        };
        read.await.unwrap_or_else(|error| {
            self.report(&*error, "earlier_result_tokens");
            None
        })
    }

    /// `sessionTrackOf`
    fn track_of(&self, project_id: &str, session_id: &str) -> Result<Option<Track>, Failure> {
        if let Some(session) = self.parts.sessions.get(session_id) {
            return Ok(Some(Track {
                task_id: session.task_id,
                isolated_swimlane_id: session.isolated_swimlane_id.flatten(),
            }));
        }
        let repos = self.parts.repos.of(Some(project_id))?;
        let record = repos.sessions().find_by_any_id(session_id)?;
        Ok(record.map(|record| Track {
            task_id: record.task_id,
            isolated_swimlane_id: record.isolated_swimlane_id,
        }))
    }

    /// `fillEarlierRunResultTokens`: reads the tokens of the tools' results for the earlier runs of a session that
    /// lack them. A run that ended with the app has none. Gives back whether a record changed.
    ///
    /// `is_queued` is for a read nobody waits for. A read that a user waits for goes ahead of one in the queue.
    pub async fn fill_earlier_run_result_tokens(
        self: &Rc<Self>,
        project_id: &str,
        session_id: &str,
        is_queued: bool,
    ) -> bool {
        match self.track_of(project_id, session_id) {
            Ok(Some(track)) => {
                self.fill_track(project_id, session_id, &track, is_queued)
                    .await
            }
            Ok(None) => false,
            Err(error) => {
                self.report(&*error, "earlier_runs_fill");
                false
            }
        }
    }

    /// `fillEarlierRuns`
    async fn fill_track(
        self: &Rc<Self>,
        project_id: &str,
        session_id: &str,
        track: &Track,
        is_queued: bool,
    ) -> bool {
        let runs = match self.runs_to_fill(project_id, session_id, track) {
            Ok(runs) => runs,
            Err(error) => {
                self.report(&*error, "earlier_runs_fill");
                return false;
            }
        };
        let fills: Vec<_> = runs
            .into_iter()
            .map(|run| self.fill(project_id, run, is_queued))
            .collect();
        join_all(fills).await.contains(&true)
    }

    fn runs_to_fill(
        &self,
        project_id: &str,
        session_id: &str,
        track: &Track,
    ) -> Result<Vec<EarlierRun>, Failure> {
        let repos = self.parts.repos.of(Some(project_id))?;
        let sessions = repos.sessions();
        let isolated = track.isolated_swimlane_id.as_deref();
        let records = sessions.list_earlier_run_records(&track.task_id, isolated, session_id)?;
        // The record is read only for a session that the app no longer has.
        let live = self.parts.sessions.get(session_id);
        let record = match live {
            Some(_) => None,
            None => sessions.find_by_any_id(session_id)?,
        };
        let live_start = self.run_start(session_id, record.as_ref());
        let live_folder = live
            .map(|session| session.cwd)
            .or(record.map(|record| record.cwd));
        Ok(self.earlier_runs(&records, live_start, live_folder.as_deref()))
    }

    /// `earlierRunWindows`: the runs that lack their tokens and can be read. Each one ends where the next begins, so
    /// the calls of another run are not in it, though all may be in one transcript.
    fn earlier_runs(
        &self,
        records: &[EarlierRunRecord],
        live_start: Option<i64>,
        live_folder: Option<&str>,
    ) -> Vec<EarlierRun> {
        let runs = records.iter().enumerate().filter_map(|(index, record)| {
            let agent_name = self.filling_agent(record)?;
            let agent_session_id = given(record.agent_session_id.as_deref())?;
            given(Some(&record.cwd))?;
            let ends = match records.get(index + 1) {
                Some(next) => time_of(&next.started_at),
                None => live_start,
            };
            Some(EarlierRun {
                record_id: record.id.clone(),
                agent_session_id: agent_session_id.to_owned(),
                agent_name,
                since_ms: time_of(&record.started_at)?,
                until_ms: ends?,
                folders: folders_of(records, index, live_folder),
                cli_target: parse_stored_cli_target(record.cli_target.as_deref()),
            })
        });
        runs.collect()
    }

    /// `fillingAgentName`: the agent that can say what a run lacks. `None` when it lacks nothing.
    fn filling_agent(&self, record: &EarlierRunRecord) -> Option<String> {
        if given(record.result_tokens_read_at.as_deref()).is_some() {
            return None;
        }
        let rows = parse_tool_breakdown(record.tool_breakdown.as_deref());
        if rows.is_empty() || rows.iter().any(|row| row.result_tokens.is_some()) {
            return None;
        }
        let agent = self.parts.agents.by_session_type(&record.session_type)?;
        (agent.tool_result_tokens && agent.scopes_by_time).then_some(agent.agent)
    }

    /// `fillEarlierRun`: reads one run, or gives the read that another one started.
    fn fill(
        self: &Rc<Self>,
        project_id: &str,
        run: EarlierRun,
        is_queued: bool,
    ) -> Shared<LocalBoxFuture<'static, bool>> {
        let existing = self.fills.borrow().get(&run.record_id).cloned();
        if let Some(existing) = existing {
            let overtakes = existing.is_waiting.get() && !is_queued;
            let failed_at = existing.failed_at.get();
            let is_due =
                failed_at.is_some_and(|at| self.parts.timers.now_ms() - at >= FAILED_FILL_RETRY_MS);
            if let Some(settled) = existing.settled.get().filter(|_| !overtakes && !is_due) {
                return settled.clone();
            }
        }
        let fill = Rc::new(Fill::default());
        fill.is_waiting.set(is_queued);
        let fills = &self.fills;
        fills
            .borrow_mut()
            .insert(run.record_id.clone(), fill.clone());
        let (app, project_id, filling) = (self.clone(), project_id.to_owned(), fill.clone());
        let work = async move {
            if !is_queued {
                return app.read_earlier_run(&project_id, &run, &filling).await;
            }
            let _turn = app.reads.lock().await;
            // Overtaken. To wait for the other read here would hold up those of other sessions.
            let is_ours = |fill| Rc::ptr_eq(fill, &filling);
            if !app.fills.borrow().get(&run.record_id).is_some_and(is_ours) {
                return false;
            }
            filling.is_waiting.set(false);
            app.read_earlier_run(&project_id, &run, &filling).await
        };
        let settled = fill
            .settled
            .get_or_init(|| work.boxed_local().shared())
            .clone();
        // It goes on when the one who asked is gone.
        detach(&*self.parts.background, settled.clone().map(drop));
        settled
    }

    /// `readEarlierRunWindow`: reads one run and writes its tokens down. Gives back whether the record changed.
    async fn read_earlier_run(&self, project_id: &str, run: &EarlierRun, fill: &Fill) -> bool {
        let failed = || {
            fill.failed_at.set(Some(self.parts.timers.now_ms()));
            false
        };
        let mut found = None;
        for folder in &run.folders {
            let request = ReadToolResultTokens {
                place: TranscriptPlace {
                    agent_name: run.agent_name.clone(),
                    transcript_path: None,
                    agent_session_id: Some(run.agent_session_id.clone()),
                    cwd: Some(folder.clone()),
                    cli_target: run.cli_target.clone(),
                },
                since_ms: Some(run.since_ms),
                until_ms: Some(run.until_ms),
            };
            match call(&*self.parts.worker, &request, CallTimeout::Never).await {
                Ok(None) => {}
                Ok(tokens) => {
                    found = tokens;
                    break;
                }
                Err(error) => {
                    self.report(&error, "earlier_run_read");
                    return failed();
                }
            }
        }
        // To look again costs little, so that there is no transcript is not written down.
        let Some(tokens) = found else {
            return false;
        };
        let tokens: HashMap<String, Number> = tokens.into_iter().collect();
        let written = self.when_open(project_id, |sessions| {
            let changed = sessions.merge_transcript_result_tokens(&run.record_id, &tokens)?;
            if !changed {
                // To read it again would cost the whole transcript, for nothing.
                sessions.mark_result_tokens_read(&run.record_id)?;
            }
            Ok(changed)
        });
        match written {
            Ok(Some(changed)) => changed,
            Ok(None) => failed(),
            Err(error) => {
                self.report(&error, "earlier_run_write");
                failed()
            }
        }
    }

    /// `refineTranscriptToolCounts`: counts the tools of a session in its transcript, for a record that has no count.
    /// One that has a count gets only the tokens of the results. Nobody waits for it.
    pub fn refine_transcript_tool_counts(
        self: &Rc<Self>,
        project_id: &str,
        session_id: &str,
        record_id: &str,
    ) {
        const STEP: &str = "transcript_tool_counts";
        let request = match self.tool_counts_request(project_id, session_id, record_id) {
            Ok(Some(request)) => request,
            Ok(None) => return,
            Err(error) => return self.report(&*error, STEP),
        };
        let settled = self.parts.sessions.remote_transcript_settled(session_id);
        let (app, project_id, record_id) =
            (self.clone(), project_id.to_owned(), record_id.to_owned());
        detach(&*self.parts.background, async move {
            match app.read_in_turn(settled, request).await {
                Ok(Some(counts)) => {
                    let counts = ToolCallTotals {
                        tool_call_count: counts.tool_call_count,
                        tool_breakdown: counts.tool_breakdown,
                    };
                    let written = app.when_open(&project_id, |sessions| {
                        sessions.update_transcript_tool_counts(&record_id, &counts)
                    });
                    if let Err(error) = written {
                        app.report(&error, STEP);
                    }
                }
                Ok(None) => {}
                Err(error) => app.report(&error, STEP),
            }
        });
    }

    fn tool_counts_request(
        &self,
        project_id: &str,
        session_id: &str,
        record_id: &str,
    ) -> Result<Option<ReadToolCounts>, Failure> {
        let repos = self.parts.repos.of(Some(project_id))?;
        let sessions = repos.sessions();
        let located = self.locate(Some(&sessions), session_id, record_id, |reads| {
            reads.tool_counts
        })?;
        let Some(located) = located else {
            return Ok(None);
        };
        // An agent that reads only the whole of a conversation would count its earlier runs again.
        if let Some(record) = located.record.as_ref().filter(|_| !located.scopes_by_time)
            && let Some(conversation) = given(record.agent_session_id.as_deref())
            && sessions.has_earlier_record_of_conversation(&record.id, conversation)?
        {
            return Ok(None);
        }
        Ok(Some(ReadToolCounts {
            since_ms: self.run_start(session_id, located.record.as_ref()),
            // Now, because the next run may begin before it is this read's turn.
            until_ms: Number::from(self.parts.timers.now_ms()),
            place: located.place,
        }))
    }
}

/// What the agent said of the whole conversation. The rest is left empty.
fn used_by(usage: &SessionUsage) -> RecordSessionUsageInput {
    RecordSessionUsageInput {
        session_record_id: String::new(),
        session_started_at: String::new(),
        session_type: None,
        conversation_id: None,
        cumulative_cost_usd: usage.cost.total_cost_usd,
        total_input_tokens: usage.context_window.total_input_tokens,
        total_output_tokens: usage.context_window.total_output_tokens,
        cumulative_duration_ms: Some(usage.cost.total_duration_ms),
        tool_call_count: Number::ZERO,
        model_id: Some(usage.model.id.clone()),
        model_display_name: Some(usage.model.display_name.clone()),
        compaction_count: Number::ZERO,
        agent: None,
        effort: None,
    }
}

/// `transcriptCwdCandidates`: the run's own folder, those of later runs of its conversation from the newest on, and
/// the one of the live session.
fn folders_of(
    records: &[EarlierRunRecord],
    index: usize,
    live_folder: Option<&str>,
) -> IndexSet<String> {
    let run = &records[index];
    let later = records[index + 1..].iter().rev();
    let later = later
        .filter(|later| later.agent_session_id == run.agent_session_id && !later.cwd.is_empty());
    let folders = std::iter::once(run).chain(later).map(|record| &*record.cwd);
    let folders = folders.chain(given(live_folder));
    folders.map(str::to_owned).collect()
}
