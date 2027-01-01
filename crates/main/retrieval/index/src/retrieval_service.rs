//! Keeps the index up to date, and says how it is (`retrieval-service.ts`).
//!
//! The app hears here that an agent ended a turn, that a board changed or that a project was opened. The
//! service decides when the search worker reads that, one job after another, and hands what is new to the
//! embedding engine and to the scheduler of the summaries.

mod outside;
mod requests;
mod schedule;
mod status;
mod summaries;
mod sweeps;

use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Duration;

use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_content::retrieval::answer_agent::task_summaries_on;
use kangentic_shared_content::retrieval::embedding_models::{
    EmbeddingModelDef, resolve_embedding_model,
};
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_types::{
    AppConfigKnowledgeGraph, CommandTerminalHistorySearchResult, KnowledgeGraphRebuildPlan,
    KnowledgeGraphStatus, Number, Project, SessionStatus,
};
use tokio::runtime::Handle;

pub use outside::*;
pub use requests::*;

use crate::app::Caught;
use crate::store::connection::lock;
use crate::types::Embedder;
use crate::worker::calls::{CallError, CallTimeout, call};
use crate::worker::retrieval_client::RetrievalEvent;
use schedule::{JobChain, Timer, TimerQueue, Timers};
use status::ModelDownload;
use summaries::{Summaries, Work};

/// An agent flushes its last text after it ended.
pub const FINALIZE_DEBOUNCE: Duration = Duration::from_millis(3_500);
pub const LIVE_INDEX_DEBOUNCE: Duration = Duration::from_millis(1_500);
/// An agent in a Command Terminal can take seconds to exit after its terminal was closed.
pub const COMMAND_TERMINAL_INDEX_DEBOUNCE: Duration = Duration::from_secs(5);
pub const TASK_RECORD_DEBOUNCE: Duration = Duration::from_secs(2);
/// How long after the launch a project's whole branch may be read, which holds the disk for long.
pub const BRANCH_FULL_READ_DELAY: Duration = Duration::from_secs(60);
pub const SUMMARY_PUSH_DEBOUNCE: Duration = Duration::from_millis(250);

/// Why the index cannot be built again.
#[derive(Debug, Clone, thiserror::Error)]
pub enum RebuildError {
    #[error("{}", .0.message)]
    Projects(Caught),
    #[error(transparent)]
    Worker(#[from] CallError),
}

/// Upkeep of a project's storage that runs in the worker. `run` tells it from one that came before.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StorageUpkeep {
    run: u64,
    project_id: String,
    job_id: String,
}

#[derive(Default)]
struct State {
    is_attached: bool,
    disposed: bool,
    active_sweep_project_id: Option<String>,
    active_sweep_job_id: Option<String>,
    last_job: u64,
    storage_upkeep: Option<StorageUpkeep>,
    timers: Timers,
    download: ModelDownload,
    summaries: Summaries,
    /// What the map of each project last read of its summaries.
    shown_summary_activity: HashMap<String, summaries::ActivityKey>,
}

impl State {
    fn next_job(&mut self) -> u64 {
        self.last_job += 1;
        self.last_job
    }
}

/// `parts` without the one that makes the scheduler, which is used up.
struct Parts {
    calls: Arc<dyn crate::worker::calls::RetrievalCalls>,
    events: Arc<dyn crate::worker::retrieval_client::RetrievalEvents>,
    graph: Arc<crate::worker::graph_facade::GraphService>,
    queries: crate::search::retrieval_queries::RetrievalQueries,
    settings: Arc<dyn crate::app::SearchSettings>,
    projects: Arc<dyn crate::app::KnownProjects>,
    sessions: Arc<dyn IndexedSessions>,
    board: Arc<dyn BoardNews>,
    remote_agents: Arc<dyn crate::remote_targets::RemoteExecutionAgents + Send + Sync>,
    embed_engine: Arc<dyn EmbedEngine>,
    embedding_models: Arc<dyn EmbeddingModels>,
    code_status: Arc<dyn CodeStatus>,
    answer_runs: crate::answer::answer_run::AnswerRuns,
    record_call: RecordCall,
    base_branch: FindBaseBranch,
    files: Arc<dyn kangentic_agent_common::files::Files>,
    clock: Arc<dyn kangentic_agent_common::clock::Clock>,
}

/// Its lock is never held while a part of the app is asked, because that part may ask back.
struct Inner {
    parts: Parts,
    summary_scheduler: Arc<dyn SummaryScheduler>,
    reporter: ChokepointReporter,
    runtime: Handle,
    jobs: JobChain,
    timer_queue: TimerQueue,
    /// In milliseconds since 1970.
    branch_full_reads_from: i64,
    state: std::sync::Mutex<State>,
}

impl Inner {
    fn is_disposed(&self) -> bool {
        lock(&self.state).disposed
    }

    fn config(&self) -> Option<AppConfigKnowledgeGraph> {
        self.parts.settings.app().knowledge_graph
    }

    fn is_indexing_enabled(&self) -> bool {
        self.config().and_then(|config| config.indexing_enabled) != Some(false)
    }

    fn is_semantic_enabled(&self) -> bool {
        self.parts.embedding_models.is_supported()
            && self.config().and_then(|config| config.enabled) == Some(true)
    }

    fn selected_model(&self) -> &'static EmbeddingModelDef {
        let config = self.config();
        resolve_embedding_model(
            config
                .as_ref()
                .and_then(|config| config.local_model.as_deref()),
        )
    }

    fn open_project_id(&self) -> Option<String> {
        self.parts.projects.open_project_id()
    }

    fn is_open(&self, project_id: &str) -> bool {
        self.open_project_id().as_deref() == Some(project_id)
    }

    /// None when the app no longer knows the project, or cannot say.
    fn project_path(&self, project_id: &str) -> Option<String> {
        let project = self.parts.projects.get(project_id).ok()??;
        Some(project.path)
    }

    /// A project the app cannot be asked about counts as there.
    fn project_still_exists(&self, project_id: &str) -> bool {
        self.parts
            .projects
            .get(project_id)
            .map_or(true, |project| project.is_some())
    }

    fn registered_projects(&self) -> Vec<Project> {
        self.parts.projects.list().unwrap_or_default()
    }

    fn registered_project_ids(&self) -> Vec<String> {
        self.registered_projects()
            .into_iter()
            .map(|project| project.id)
            .collect()
    }

    fn attach(self: &Arc<Self>) {
        let parts = &self.parts;
        parts.embed_engine.attach();
        let graph = Arc::clone(&parts.graph);
        // The map shows how much has a vector.
        parts
            .embed_engine
            .set_on_records_embedded(Arc::new(move |project_id| graph.notify_changed(project_id)));
        self.tell_the_map();
        {
            let mut state = lock(&self.state);
            if std::mem::replace(&mut state.is_attached, true) {
                return;
            }
        }
        // Once a launch, so that a project nobody opens gets its summaries too.
        self.arm(
            Timer::AskEveryProject,
            "",
            self.until_branch_full_reads(),
            |service| {
                let asking = Arc::clone(service);
                service
                    .runtime
                    .spawn(async move { asking.request_every_project().await });
            },
        );
        let service = Arc::downgrade(self);
        parts.events.listen(Arc::new(move |event| {
            if let (RetrievalEvent::Respawned, Some(service)) = (event, service.upgrade()) {
                service.sweep_open_project_again();
            }
        }));
        let service = Arc::downgrade(self);
        parts.sessions.listen(Arc::new(move |news| {
            if let Some(service) = service.upgrade() {
                service.hear_of_session(news);
            }
        }));
        let service = Arc::downgrade(self);
        parts.board.listen(Arc::new(move |event| {
            if let Some(service) = service.upgrade() {
                service.hear_of_board(event);
            }
        }));
    }

    /// What the map asks of the service.
    fn tell_the_map(self: &Arc<Self>) {
        let graph = &self.parts.graph;
        let service = Arc::downgrade(self);
        graph.set_summary_activity(Arc::new(move |project_id| {
            service.upgrade().map_or(
                kangentic_shared_content::retrieval::index_summary::NO_SUMMARY_ACTIVITY,
                |service| service.show_summary_activity(project_id),
            )
        }));
        let service = Arc::downgrade(self);
        graph.set_on_embeddings_waiting(Arc::new(move |project_id, waiting| {
            if let Some(service) = service.upgrade()
                && service.is_worth_draining(waiting)
            {
                service.parts.embed_engine.mark_dirty(project_id);
            }
        }));
        let service = Arc::downgrade(self);
        graph.set_summary_names_on(Arc::new(move || {
            service
                .upgrade()
                .is_some_and(|service| task_summaries_on(service.config().as_ref()))
        }));
        let service = Arc::downgrade(self);
        graph.set_project_ids(Arc::new(move || {
            service
                .upgrade()
                .map_or_else(Vec::new, |service| service.registered_project_ids())
        }));
    }

    /// The last worker may have gone in the middle of a sweep.
    fn sweep_open_project_again(self: &Arc<Self>) {
        let Some(open) = self.open_project_id().filter(|_| !self.is_disposed()) else {
            return;
        };
        match self.parts.projects.get(&open) {
            Ok(Some(project)) => self.start_for_project(&project),
            Ok(None) => {}
            Err(error) => {
                let message = &error.message;
                tracing::warn!(
                    "[retrieval] could not sweep the open project after a worker restart: {message}"
                );
            }
        }
    }

    fn hear_of_session(self: &Arc<Self>, news: SessionNews<'_>) {
        match news {
            SessionNews::Exited { session_id }
            | SessionNews::Changed {
                session_id,
                status: SessionStatus::Suspended,
            } => {
                self.schedule_finalize_index(session_id);
                self.schedule_archive(session_id, FINALIZE_DEBOUNCE);
            }
            SessionNews::Activity {
                session_id,
                activity,
            } if requires_user_interaction(Some(activity)) => {
                self.schedule_live_index(session_id);
                self.schedule_archive(session_id, LIVE_INDEX_DEBOUNCE);
            }
            SessionNews::Changed { .. } | SessionNews::Activity { .. } => {}
        }
    }

    fn hear_of_board(self: &Arc<Self>, event: &BoardChanged) {
        if !matches!(
            event.change,
            BoardChange::SwimlaneUpdated | BoardChange::CommandTerminalsChanged
        ) {
            self.schedule_task_record_sweep(&event.project_id);
        }
    }
}

/// `retrievalService`. The app has one, and makes it at its launch.
pub struct RetrievalService(Arc<Inner>);

impl RetrievalService {
    /// The jobs and the timers run on `runtime`.
    #[must_use]
    pub fn new(parts: RetrievalServiceParts, runtime: Handle) -> Self {
        let RetrievalServiceParts {
            calls,
            events,
            graph,
            queries,
            settings,
            projects,
            sessions,
            board,
            remote_agents,
            embed_engine,
            embedding_models,
            code_status,
            summary_scheduler,
            answer_runs,
            record_call,
            base_branch,
            files,
            clock,
            reports,
        } = parts;
        let delay = i64::try_from(BRANCH_FULL_READ_DELAY.as_millis()).unwrap_or(i64::MAX);
        let branch_full_reads_from = clock.now_ms().saturating_add(delay);
        let parts = Parts {
            calls,
            events,
            graph,
            queries,
            settings,
            projects,
            sessions,
            board,
            remote_agents,
            embed_engine,
            embedding_models,
            code_status,
            answer_runs,
            record_call,
            base_branch,
            files,
            clock,
        };
        Self(Arc::new_cyclic(|service: &Weak<Inner>| Inner {
            parts,
            summary_scheduler: summary_scheduler(Arc::new(Work(Weak::clone(service)))),
            reporter: ChokepointReporter::new("retrieval_service", reports),
            jobs: JobChain::start(&runtime),
            timer_queue: TimerQueue::start(Weak::clone(service), &runtime),
            runtime,
            branch_full_reads_from,
            state: std::sync::Mutex::default(),
        }))
    }

    /// Listens to the app, and starts the embedding engine. A second call changes nothing.
    pub fn attach(&self) {
        self.0.attach();
    }

    /// Reads what is new in a project that was opened. Nothing is embedded here.
    pub fn start_for_project(&self, project: &Project) {
        self.0.start_for_project(project);
    }

    /// Reads the tasks, the commits and the source code of a project again.
    pub fn refresh_records(&self, project_id: &str) {
        self.0.queue_record_sweeps(project_id);
    }

    /// A Command Terminal conversation ended.
    pub fn schedule_command_terminal_index(&self, project_id: &str, agent_session_id: &str) {
        self.0
            .schedule_command_terminal_index(project_id, agent_session_id);
    }

    pub async fn search_command_terminal_text(
        &self,
        project_id: &str,
        query: &str,
    ) -> CommandTerminalHistorySearchResult {
        if !self.0.is_indexing_enabled() {
            return CommandTerminalHistorySearchResult {
                indexing_off: true,
                hits: Vec::new(),
            };
        }
        let queries = &self.0.parts.queries;
        CommandTerminalHistorySearchResult {
            indexing_off: false,
            hits: queries
                .search_command_terminal_conversations(project_id, query)
                .await,
        }
    }

    /// None while the search by meaning is off.
    #[must_use]
    pub fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        self.0.parts.embed_engine.embedder()
    }

    /// The settings of the Knowledge Graph changed, or another project is open.
    pub fn reconcile_embed_worker(&self) {
        self.0.reconcile_embed_worker();
    }

    /// Starts the embedding worker ahead of a question.
    pub fn prewarm_embed_worker(&self) {
        if !self.0.is_disposed() {
            self.0.parts.embed_engine.prewarm();
        }
    }

    /// What a rebuild would spend.
    ///
    /// # Errors
    /// When the projects cannot be read or the worker does not answer.
    pub async fn rebuild_plan(&self) -> Result<KnowledgeGraphRebuildPlan, RebuildError> {
        self.0.rebuild_plan().await
    }

    /// Empties the index of every project and fills it again.
    ///
    /// # Errors
    /// When the projects cannot be read or the worker does not empty it.
    pub async fn rebuild_everything(&self) -> Result<KnowledgeGraphRebuildPlan, RebuildError> {
        self.0.rebuild_everything().await
    }

    /// The summary of a task. None while summaries are off.
    pub async fn task_summary(&self, project_id: &str, task_id: &str) -> Option<String> {
        if !task_summaries_on(self.0.config().as_ref()) {
            return None;
        }
        let request = ReadTaskSummary {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
        };
        call(&*self.0.parts.calls, &request, CallTimeout::Interactive)
            .await
            .ok()
            .flatten()
    }

    pub async fn status(&self) -> KnowledgeGraphStatus {
        self.0.status().await
    }

    /// Stops the work for a project that is closed or deleted, or for any project.
    pub fn stop(&self, project_id: Option<&str>) {
        self.0.stop(project_id);
    }

    /// The app ends.
    pub fn dispose(&self) {
        {
            let mut state = lock(&self.0.state);
            state.disposed = true;
            state.active_sweep_project_id = None;
            state.timers.clear();
        }
        self.0.summary_scheduler.dispose();
        self.0.parts.embed_engine.dispose();
    }
}

const NOTHING_TO_REWRITE: KnowledgeGraphRebuildPlan = KnowledgeGraphRebuildPlan {
    summaries_to_rewrite: Number::ZERO,
};

impl Inner {
    fn stop(&self, project_id: Option<&str>) {
        self.cancel_storage_upkeep(project_id);
        let stopped = {
            let mut state = lock(&self.state);
            if project_id.is_some() && project_id != state.active_sweep_project_id.as_deref() {
                return;
            }
            state.active_sweep_project_id = None;
            state.active_sweep_job_id.take()
        };
        self.cancel_job(stopped);
    }

    async fn rebuild_plan(&self) -> Result<KnowledgeGraphRebuildPlan, RebuildError> {
        let Some(choice) = self.resolve_rewrite_choice().await? else {
            return Ok(NOTHING_TO_REWRITE);
        };
        let request = PlanRebuild {
            project_ids: self.every_project_id()?,
            choice,
        };
        Ok(call(&*self.parts.calls, &request, CallTimeout::Interactive).await?)
    }

    fn every_project_id(&self) -> Result<Vec<String>, RebuildError> {
        let projects = self.parts.projects.list().map_err(RebuildError::Projects)?;
        Ok(projects.into_iter().map(|project| project.id).collect())
    }

    async fn rebuild_everything(
        self: &Arc<Self>,
    ) -> Result<KnowledgeGraphRebuildPlan, RebuildError> {
        if self.is_disposed() {
            return Ok(NOTHING_TO_REWRITE);
        }
        let choice = self.resolve_rewrite_choice().await?;
        let project_ids = self.every_project_id()?;
        let project_count = project_ids.len();
        self.cancel_active_sweep();
        let calls = Arc::clone(&self.parts.calls);
        let rebuilt = self
            .on_chain(async move {
                let request = RebuildIndex {
                    project_ids,
                    choice,
                };
                call(&*calls, &request, CallTimeout::Never).await
            })
            .await?;
        for project_id in &rebuilt.reset {
            self.summary_scheduler.invalidate(project_id);
        }
        let summaries_to_rewrite = rebuilt.summaries_to_rewrite;
        tracing::info!(
            "[retrieval] rebuild projects={project_count} summaries marked for rewrite={summaries_to_rewrite}"
        );
        if let Some(open) = self.open_project_id() {
            let project = self
                .parts
                .projects
                .get(&open)
                .map_err(RebuildError::Projects)?;
            if let Some(project) = project {
                self.stop(Some(&project.id));
                self.start_for_project(&project);
                self.summary_scheduler.request(&project.id);
            }
        }
        Ok(KnowledgeGraphRebuildPlan {
            summaries_to_rewrite,
        })
    }
}
