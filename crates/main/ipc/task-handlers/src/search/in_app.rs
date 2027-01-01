//! The search and the answers of the running app. Everything here passes a call on.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::agent::prompt::answer_session::OnAnswerEvent;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_config::outside::Later;
use kangentic_git_worktrees::state::search_core::{
    SearchError, SearchEverythingInput, SearchParts,
};
use kangentic_retrieval_index::answer::answer_run::{
    AnswerRun, AnswerRunError, AnswerRunFor, AnswerRuns, NoAnswerRun,
};
use kangentic_retrieval_index::retrieval_service::{RebuildError, RetrievalService};
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_content::retrieval::answer_agent::AgentJob;
use kangentic_shared_types::{KnowledgeGraphRebuildPlan, KnowledgeGraphStatus, SearchHit};

use super::{Answerers, AskError, Everything, SearchIndex};

impl Everything for SearchParts {
    fn search(&self, input: SearchEverythingInput) -> Later<Result<Vec<SearchHit>, SearchError>> {
        let parts = self.clone();
        Box::pin(async move { parts.run_search_everything(input).await })
    }
}

impl SearchIndex for RetrievalService {
    fn status(&self) -> BoxFuture<'_, KnowledgeGraphStatus> {
        Box::pin(self.status())
    }

    fn prewarm_embed_worker(&self) {
        self.prewarm_embed_worker();
    }

    fn rebuild_plan(&self) -> BoxFuture<'_, Result<KnowledgeGraphRebuildPlan, RebuildError>> {
        Box::pin(self.rebuild_plan())
    }

    fn rebuild_everything(&self) -> BoxFuture<'_, Result<KnowledgeGraphRebuildPlan, RebuildError>> {
        Box::pin(self.rebuild_everything())
    }

    fn task_summary<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> BoxFuture<'a, Option<String>> {
        Box::pin(self.task_summary(project_id, task_id))
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        self.embedder()
    }

    fn refresh_records(&self, project_id: &str) {
        self.refresh_records(project_id);
    }
}

/// The agents of the app, and the programs they run.
#[derive(Clone)]
pub struct AppAnswerers {
    pub runs: AnswerRuns,
    pub programs: Arc<CliRuns>,
    pub agents: AgentRegistry,
}

impl Answerers for AppAnswerers {
    fn resolve(
        &self,
        home_project_id: &str,
        chat_id: &str,
    ) -> Later<Result<Result<AnswerRun, NoAnswerRun>, AnswerRunError>> {
        let runs = self.runs.clone();
        let (home_project_id, chat_id) = (home_project_id.to_owned(), chat_id.to_owned());
        Box::pin(async move {
            let wanted = AnswerRunFor {
                home_project_id: &home_project_id,
                chat_id: &chat_id,
                with_search: true,
                job: AgentJob::Answer,
            };
            runs.resolve(wanted).await
        })
    }

    /// The original has the adapter in its run. A run here has the agent alone, so its adapter is found by name.
    fn has_sessions(&self, run: &AnswerRun) -> bool {
        let adapter = self.agents.get(run.agent.name());
        adapter.is_some_and(|adapter| adapter.has(Feature::OpensAnswerSession))
    }

    fn ask_once(
        &self,
        run: &AnswerRun,
        prompt: String,
        on_event: OnAnswerEvent,
    ) -> Later<Result<String, AskError>> {
        let (directories, run) = (self.runs.directories.clone(), run.clone());
        Box::pin(async move {
            directories
                .with_answer_run_directory(|run_directory| async move {
                    let mut request = run.request(prompt, run_directory);
                    request.on_event = Some(on_event);
                    let answer = run.agent.answer_from_context(request);
                    answer.await.map_err(AskError::Agent)
                })
                .await
        })
    }

    fn stop_runs_of(&self, chat_id: &str) {
        self.programs.stop_cli_runs_for_chat(chat_id);
    }
}
