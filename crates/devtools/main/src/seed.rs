//! Fills a preview with something to look at, behind the buttons of the test harness.
//!
//! Each button's message is one function of [`Seeds`]. What a seed writes to the search index goes to the
//! worker that owns it, through [`SeedIndex`]. The artifacts have [`artifacts::ArtifactSeeds`], because they
//! are built from other parts.

pub mod artifacts;
mod git_changes;
mod knowledge_graph;
mod knowledge_graph_demo;
mod knowledge_graph_real;
mod large_conversation;
mod usage_data;
mod vectors;

use std::io;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use jiff::tz::TimeZone;
use kangentic_agent_common::utility_process::off_main_exec::ExecError;
use kangentic_artifacts::error::ArtifactError;
use kangentic_config::databases::OpenError;
use kangentic_db_repositories::{
    RepositoryError, SessionInput, SwimlaneRepository, TaskRepository,
};
use kangentic_diagnostics::append_queue::AppendFiles;
use kangentic_retrieval_index::types::ChunkInput;
use kangentic_run_guard::RunRefused;
use kangentic_shared_types::{
    Number, OrUnknown, SessionRecordStatus, Swimlane, SwimlaneRole, Task, TranscriptTurnUsage,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::iso_string;
use crate::preview::clones::PreviewClones;
use crate::scroll_latency::HostError;
use large_conversation::CurrentSeed;

/// Why nothing, or not everything, was seeded.
#[derive(Debug, thiserror::Error)]
pub enum SeedError {
    /// What the original throws, in its words.
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Folder(#[from] RunRefused),
    #[error(transparent)]
    Database(#[from] OpenError),
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Git(#[from] ExecError),
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
    #[error(transparent)]
    Index(#[from] HostError),
    #[error(transparent)]
    Time(#[from] jiff::Error),
    #[error(transparent)]
    Input(#[from] serde_json::Error),
}

fn refused(text: impl Into<String>) -> SeedError {
    SeedError::Refused(text.into())
}

/// The project on screen: `currentProjectId` and `currentProjectPath` of the original's context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentProject {
    pub id: String,
    pub path: String,
}

/// What a seed asks of the running app.
pub trait SeedApp: Send + Sync {
    fn current_project(&self) -> Option<CurrentProject>;

    /// `config.knowledgeGraph.localModel`
    fn embedding_model(&self) -> Option<String>;

    /// `agentRegistry.get(agent)?.sessionType`, and `None` for an agent there is no adapter for.
    fn session_type(&self, agent: &str) -> Option<String>;

    /// `mcpServerHandle.token`, and `None` while the MCP server is off.
    fn mcp_token(&self) -> Option<String>;

    /// `mcpServerHandle.urlForProject(projectId)`, and `None` while the MCP server is off.
    fn mcp_url(&self, project_id: &str) -> Option<String>;
}

/// A conversation to put in the index: `SeedDocument`, whose status is always `ok`.
#[derive(Debug, Clone, PartialEq)]
pub struct SeedDocument {
    pub corpus: &'static str,
    /// The agent's own id of the conversation, which is also the document's.
    pub agent_session_id: String,
    pub session_id: String,
    pub task_id: String,
    pub meta_json: String,
    pub chunks: Vec<ChunkInput>,
    /// One for each chunk. A chunk without one waits for the embedding.
    pub vectors: Vec<Option<Vec<f32>>>,
}

/// `dev.writeDocuments`
#[derive(Debug, Clone, PartialEq)]
pub struct WriteDocuments {
    pub project_id: String,
    pub dimensions: usize,
    pub model_tag: String,
    pub documents: Vec<SeedDocument>,
}

/// A conversation to copy, and what it belongs to here: `MirrorDocument`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorDocument {
    pub doc_id: String,
    pub preview_session_id: String,
    pub preview_task_id: String,
    /// How many of its newest chunks to copy without their vectors.
    pub pending: usize,
}

/// `dev.mirrorIndex`
#[derive(Debug, Clone, PartialEq)]
pub struct MirrorIndex {
    pub project_id: String,
    pub source_database: String,
    pub source_name: String,
    pub dimensions: Number,
    pub model_tag: String,
    pub documents: Vec<MirrorDocument>,
}

/// How many chunks went in, and how many of them wait for a vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrittenChunks {
    pub chunks: usize,
    pub pending_chunks: usize,
}

/// A turn of a conversation and its tokens: `TurnUsageInput`.
#[derive(Debug, Clone, PartialEq)]
pub struct SeededTurn {
    pub turn_uuid: String,
    pub ts: i64,
    pub model: Option<&'static str>,
    pub usage: TranscriptTurnUsage,
}

/// The turns of one session for `dev.recordTurns`.
#[derive(Debug, Clone, PartialEq)]
pub struct SeededTurns {
    pub session_id: String,
    pub turns: Vec<SeededTurn>,
    pub indexed_at: String,
}

/// The worker that owns the search index. A call has no time limit, because a seed takes long.
#[async_trait]
pub trait SeedIndex: Send + Sync {
    async fn write_documents(&self, write: WriteDocuments) -> Result<WrittenChunks, HostError>;

    async fn mirror_index(&self, mirror: MirrorIndex) -> Result<WrittenChunks, HostError>;

    /// `dev.recordTurns`
    async fn record_turns(
        &self,
        project_id: &str,
        sessions: Vec<SeededTurns>,
    ) -> Result<(), HostError>;

    /// `dev.buildGraphNow`
    async fn build_graph_now(&self, project_id: &str) -> Result<(), HostError>;

    /// `index.sweep` of the project's own tasks: `{ tasks: true, remoteTargets: [] }`.
    async fn sweep_tasks(&self, project_id: &str) -> Result<(), HostError>;

    /// `dev.purgeCorpora` of the commits.
    async fn purge_commits(&self, project_id: &str) -> Result<(), HostError>;

    /// `embedEngine.markDirty(projectId)`
    fn mark_dirty(&self, project_id: &str);

    /// `retrievalService.refreshRecords(context, projectId)`
    fn refresh_records(&self, project_id: &str);
}

/// `Math.random()`
pub trait Chance: Send + Sync {
    /// From 0 up to 1, and never 1.
    fn next(&self) -> f64;
}

/// The chance of this computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemChance;

impl Chance for SystemChance {
    fn next(&self) -> f64 {
        // The last eight bytes of a version 4 id are random but for the first two bits of them.
        let (_, low) = uuid::Uuid::new_v4().as_u64_pair();
        let bits = u32::try_from(low & u64::from(u32::MAX)).unwrap_or_default();
        f64::from(bits) / (f64::from(u32::MAX) + 1.0)
    }
}

/// The app whose search index a preview can show: the original always takes the one the owner uses.
///
/// The port must not read that one, and [`Seeds::knowledge_graph_from_real_index`] refuses its folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealApp {
    pub data_folder: String,
    /// Where this process runs, which names the project to look for.
    pub working_folder: String,
}

/// What the seeds are built from.
pub struct SeedParts {
    pub clones: PreviewClones,
    pub app: Arc<dyn SeedApp>,
    pub index: Arc<dyn SeedIndex>,
    pub chance: Arc<dyn Chance>,
    pub transcripts: Arc<dyn AppendFiles>,
    /// The folder with the `.claude` a seeded conversation goes in. Not the owner's own.
    pub home: String,
    pub time_zone: TimeZone,
    /// `None` as long as there is nothing the port may copy from.
    pub real_app: Option<RealApp>,
}

/// The seeds of this launch, which count their runs.
pub struct Seeds {
    parts: SeedParts,
    git_runs: AtomicU32,
    usage_runs: AtomicU32,
    conversation: Arc<Mutex<Conversation>>,
}

#[derive(Default)]
struct Conversation {
    runs: u32,
    current: Option<Arc<CurrentSeed>>,
}

impl Seeds {
    #[must_use]
    pub fn new(parts: SeedParts) -> Self {
        Self {
            parts,
            git_runs: AtomicU32::default(),
            usage_runs: AtomicU32::default(),
            conversation: Arc::default(),
        }
    }

    fn now(&self) -> String {
        iso_string(self.parts.clones.parts().clock.now_ms())
    }
}

/// Reads an input of a repository from the fields a caller names. The rest stay missing.
fn input<T: for<'de> Deserialize<'de>>(fields: Value) -> Result<T, SeedError> {
    Ok(serde_json::from_value(fields)?)
}

fn with_role(lanes: &[Swimlane], role: SwimlaneRole) -> Option<&Swimlane> {
    lanes
        .iter()
        .find(|lane| lane.role == Some(OrUnknown::Known(role)))
}

/// The id of the To Do column, or the error that says what it was for.
fn todo_lane(lanes: &SwimlaneRepository<'_>, missing: &str) -> Result<String, SeedError> {
    let lanes = lanes.list()?;
    let lane = with_role(&lanes, SwimlaneRole::Todo).ok_or_else(|| refused(missing))?;
    Ok(lane.id.clone())
}

fn create_task(
    tasks: &TaskRepository<'_>,
    title: &str,
    description: &str,
    lane: &str,
    labels: Option<&[String]>,
) -> Result<Task, SeedError> {
    let fields = json!({
        "title": title, "description": description, "swimlane_id": lane, "labels": labels,
    });
    Ok(tasks.create(input(fields)?)?)
}

/// A session that ran and is over, with nothing kept but what it belongs to.
struct EndedSession<'a> {
    id: String,
    task_id: &'a str,
    session_type: &'a str,
    agent_session_id: Option<&'a str>,
    cwd: &'a str,
    now: &'a str,
}

impl EndedSession<'_> {
    fn input(self) -> SessionInput {
        let now = Some(self.now.to_owned());
        SessionInput {
            id: self.id,
            task_id: self.task_id.to_owned(),
            session_type: self.session_type.to_owned(),
            isolated_swimlane_id: None,
            agent_session_id: self.agent_session_id.map(str::to_owned),
            command: String::new(),
            cwd: self.cwd.to_owned(),
            permission_mode: None,
            prompt: None,
            status: SessionRecordStatus::Exited,
            exit_code: Some(Number::ZERO),
            started_at: self.now.to_owned(),
            suspended_at: now.clone(),
            exited_at: now,
            suspended_by: None,
            cli_target: None,
            start_head_sha: None,
            transcript_path: None,
            account_id: None,
        }
    }
}

/// The value of a list at a number that goes round and round it: `pick(pool, seed)`.
fn pick<T: Copy>(pool: &[T], seed: usize) -> Option<T> {
    pool.get(seed.checked_rem(pool.len())?).copied()
}

/// A whole number that came over a message, and 0 for one that is none.
fn whole(number: Number) -> usize {
    let whole = number.as_i64().unwrap_or_default();
    usize::try_from(whole).unwrap_or_default()
}
