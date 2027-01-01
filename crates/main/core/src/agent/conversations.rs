//! What the agents said and what they used: the conversations, and the numbers of the usage page.
//!
//! The search worker reads both, as in the original. No agent of this computer has a conversation here, because the
//! agents have an empty home folder (`agents.rs`).

use std::error::Error;
use std::future::ready;
use std::rc::Rc;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_activity_tracking::ActivityTotals;
use kangentic_agent_common::clock::{Clock as _, SystemClock};
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::project_context::AppAgents;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_ipc_handlers::register_all::messages::Answers;
use kangentic_ipc_session_handlers::sessions::{summaries_of_project, summary_of_task};
use kangentic_ipc_session_handlers::transcripts::TranscriptMessages;
use kangentic_ipc_session_handlers::usage_stats::UsageStatsMessages;
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls, call};
use kangentic_retrieval_worker::worker::requests::{ReadUsage, UsageRead};
use kangentic_shared_types::{Number, SubagentUsageTotals};
use kangentic_usage_stats::{
    BackgroundCallGroupRow, DesignAgentGroupRow, GroupedTurnUsageRow, RepresentedSums,
    UsageCostGroupRow, UsageProject, UsageReadError, UsageReader, UsageRollupRow, UsageStatsHost,
    UsageStatsService, UsageWindow, UsageWindowTotals,
};
use kangentic_window_api::messages::sessions;
use kangentic_workflows::app::Projects as _;
use serde::de::DeserializeOwned;

use super::agents::AgentSide;
use crate::shared::{AppProjects, Shared};

/// The two parts that answer.
pub struct ConversationSide {
    pub transcripts: Rc<TranscriptMessages>,
    pub usage: Rc<UsageStatsMessages>,
    /// The numbers themselves, for the agents' tools too.
    pub stats: Rc<UsageStatsService<UsageOfProjects>>,
}

impl ConversationSide {
    pub fn new(shared: &Shared, agents: &AgentSide, calls: Arc<dyn RetrievalCalls>) -> Self {
        let known = Rc::new(AppAgents(Arc::clone(&agents.registry)));
        let stats = UsageStatsService::new(
            UsageOfProjects {
                projects: shared.projects.clone(),
                agents: Arc::clone(&agents.registry),
                calls: Arc::clone(&calls),
            },
            TimeZone::system(),
        );
        let stats = Rc::new(stats);
        Self {
            transcripts: Rc::new(TranscriptMessages {
                repos: shared.repos(),
                sessions: Rc::clone(&shared.agents.sessions),
                retrieval: calls,
                remote_agents: known.clone(),
                names: known,
                reports: shared.reports.clone(),
            }),
            usage: Rc::new(UsageStatsMessages {
                sessions: Rc::clone(&shared.agents.live_usage),
                stats: stats.clone(),
            }),
            stats,
        }
    }
}

/// What the sessions of the finished tasks used, by the messages of `registerSessionHandlers`.
pub fn summaries(to: &mut impl Answers, part: &Rc<TranscriptMessages>) {
    let this = Rc::clone(part);
    to.answer(move |_, asked: sessions::GetSummary| {
        let read = || {
            let open = this.repos.context(None)?.project_id;
            summary_of_task(&this.repos, open, &asked.task_id)
        };
        Box::pin(ready(read()))
    });
    let this = Rc::clone(part);
    to.answer(move |_, _: sessions::ListSummaries| {
        let this = Rc::clone(&this);
        Box::pin(async move {
            let open = this.repos.context(None)?.project_id;
            summaries_of_project(&*this.retrieval, open).await
        })
    });
}

/// What `usageStatsService` is made with.
pub struct UsageOfProjects {
    projects: AppProjects,
    agents: Arc<AgentRegistry>,
    calls: Arc<dyn RetrievalCalls>,
}

impl UsageStatsHost for UsageOfProjects {
    type Reader = UsageOfProject;

    fn open_reader(&self, project_id: &str) -> Result<UsageOfProject, UsageReadError> {
        Ok(UsageOfProject {
            project_id: project_id.to_owned(),
            calls: Arc::clone(&self.calls),
        })
    }

    fn projects(&self) -> Result<Vec<UsageProject>, Box<dyn Error + Send + Sync>> {
        let projects = self.projects.list().map_err(|error| error.to_string())?;
        let projects = projects.into_iter().map(|project| UsageProject {
            id: project.id,
            name: project.name,
        });
        Ok(projects.collect())
    }

    fn project_db_exists(&self, project_id: &str) -> bool {
        let paths = self.projects.databases.paths();
        paths.project_database(project_id).exists()
    }

    fn reports_subagent_usage(&self, agent: &str) -> bool {
        self.agents.get(agent).is_some_and(|agent| {
            agent.has(Feature::ParsesSubagentUsage) && agent.has(Feature::StatsSubagentTranscripts)
        })
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "a time of today is a whole number in a float"
    )]
    fn now_ms(&self) -> f64 {
        SystemClock.now_ms() as f64
    }
}

/// `workerUsageReader`: each read is one call to the worker, so a question or a search is answered between them.
pub struct UsageOfProject {
    project_id: String,
    calls: Arc<dyn RetrievalCalls>,
}

impl UsageOfProject {
    async fn read<Answer: DeserializeOwned>(
        &self,
        read: UsageRead,
    ) -> Result<Answer, UsageReadError> {
        let request = ReadUsage {
            project_id: self.project_id.clone(),
            read,
        };
        let answer = call(&*self.calls, &request, CallTimeout::Interactive).await;
        let answer = answer.map_err(|error| match error {
            CallError::Unavailable(reason) => UsageReadError::WorkerUnavailable(reason),
            failed @ CallError::Failed(_) => UsageReadError::Failed(failed.to_string().into()),
        })?;
        serde_json::from_value(answer).map_err(|error| UsageReadError::Failed(error.into()))
    }
}

impl UsageReader for UsageOfProject {
    async fn usage_totals(
        &self,
        window: &UsageWindow,
    ) -> Result<UsageWindowTotals, UsageReadError> {
        let (since, until) = iso(window);
        self.read(UsageRead::Totals(since, until)).await
    }

    async fn usage_rollup(
        &self,
        window: &UsageWindow,
    ) -> Result<Vec<UsageRollupRow>, UsageReadError> {
        let (since, until) = iso(window);
        let read = UsageRead::Rollup(since, until, window.since_ms, window.until_ms);
        self.read(read).await
    }

    async fn usage_cost_groups(
        &self,
        window: &UsageWindow,
        group_ms: f64,
    ) -> Result<Vec<UsageCostGroupRow>, UsageReadError> {
        let (since, until) = iso(window);
        self.read(UsageRead::CostGroups(since, until, group_ms.into()))
            .await
    }

    async fn turn_groups(
        &self,
        window: &UsageWindow,
        group_ms: f64,
    ) -> Result<Vec<GroupedTurnUsageRow>, UsageReadError> {
        let (since, until) = iso(window);
        let (since_ms, until_ms) = (window.since_ms, window.until_ms);
        let read = UsageRead::TurnGroups(since_ms, group_ms.into(), until_ms, since, until);
        self.read(read).await
    }

    async fn count_sessions_represented(
        &self,
        window: &UsageWindow,
        session_record_ids: &[String],
    ) -> Result<Number, UsageReadError> {
        let (since, until) = iso(window);
        let sessions = session_record_ids.to_vec();
        self.read(UsageRead::CountSessions(since, until, sessions))
            .await
    }

    async fn sum_sessions_represented(
        &self,
        window: &UsageWindow,
        session_record_ids: &[String],
    ) -> Result<RepresentedSums, UsageReadError> {
        let (since, until) = iso(window);
        let sessions = session_record_ids.to_vec();
        self.read(UsageRead::SumSessions(since, until, sessions))
            .await
    }

    async fn subagent_totals(
        &self,
        window: &UsageWindow,
    ) -> Result<Vec<SubagentUsageTotals>, UsageReadError> {
        self.read(UsageRead::SubagentTotals(window.since_ms, window.until_ms))
            .await
    }

    async fn earliest_turn_ms(&self) -> Result<Option<Number>, UsageReadError> {
        self.read(UsageRead::EarliestTurn()).await
    }

    async fn activity_totals(
        &self,
        window: &UsageWindow,
    ) -> Result<ActivityTotals, UsageReadError> {
        self.read(UsageRead::ActivityTotals(window.since_ms, window.until_ms))
            .await
    }

    async fn background_call_groups(
        &self,
        window: &UsageWindow,
        group_ms: f64,
    ) -> Result<Vec<BackgroundCallGroupRow>, UsageReadError> {
        let (since, until) = iso(window);
        let read = UsageRead::BackgroundCallGroups(since, until, group_ms.into());
        self.read(read).await
    }

    async fn design_agent_groups(
        &self,
        window: &UsageWindow,
    ) -> Result<Vec<DesignAgentGroupRow>, UsageReadError> {
        let (since, until) = iso(window);
        let read = UsageRead::DesignAgentGroups(since, until, window.since_ms, window.until_ms);
        self.read(read).await
    }
}

fn iso(window: &UsageWindow) -> (Option<String>, Option<String>) {
    (window.since_iso.clone(), window.until_iso.clone())
}

#[cfg(test)]
mod tests {
    use kangentic_retrieval_index::worker::calls::WorkerFailure;

    use super::*;
    use crate::artifacts::design_app::gone::gone;

    /// The page says of the first that the index restarts, and of the second which project is missing.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_worker_that_is_gone_is_told_from_a_read_that_failed() {
        let index = gone().await.index;
        let calls: Arc<dyn RetrievalCalls> = index.clone();
        let project_id = "project".to_owned();
        let project = UsageOfProject { project_id, calls };
        let answer = |error| *index.answer.lock().unwrap() = Err(error);

        answer(CallError::Unavailable("It restarts.".to_owned()));
        let gone = project.earliest_turn_ms().await.unwrap_err();
        assert!(matches!(gone, UsageReadError::WorkerUnavailable(why) if why == "It restarts."));
        answer(CallError::Failed(WorkerFailure {
            message: "The file is locked.".to_owned(),
            name: None,
            code: None,
        }));
        let failed = project.earliest_turn_ms().await.unwrap_err();
        assert!(matches!(&failed, UsageReadError::Failed(_)), "{failed}");
    }
}
