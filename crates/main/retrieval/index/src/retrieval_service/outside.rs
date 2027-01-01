//! What the retrieval service asks of the parts of the app around it.

use std::sync::Arc;

use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_config::outside::Later;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_shared_content::retrieval::embedding_models::EmbeddingModelDef;
use kangentic_shared_types::{
    ActivityState, BackgroundCallJob, KnowledgeGraphCodeStatus, KnowledgeGraphSummaryCountsState,
    Number, SessionStatus,
};

use crate::answer::answer_run::{AnswerRuns, OnUsage};
use crate::app::{Caught, KnownProjects, SearchSettings};
use crate::remote_targets::RemoteExecutionAgents;
use crate::search::retrieval_queries::RetrievalQueries;
use crate::types::Embedder;
use crate::worker::calls::{CallError, RetrievalCalls};
use crate::worker::graph_facade::GraphService;
use crate::worker::retrieval_client::RetrievalEvents;

/// A session, as far as the index needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexedSession {
    pub transient: bool,
    pub workflow_id: Option<String>,
}

/// What happened to a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionNews<'a> {
    Exited {
        session_id: &'a str,
    },
    /// `session-changed`
    Changed {
        session_id: &'a str,
        status: SessionStatus,
    },
    Activity {
        session_id: &'a str,
        activity: ActivityState,
    },
}

pub type SessionListener = Arc<dyn Fn(SessionNews<'_>) + Send + Sync>;

/// The sessions of the app (`SessionManager`).
pub trait IndexedSessions: Send + Sync {
    fn session(&self, session_id: &str) -> Option<IndexedSession>;
    fn project_id_of(&self, session_id: &str) -> Option<String>;
    /// Ends once a session on a server has its last text here. None when there is nothing to wait for.
    fn remote_transcript_settled(&self, session_id: &str) -> Option<Later<()>>;
    fn listen(&self, listener: SessionListener);
}

pub type BoardListener = Arc<dyn Fn(&BoardChanged) + Send + Sync>;

/// The changes of every board (`boardEvents`).
pub trait BoardNews: Send + Sync {
    fn listen(&self, listener: BoardListener);
}

/// What the embedding engine is doing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EmbedEngineState {
    /// What it computes on, such as `dml`.
    pub active_device: Option<String>,
    pub chunks_per_minute: Option<Number>,
    pub worker_crashed: bool,
    pub worker_crash_reason: Option<String>,
    pub worker_load_failed: bool,
}

/// The one place that embeds (`embedEngine`).
pub trait EmbedEngine: Send + Sync {
    /// Starts its loop, unless it runs.
    fn attach(&self);
    fn set_on_records_embedded(&self, listener: Arc<dyn Fn(&str) + Send + Sync>);
    /// Passages of the project may wait for a vector.
    fn mark_dirty(&self, project_id: &str);
    fn embedder(&self) -> Option<Arc<dyn Embedder>>;
    /// The settings or the open project changed.
    fn reconcile(&self);
    /// Starts its worker ahead of a question.
    fn prewarm(&self);
    fn state(&self) -> EmbedEngineState;
    fn dispose(&self);
}

/// How far a download is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

pub type OnDownloadProgress = Arc<dyn Fn(DownloadProgress) + Send + Sync>;

/// The embedding models on this computer (`embedding-model.ts`).
pub trait EmbeddingModels: Send + Sync {
    /// Whether a model runs on this computer at all (`isLocalEmbeddingSupported`).
    fn is_supported(&self) -> bool;
    fn is_present(&self, model: &EmbeddingModelDef) -> bool;
    fn download(
        &self,
        model: &'static EmbeddingModelDef,
        on_progress: OnDownloadProgress,
    ) -> Later<Result<(), Caught>>;
}

/// How much source code a branch has.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchSize {
    pub branch: String,
    pub files: Number,
    pub passages: Number,
}

/// What is known of a branch's size.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum BranchReading {
    /// It is being read, or nobody asked.
    #[default]
    Unread,
    /// Nothing is committed.
    NoCommit,
    Size(BranchSize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CodeStatusInput {
    pub on: bool,
    pub documents: Number,
    pub chunks: Number,
    pub embedded: Number,
    pub branch_size: BranchReading,
    pub chunks_per_minute: Option<Number>,
}

/// The source code of the Index card (`code-status.ts`).
pub trait CodeStatus: Send + Sync {
    /// The last size read (`createBranchSizes().get`). An old one is read again in the background.
    fn branch_size(&self, project_id: &str, project_path: &str, base_branch: &str)
    -> BranchReading;
    /// `codeStatus`
    fn status(&self, input: &CodeStatusInput) -> Option<KnowledgeGraphCodeStatus>;
}

/// Writes the answer to a prompt.
pub type WriteSummaries = Arc<dyn Fn(String) -> Later<Result<String, Caught>> + Send + Sync>;

/// What writes the summaries (`SummaryWriter`).
#[derive(Clone)]
pub struct SummaryWriter {
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub write: WriteSummaries,
}

/// What the scheduler of the summaries asks of the service (`SummarySchedulerDeps`). It must not ask while it
/// is made.
pub trait SummaryWork: Send + Sync {
    fn is_enabled(&self) -> bool;
    /// Names what the summaries of a project are made of. None for a project that is gone.
    fn read_fingerprint(&self, project_id: &str) -> Later<Result<Option<String>, CallError>>;
    /// None when no agent can write.
    fn resolve_writer(&self, project_id: &str) -> Later<Result<Option<SummaryWriter>, Caught>>;
    fn before_pass(&self, project_id: &str) -> Later<Result<(), CallError>>;
    fn on_written(&self, project_id: &str, caught_up: bool);
    fn on_status_changed(&self, project_id: &str);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SummarySchedulerStatus {
    pub state: KnowledgeGraphSummaryCountsState,
    /// In milliseconds since 1970.
    pub retry_at_ms: Option<i64>,
}

/// Decides when summaries are written (`SummaryScheduler`).
pub trait SummaryScheduler: Send + Sync {
    fn request(&self, project_id: &str);
    /// How many tasks the agent passed over.
    fn skipped(&self, project_id: &str) -> usize;
    fn status(&self, project_id: &str) -> SummarySchedulerStatus;
    fn written_per_minute(&self) -> Option<Number>;
    /// Forgets that the project is caught up.
    fn invalidate(&self, project_id: &str);
    /// Does not wait any longer after a failure.
    fn end_backoff(&self, project_id: &str);
    fn dispose(&self);
}

/// `createSummaryScheduler`
pub type CreateSummaryScheduler =
    Box<dyn FnOnce(Arc<dyn SummaryWork>) -> Arc<dyn SummaryScheduler>>;

/// An agent's call the app makes on its own, as the usage statistics keep it.
#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundCall {
    pub project_id: String,
    pub job: BackgroundCallJob,
    pub task_id: Option<String>,
    pub swimlane_id: Option<String>,
    pub agent: String,
    pub requested_model: Option<String>,
    pub effort: Option<String>,
}

pub type RunBackgroundCall = Box<dyn FnOnce(OnUsage) -> Later<Result<String, Caught>> + Send>;

/// Runs a call and records what it cost: `startRecordedCall(backgroundCallSink(context), ...)`.
pub type RecordCall =
    Arc<dyn Fn(BackgroundCall, RunBackgroundCall) -> Later<Result<String, Caught>> + Send + Sync>;

/// The branch the worktrees of the project in a folder start from (`resolveProjectDefaultBaseBranch`).
pub type FindBaseBranch = Arc<dyn Fn(&str) -> Result<String, Caught> + Send + Sync>;

/// The app around the service (`IpcContext`, and the modules the original imports).
pub struct RetrievalServiceParts {
    pub calls: Arc<dyn RetrievalCalls>,
    pub events: Arc<dyn RetrievalEvents>,
    pub graph: Arc<GraphService>,
    pub queries: RetrievalQueries,
    pub settings: Arc<dyn SearchSettings>,
    pub projects: Arc<dyn KnownProjects>,
    pub sessions: Arc<dyn IndexedSessions>,
    pub board: Arc<dyn BoardNews>,
    pub remote_agents: Arc<dyn RemoteExecutionAgents + Send + Sync>,
    pub embed_engine: Arc<dyn EmbedEngine>,
    pub embedding_models: Arc<dyn EmbeddingModels>,
    pub code_status: Arc<dyn CodeStatus>,
    pub summary_scheduler: CreateSummaryScheduler,
    /// Finds the agent that writes the summaries. Its answer directories are where that agent runs.
    pub answer_runs: AnswerRuns,
    pub record_call: RecordCall,
    pub base_branch: FindBaseBranch,
    pub files: Arc<dyn Files>,
    pub clock: Arc<dyn Clock>,
    pub reports: Arc<dyn ErrorReports>,
}
