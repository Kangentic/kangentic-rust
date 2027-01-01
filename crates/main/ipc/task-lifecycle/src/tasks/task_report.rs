//! `task-report.ts`: reads what the view of a finished task shows, its route, and the last message of its agent.

use std::collections::HashMap;
use std::fmt;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{Either, join3, select};
use indexmap::IndexMap;
use kangentic_activity_tracking::local_time::iso_text;
use kangentic_activity_tracking::{ActivityIntervalStore, IntervalAgent, Timers};
use kangentic_agent_common::agent::cli::cli_target::parse_stored_cli_target;
use kangentic_db_repositories::{DesignAgentUsageRepository, SessionRepository};
use kangentic_retrieval_index::remote_targets::{
    RemoteExecutionAgents, RemoteTargets, collect_remote_targets,
};
use kangentic_retrieval_index::retrieval_service::ReadTaskSummary;
use kangentic_retrieval_index::search::task_knowledge::TaskKnowledge;
use kangentic_retrieval_index::worker::calls::{
    CallTimeout, RetrievalCalls, RetrievalRequest, call,
};
use kangentic_shared_content::retrieval::answer_agent::task_summaries_on;
use kangentic_shared_types::{
    AppConfigKnowledgeGraph, Number, StoredCliTarget, TaskLastMessage, TaskReport,
    TaskReportRouteColumn, TaskReportSummaryState,
};
use kangentic_usage_stats::merge_tool_breakdowns;
use kangentic_workflows::agent::agent_app::{Background, Settings};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::app::{Failure, HANDLER_STEP, Reports};
use crate::projects::project_repos::ProjectRepos;
use crate::tasks::task_report_assemble::{
    TaskConversationUsage, TaskReportInput, assemble_task_report, assemble_task_route,
};

/// How long the report waits for the search index, which can be busy or starting.
const INDEX_WAIT: Duration = Duration::from_secs(8);
const LAST_MESSAGE_TIMEOUT: Duration = Duration::from_secs(15);
const AUTOMATION_RUNS_READ: u32 = 1_000;
const DEFAULT_COMMIT_LIMIT: Number = Number::new(20.0);

/// `usage.taskConversations`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTaskConversations {
    pub project_id: String,
    pub task_id: String,
}

impl RetrievalRequest for ReadTaskConversations {
    const METHOD: &'static str = "usage.taskConversations";
    type Answer = Vec<TaskConversationUsage>;
}

/// `TaskKnowledgeLimits`. `null` lists all.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct KnowledgeLimits {
    pub commits: Option<Number>,
    pub files: Option<Number>,
}

/// `task.knowledge`
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTaskKnowledge {
    pub project_id: String,
    pub task_ids: Vec<String>,
    pub limits: KnowledgeLimits,
}

impl RetrievalRequest for ReadTaskKnowledge {
    const METHOD: &'static str = "task.knowledge";
    type Answer = IndexMap<String, TaskKnowledge>;
}

/// `MessageTrailReadFacts`: which conversation, and where its transcript is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationFacts {
    pub session_type: String,
    pub agent_session_id: String,
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    pub transcript_path: Option<String>,
}

/// `transcript.finalReply`, with no turn to begin at.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadFinalReply {
    pub facts: ConversationFacts,
    pub remote_targets: RemoteTargets,
}

/// The parts of an `AgentReply` that are shown.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FinalReply {
    pub text: String,
    pub ts: Number,
}

impl RetrievalRequest for ReadFinalReply {
    const METHOD: &'static str = "transcript.finalReply";
    type Answer = Option<FinalReply>;
}

/// `TaskReportReadOptions`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaskReportReadOptions {
    pub commit_limit: Number,
    /// The turn ledger of the index is read, for the tokens.
    pub include_ledger: bool,
    pub include_index: bool,
}

impl Default for TaskReportReadOptions {
    fn default() -> Self {
        Self {
            commit_limit: DEFAULT_COMMIT_LIMIT,
            include_ledger: true,
            include_index: true,
        }
    }
}

/// Reads the reports of tasks.
#[derive(Clone)]
pub struct TaskReports {
    pub repos: ProjectRepos,
    pub settings: Rc<dyn Settings>,
    pub retrieval: Arc<dyn RetrievalCalls>,
    pub remote_agents: Rc<dyn RemoteExecutionAgents>,
    pub reports: Rc<dyn Reports>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
}

fn summary_state(
    summary: Option<String>,
    is_indexing: bool,
    knowledge_graph: Option<&AppConfigKnowledgeGraph>,
) -> TaskReportSummaryState {
    let is_on = knowledge_graph.is_some_and(|config| config.enabled == Some(true));
    match summary.filter(|text| !text.is_empty()) {
        Some(text) => TaskReportSummaryState::Written { text },
        None if !is_indexing => TaskReportSummaryState::IndexingOff,
        None if !is_on || !task_summaries_on(knowledge_graph) => TaskReportSummaryState::Off,
        None => TaskReportSummaryState::Pending,
    }
}

impl TaskReports {
    /// `readFromIndex`: asks at once, and waits for the answer so long. A failure is reported even when it comes
    /// after that.
    fn read_from_index<Request: RetrievalRequest<Answer: 'static> + 'static>(
        &self,
        request: &Request,
    ) -> impl Future<Output = Option<Request::Answer>> + use<Request> {
        let reading = call(&*self.retrieval, request, CallTimeout::Interactive);
        let reports = self.reports.clone();
        let (tell, told) = oneshot::channel();
        self.background.spawn(Box::pin(async move {
            let answer = reading.await.map_err(|error| {
                let tags = [("area", "transcripts"), ("step", "task_report_index_read")];
                reports.report(HANDLER_STEP, &error, &tags, &[]);
                tracing::warn!("[task-report] index read failed: {error}");
            });
            // Nobody waits for it any more when it is late.
            let _ = tell.send(answer.ok());
        }));
        let timers = self.timers.clone();
        let (over, is_over) = oneshot::channel::<()>();
        let timer = timers.after(INDEX_WAIT, move || drop(over));
        async move {
            let Either::Left((answer, _)) = select(told, is_over).await else {
                return None;
            };
            timers.clear(timer);
            answer.ok().flatten()
        }
    }

    /// `readTaskReport`
    ///
    /// # Errors
    /// When the project's database cannot be read. What the index cannot say is left out.
    pub async fn read(
        &self,
        project_id: &str,
        task_id: &str,
        options: TaskReportReadOptions,
    ) -> Result<TaskReport, Failure> {
        let (sessions, intervals, automation_runs, conditions) = {
            let repos = self.repos.of(Some(project_id))?;
            let sessions = SessionRepository::new(repos.database(), &*self.repos.stamps)
                .list_task_report_records(task_id)?;
            let intervals = ActivityIntervalStore::new(repos.database())
                .for_task(task_id, IntervalAgent::Task)?;
            let runs = repos
                .automation_runs()
                .list_for_task(task_id, AUTOMATION_RUNS_READ)?;
            let conditions: HashMap<String, String> = repos
                .automations()
                .list_all()?
                .into_iter()
                .filter_map(|automation| Some((automation.id, automation.condition?)))
                .filter(|(_, condition)| !condition.is_empty())
                .collect();
            (sessions, intervals, runs, conditions)
        };
        let settings = self.settings.global();
        let knowledge_graph = settings.knowledge_graph.as_ref();
        let is_indexing = knowledge_graph.and_then(|config| config.indexing_enabled) != Some(false);

        let (ledger, knowledge, summary_text) = if is_indexing && options.include_index {
            let conversations = ReadTaskConversations {
                project_id: project_id.to_owned(),
                task_id: task_id.to_owned(),
            };
            let conversations = options
                .include_ledger
                .then(|| self.read_from_index(&conversations));
            let knowledge = self.read_from_index(&ReadTaskKnowledge {
                project_id: project_id.to_owned(),
                task_ids: vec![task_id.to_owned()],
                limits: KnowledgeLimits {
                    commits: Some(options.commit_limit),
                    files: None,
                },
            });
            let summary = self.read_from_index(&ReadTaskSummary {
                project_id: project_id.to_owned(),
                task_id: task_id.to_owned(),
            });
            let ledger = async {
                match conversations {
                    Some(reading) => reading.await,
                    None => None,
                }
            };
            let (ledger, knowledge, summary) = join3(ledger, knowledge, summary).await;
            let of_task = knowledge.and_then(|mut by_task| by_task.swap_remove(task_id));
            (ledger, of_task, summary.flatten())
        } else {
            (None, None, None)
        };

        let repos = self.repos.kept(project_id)?;
        let merge = |groups: Vec<Vec<_>>| merge_tool_breakdowns(&groups);
        Ok(assemble_task_report(TaskReportInput {
            sessions,
            swimlanes: repos.swimlanes().list_all()?,
            moves: repos.task_moves().list_for_task(task_id)?,
            intervals,
            summary: SessionRepository::new(repos.database(), &*self.repos.stamps)
                .get_summary_for_task(task_id, &merge)?,
            automation_runs,
            conditions,
            background_calls: repos.background_calls().list_for_task(task_id)?,
            ledger,
            design_agent_usage: DesignAgentUsageRepository::new(
                repos.database(),
                &*self.repos.stamps,
            )
            .list_for_task(task_id)?,
            knowledge,
            summary_state: summary_state(summary_text, is_indexing, knowledge_graph),
            now_ms: self.timers.now_ms(),
        })?)
    }

    /// `readTaskRoute`
    ///
    /// # Errors
    /// When the project's database cannot be read.
    pub fn route(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Vec<TaskReportRouteColumn>, Failure> {
        let repos = self.repos.of(Some(project_id))?;
        let swimlanes = repos.swimlanes().list_all()?;
        let moves = repos.task_moves().list_for_task(task_id)?;
        Ok(assemble_task_route(
            &swimlanes,
            &moves,
            self.timers.now_ms(),
        )?)
    }

    /// `readTaskLastMessage`: `None` when there is none, or it cannot be read.
    ///
    /// # Errors
    /// When the project's database cannot be read.
    pub async fn last_message(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<TaskLastMessage>, Failure> {
        if project_id.is_empty() {
            return Ok(None);
        }
        let newest = {
            let database = self.repos.databases.get(project_id)?;
            SessionRepository::new(&database, &*self.repos.stamps)
                .get_latest_agent_session_for_task(task_id)?
        };
        let Some(newest) = newest.filter(|record| !record.agent_session_id.is_empty()) else {
            return Ok(None);
        };
        let request = ReadFinalReply {
            facts: ConversationFacts {
                session_type: newest.session_type,
                agent_session_id: newest.agent_session_id,
                cwd: newest.cwd,
                cli_target: parse_stored_cli_target(newest.cli_target.as_deref()),
                transcript_path: newest.transcript_path,
            },
            remote_targets: collect_remote_targets(&*self.remote_agents),
        };
        let reading = pin!(call(
            &*self.retrieval,
            &request,
            CallTimeout::After(LAST_MESSAGE_TIMEOUT)
        ));
        let read = async {
            let Some(reply) = reading.await? else {
                return Ok(None);
            };
            let written_at = reply.ts.get().is_finite().then(|| iso_text(reply.ts.get()));
            Ok::<_, Failure>(Some(TaskLastMessage {
                text: reply.text,
                written_at: written_at.transpose()?,
            }))
        };
        Ok(read.await.unwrap_or_else(|error| {
            let tags = [("area", "transcripts"), ("step", "task_last_message_read")];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!("[task-report] last message read failed: {error}");
            None
        }))
    }
}

impl fmt::Debug for TaskReports {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskReports")
            .finish_non_exhaustive()
    }
}
