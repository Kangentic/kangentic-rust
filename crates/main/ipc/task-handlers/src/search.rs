//! The search over everything, and the Knowledge Graph: its map, its index and its answers (`handlers/search.ts`).

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use jiff::tz::TimeZone;
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectoryError;
use kangentic_agent_common::agent::prompt::answer_session::OnAnswerEvent;
use kangentic_agent_common::agent::prompt::answer_session::stdin_json_session::AnswerSessionError;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::is_defect_or_environment_failure;
use kangentic_config::outside::Later;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_git_worktrees::state::search_core::{
    self, ConversationSearch, SearchConversations, SearchError, SearchEverythingInput,
};
use kangentic_retrieval_index::answer::answer_run::{AnswerRun, AnswerRunError, NoAnswerRun};
use kangentic_retrieval_index::answer::answer_session_pool::{AnswerSessionPool, PrimedAnswerChat};
use kangentic_retrieval_index::app::{Caught as AppError, KnownProjects, SearchSettings};
use kangentic_retrieval_index::retrieval_service::{EmbeddingModels, RebuildError};
use kangentic_retrieval_index::search::fusion::MatchKind;
use kangentic_retrieval_index::search::memory_search::{ProjectRef, TranscriptSearchHit};
use kangentic_retrieval_index::search::retrieval_queries::{
    ConversationSearchRequest, RetrievalQueries,
};
use kangentic_retrieval_index::types::Embedder;
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls, call};
use kangentic_retrieval_index::worker::graph_facade::GraphService;
use kangentic_shared_content::retrieval::embedding_models::{
    EmbeddingModelDef, resolve_embedding_model,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    KnowledgeGraphAnswerPrewarm, KnowledgeGraphAnswerStreamPush, KnowledgeGraphBuildProgress,
    KnowledgeGraphProjectSummary, KnowledgeGraphRebuildPlan, KnowledgeGraphSnapshotWire,
    KnowledgeGraphStatus, Number, Project, SearchHit, SearchHitConversationMatchKind,
    SearchRequest, SearchRequestMode, SearchRequestScope,
};

use crate::app::{Background, FixedTags};

mod answer;
mod in_app;
mod requests;
mod trace;

pub use answer::AnswerQuestion;
use answer::Chat;
pub use in_app::AppAnswerers;
pub use requests::{
    AskedProject, NodeInScope, PrepareAnswer, PreparedAnswer, PreparedStatus,
    ProjectIndexSummaryRow, SummarizeProjects,
};
pub use trace::AnswerTraces;

/// `runSearchEverything`
pub trait Everything: Send + Sync {
    fn search(&self, input: SearchEverythingInput) -> Later<Result<Vec<SearchHit>, SearchError>>;
}

/// What the messages ask of `retrievalService`.
pub trait SearchIndex: Send + Sync {
    fn status(&self) -> BoxFuture<'_, KnowledgeGraphStatus>;

    fn prewarm_embed_worker(&self);

    fn rebuild_plan(&self) -> BoxFuture<'_, Result<KnowledgeGraphRebuildPlan, RebuildError>>;

    fn rebuild_everything(&self) -> BoxFuture<'_, Result<KnowledgeGraphRebuildPlan, RebuildError>>;

    fn task_summary<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> BoxFuture<'a, Option<String>>;

    /// `getEmbedder`: none while the search by meaning is off or not ready.
    fn embedder(&self) -> Option<Arc<dyn Embedder>>;

    fn refresh_records(&self, project_id: &str);
}

/// The agents that answer questions.
pub trait Answerers: Send + Sync {
    /// `resolveAnswerRun`: how a chat about this project is answered.
    fn resolve(
        &self,
        home_project_id: &str,
        chat_id: &str,
    ) -> Later<Result<Result<AnswerRun, NoAnswerRun>, AnswerRunError>>;

    /// `Boolean(run.adapter.openAnswerSession)`: the agent can stay open for the questions that follow.
    fn has_sessions(&self, run: &AnswerRun) -> bool;

    /// `withAnswerRunDirectory(...)` around `answerFromContext(...)`: a program of its own answers one question.
    fn ask_once(
        &self,
        run: &AnswerRun,
        prompt: String,
        on_event: OnAnswerEvent,
    ) -> Later<Result<String, AskError>>;

    /// `stopCliRunsForChat`
    fn stop_runs_of(&self, chat_id: &str);
}

/// Every window that shows the Knowledge Graph (`broadcast`). Nothing arrives once the main window is closed, which
/// the messages check first.
pub trait GraphWindows: Send + Sync {
    /// `mainWindow.isDestroyed()`
    fn is_main_destroyed(&self) -> bool;

    /// Sends `IPC.KNOWLEDGE_GRAPH_CHANGED`.
    fn changed(&self, project_id: &str);

    /// Sends `IPC.KNOWLEDGE_GRAPH_BUILD_PROGRESS`.
    fn build_progress(&self, project_id: &str, progress: &KnowledgeGraphBuildProgress);

    /// Sends `IPC.KNOWLEDGE_GRAPH_ANSWER_STREAM`. It comes from any thread, and must not wait for the thread of the
    /// messages, which may be waiting for it to end.
    fn answer_stream(&self, push: &KnowledgeGraphAnswerStreamPush);
}

/// `handlerStepReporter.report(error, { tags })`
pub type ReportStep = Arc<dyn Fn(&Caught, FixedTags<'_>) + Send + Sync>;

/// `answerSessionPool`
pub type AnswerSessions = AnswerSessionPool<PrimedAnswerChat>;

/// Why a message about the search has no answer.
#[derive(Debug, thiserror::Error)]
pub enum SearchMessageError {
    #[error("{}", .0.message)]
    Projects(AppError),
    #[error(transparent)]
    Everything(#[from] SearchError),
    #[error(transparent)]
    Rebuild(#[from] RebuildError),
    #[error(transparent)]
    Index(#[from] CallError),
}

/// Why a question has no answer. The chat shows the text.
#[derive(Debug, thiserror::Error)]
pub enum AskError {
    #[error("{}", .0.message)]
    Projects(AppError),
    #[error(transparent)]
    Run(#[from] AnswerRunError),
    #[error(transparent)]
    Index(#[from] CallError),
    #[error(transparent)]
    Session(#[from] AnswerSessionError),
    /// The agent's own failure.
    #[error("{}", .0.message)]
    Agent(AppError),
    #[error(transparent)]
    Directory(#[from] AnswerDirectoryError),
}

fn caught(error: CaughtError) -> Caught {
    let facts = Facts {
        error,
        ..Facts::default()
    };
    Caught::new(facts, None)
}

fn caught_call(error: &CallError) -> Caught {
    match error {
        CallError::Unavailable(message) => Caught::named("RetrievalUnavailableError", message),
        CallError::Failed(failure) => caught(CaughtError {
            name: Some(failure.name.clone().unwrap_or_else(|| "Error".to_owned())),
            message: failure.message.clone(),
            code: failure.code.clone().map(ErrorCode::Text),
            ..CaughtError::default()
        }),
    }
}

impl AskError {
    /// The error, when it is a defect or the computer refused something. That an agent failed is no defect.
    fn to_report(&self) -> Option<Caught> {
        let error = match self {
            // Node gives every refusal of the disk a code, so the original reports each of these.
            Self::Run(AnswerRunError::Home(error)) | Self::Directory(error) => {
                return Some(Caught::named("Error", &error.to_string()));
            }
            Self::Projects(error)
            | Self::Agent(error)
            | Self::Run(AnswerRunError::Projects(error)) => caught((**error).clone()),
            Self::Index(error) => caught_call(error),
            Self::Session(error) => Caught::named("AnswerSessionError", &error.message),
        };
        Some(error).filter(is_defect_or_environment_failure)
    }
}

/// What the messages about the search work with.
pub struct SearchMessageParts {
    pub projects: Arc<dyn KnownProjects>,
    pub settings: Arc<dyn SearchSettings>,
    pub everything: Arc<dyn Everything>,
    pub queries: RetrievalQueries,
    pub index: Arc<dyn SearchIndex>,
    pub models: Arc<dyn EmbeddingModels>,
    pub graph: Arc<GraphService>,
    pub calls: Arc<dyn RetrievalCalls>,
    pub answerers: Arc<dyn Answerers>,
    pub sessions: Arc<AnswerSessions>,
    pub traces: Arc<dyn AnswerTraces>,
    pub windows: Arc<dyn GraphWindows>,
    pub report: ReportStep,
    pub now_ms: Arc<dyn Fn() -> Number + Send + Sync>,
    pub background: Rc<dyn Background>,
}

/// `registerSearchHandlers`
pub struct SearchMessages(SearchMessageParts);

/// `isCallerSegment`: the id of a chat or a question becomes a part of a URL.
fn is_caller_segment(value: &str) -> bool {
    let is_known = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
    (1..=64).contains(&value.len()) && value.bytes().all(is_known)
}

/// The app's search takes the hits of the index in a type of its own.
fn to_everything_hit(hit: TranscriptSearchHit) -> search_core::TranscriptSearchHit {
    search_core::TranscriptSearchHit {
        chunk_id: hit.chunk_id.into(),
        project_id: hit.project_id,
        project_name: hit.project_name,
        session_id: hit.session_id,
        task_id: hit.task_id,
        task_title: hit.task_title,
        agent_name: hit.agent_name,
        role: hit.role,
        turn_uuid: hit.turn_uuid,
        turn_ts: hit.turn_ts,
        snippet: hit.snippet,
        match_start: hit.match_start.into(),
        match_end: hit.match_end.into(),
        score: Number::new(hit.score),
        match_kind: match hit.match_kind {
            MatchKind::Lexical => SearchHitConversationMatchKind::Lexical,
            MatchKind::Semantic => SearchHitConversationMatchKind::Semantic,
            MatchKind::Hybrid => SearchHitConversationMatchKind::Hybrid,
        },
        match_count: hit.match_count.into(),
    }
}

/// `searchConversations`, with this embedder.
fn conversation_search(
    queries: RetrievalQueries,
    embedder: Option<Arc<dyn Embedder>>,
) -> SearchConversations {
    Arc::new(move |request| {
        let (queries, embedder) = (queries.clone(), embedder.clone());
        Box::pin(async move {
            let named = |project: &Project| ProjectRef {
                id: project.id.clone(),
                name: project.name.clone(),
            };
            let projects: Vec<_> = request.projects.iter().map(named).collect();
            let wanted = ConversationSearchRequest {
                query: &request.query,
                projects: &projects,
                embedder: embedder.as_deref(),
                limit: Some(request.limit),
                task_id: request.task_id.as_deref(),
                embed_wait_ms: Some(request.embed_wait_ms),
            };
            let found = queries.search_conversations(&wanted).await;
            Ok(found.hits.into_iter().map(to_everything_hit).collect())
        })
    })
}

impl SearchMessages {
    #[must_use]
    pub fn new(parts: SearchMessageParts) -> Self {
        let windows = parts.windows.clone();
        parts.graph.set_on_changed(Arc::new(move |project_id| {
            if !windows.is_main_destroyed() {
                windows.changed(project_id);
            }
        }));
        let windows = parts.windows.clone();
        parts
            .graph
            .set_on_build_progress(Arc::new(move |project_id, progress| {
                if !windows.is_main_destroyed() {
                    windows.build_progress(project_id, progress);
                }
            }));
        Self(parts)
    }

    /// `IPC.SEARCH_EVERYTHING`
    ///
    /// # Errors
    /// When the projects, or the tasks or backlog of one, cannot be read.
    pub async fn everything(
        &self,
        request: &SearchRequest,
    ) -> Result<Vec<SearchHit>, SearchMessageError> {
        let parts = &self.0;
        if js::trim(&request.query).is_empty() {
            return Ok(Vec::new());
        }
        let all_projects = parts
            .projects
            .list()
            .map_err(SearchMessageError::Projects)?;
        let is_everywhere = request.scope == SearchRequestScope::All;
        let mut projects = all_projects.clone();
        projects.retain(|project| is_everywhere || project.id == request.current_project_id);
        if projects.is_empty() {
            return Ok(Vec::new());
        }
        let config = parts.settings.app().knowledge_graph;
        let is_indexing = config.is_none_or(|config| config.indexing_enabled != Some(false));
        let by_meaning = request.mode == Some(SearchRequestMode::Smart);
        let embedder = by_meaning.then(|| parts.index.embedder()).flatten();
        let input = SearchEverythingInput {
            query: request.query.clone(),
            projects,
            include_project_hits: is_everywhere,
            projects_for_project_hits: Some(all_projects),
            conversation_search: is_indexing.then(|| ConversationSearch {
                search: conversation_search(parts.queries.clone(), embedder),
                embed_wait_ms: None,
                task_id: None,
            }),
        };
        Ok(parts.everything.search(input).await?)
    }

    /// `IPC.KNOWLEDGE_GRAPH_STATUS`
    pub async fn status(&self) -> KnowledgeGraphStatus {
        self.0.index.status().await
    }

    /// `IPC.KNOWLEDGE_GRAPH_PREWARM`: the Knowledge Graph opened, so a question may follow.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn prewarm(
        &self,
        chat: Option<KnowledgeGraphAnswerPrewarm>,
    ) -> Result<(), SearchMessageError> {
        let parts = &self.0;
        parts.index.prewarm_embed_worker();
        let Some(KnowledgeGraphAnswerPrewarm {
            chat_id,
            project_id,
        }) = chat
        else {
            return Ok(());
        };
        if !is_caller_segment(&chat_id) {
            return Ok(());
        }
        let Some(home_project_id) = self.known_project(project_id)? else {
            return Ok(());
        };
        // It counts the ends of the chat now: one that ends while its agent is looked for gets no session.
        let chat = Chat::new(&parts.sessions, chat_id);
        let answerers = parts.answerers.clone();
        let resolved = answerers.resolve(&home_project_id, &chat.id);
        parts.background.spawn(Box::pin(async move {
            match resolved.await {
                Ok(Ok(run)) => {
                    chat.take_session(&*answerers, &run);
                }
                Ok(Err(_)) => {}
                Err(error) => tracing::warn!("[knowledge-graph] answer prewarm failed: {error}"),
            }
        }));
        Ok(())
    }

    /// `IPC.KNOWLEDGE_GRAPH_END_CHAT`
    pub fn end_chat(&self, chat_id: &str) {
        if is_caller_segment(chat_id) {
            self.0.sessions.end(chat_id);
            self.0.answerers.stop_runs_of(chat_id);
        }
    }

    /// `IPC.KNOWLEDGE_GRAPH_REBUILD_PLAN`
    ///
    /// # Errors
    /// When the projects cannot be read or the worker does not answer.
    pub async fn rebuild_plan(&self) -> Result<KnowledgeGraphRebuildPlan, SearchMessageError> {
        Ok(self.0.index.rebuild_plan().await?)
    }

    /// `IPC.KNOWLEDGE_GRAPH_REBUILD_INDEX`
    ///
    /// # Errors
    /// When the projects cannot be read or the worker does not empty the index.
    pub async fn rebuild_index(&self) -> Result<KnowledgeGraphRebuildPlan, SearchMessageError> {
        Ok(self.0.index.rebuild_everything().await?)
    }

    /// `IPC.KNOWLEDGE_GRAPH_TASK_SUMMARY`
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub async fn task_summary(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<String>, SearchMessageError> {
        if !self.is_listed(project_id)? {
            return Ok(None);
        }
        Ok(self.0.index.task_summary(project_id, task_id).await)
    }

    /// `IPC.KNOWLEDGE_GRAPH_SNAPSHOT`: the map of a project, or of the open one.
    ///
    /// # Errors
    /// When the projects cannot be read or the worker does not answer.
    pub async fn snapshot(
        &self,
        project_id: Option<String>,
        known_projection_key: Option<&str>,
    ) -> Result<Option<KnowledgeGraphSnapshotWire>, SearchMessageError> {
        let Some(project_id) = self.known_project(project_id)? else {
            return Ok(None);
        };
        let model = self.model();
        let graph = &self.0.graph;
        let wire = graph.snapshot_wire(&project_id, model.model_tag, known_projection_key);
        Ok(Some(wire.await?))
    }

    /// `IPC.KNOWLEDGE_GRAPH_REFRESH`: builds the map again in the background. Answers how far a first build is.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub async fn refresh(
        &self,
        project_id: Option<String>,
    ) -> Result<Option<KnowledgeGraphBuildProgress>, SearchMessageError> {
        let Some(project_id) = self.known_project(project_id)? else {
            return Ok(None);
        };
        let model = self.model();
        let refreshed =
            self.0
                .graph
                .mark_dirty(&project_id, model.model_tag, model.dimensions.into());
        Ok(refreshed.await)
    }

    /// `IPC.KNOWLEDGE_GRAPH_PROJECTS`: every project, and what its index holds. One that cannot be read counts as
    /// empty.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub async fn projects(&self) -> Result<Vec<KnowledgeGraphProjectSummary>, SearchMessageError> {
        let parts = &self.0;
        let projects = parts
            .projects
            .list()
            .map_err(SearchMessageError::Projects)?;
        let request = SummarizeProjects {
            project_ids: projects.iter().map(|project| project.id.clone()).collect(),
        };
        let summaries = call(&*parts.calls, &request, CallTimeout::Interactive).await;
        let mut summaries = summaries
            .unwrap_or_else(|error| {
                let tags = [("area", "search"), ("step", "project_summaries_read")];
                (parts.report)(&caught_call(&error), &tags);
                Vec::new()
            })
            .into_iter();
        let zone = TimeZone::system();
        let listed = projects.into_iter().map(|Project { id, name, .. }| {
            let Some(summary) = summaries.next().flatten() else {
                return KnowledgeGraphProjectSummary {
                    id,
                    name,
                    conversations: 0.into(),
                    task_records: 0.into(),
                    last_activity_ms: None,
                };
            };
            let last_indexed_at = summary.last_indexed_at.as_deref();
            KnowledgeGraphProjectSummary {
                id,
                name,
                conversations: summary.conversations,
                task_records: summary.task_records,
                last_activity_ms: last_indexed_at
                    .and_then(|text| js::parse_date(text, &zone))
                    .map(Into::into),
            }
        });
        Ok(listed.collect())
    }

    fn is_listed(&self, project_id: &str) -> Result<bool, SearchMessageError> {
        let projects = self
            .0
            .projects
            .list()
            .map_err(SearchMessageError::Projects)?;
        Ok(projects.iter().any(|project| project.id == project_id))
    }

    /// This project, or the open one. None when there is none or it was deleted: a window can still show it.
    fn known_project(
        &self,
        project_id: Option<String>,
    ) -> Result<Option<String>, SearchMessageError> {
        let project_id = project_id.or_else(|| self.0.projects.open_project_id());
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        Ok(self.is_listed(&project_id)?.then_some(project_id))
    }

    /// The embedding model that is chosen.
    fn model(&self) -> &'static EmbeddingModelDef {
        let config = self.0.settings.app().knowledge_graph;
        resolve_embedding_model(config.and_then(|config| config.local_model).as_deref())
    }
}
