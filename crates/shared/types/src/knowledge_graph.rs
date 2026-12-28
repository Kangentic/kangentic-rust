//! The Knowledge Graph.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{Is, Number};

string_enum! {
    /// Runtime state of the semantic (embedding) layer, for the Knowledge Graph settings tab.
    pub enum KnowledgeGraphSemanticState {
        Disabled = "disabled",
        Downloading = "downloading",
        Lexical = "lexical",
        Hybrid = "hybrid",
        Error = "error",
    }
}

string_enum! {
    /// Download/availability state of the selected embedding model.
    pub enum KnowledgeGraphModelState {
        Absent = "absent",
        Downloading = "downloading",
        Ready = "ready",
        Error = "error",
    }
}

/// The selected embedding model's identity + download state, for the Knowledge Graph card's Local
/// model row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphModelStatus {
    pub id: String,
    pub display_name: String,
    pub tier: EmbeddingTier,
    pub approx_size_mb: Number,
    pub dimensions: Number,
    pub state: KnowledgeGraphModelState,
    /// 0..1 while `state === 'downloading'`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Number>,
}

string_enum! {
    /// Where the embedding model runs.
    pub enum KnowledgeGraphAcceleration {
        Auto = "auto",
        Gpu = "gpu",
        Cpu = "cpu",
    }
}

string_enum! {
    pub enum KnowledgeGraphNodeOutcome {
        Done = "done",
        Active = "active",
    }
}

/// One node in the Knowledge Graph: a document in whatever corpus it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphNode {
    /// `${corpus}::${docId}`.
    pub doc_key: String,
    /// Unit-box coordinates, 0..1.
    pub x: Number,
    pub y: Number,
    pub z: Number,
    pub chunk_count: Number,
    /// Human-readable name, normally the owning task's title.
    #[serde(deserialize_with = "required")]
    pub title: Option<String>,
    /// The Kangentic session, so a click can open the real transcript.
    #[serde(deserialize_with = "required")]
    pub session_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub task_id: Option<String>,
    /// The owning task's board ticket, the `#N` a card prints.
    #[serde(deserialize_with = "required")]
    pub display_id: Option<Number>,
    /// Agent that produced it, as a DISPLAY name resolved from the adapter registry ("Claude
    /// Code"), never the raw `session_type` ("claude_agent").
    #[serde(deserialize_with = "required")]
    pub agent: Option<String>,
    /// Model the session actually ran at, preferring the applied value over the configured one so a
    /// mid-session `/model` change is reflected.
    #[serde(deserialize_with = "required")]
    pub model: Option<String>,
    /// Reasoning effort the session actually ran at, when the agent reports one.
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
    /// Wall time the session ran for, in ms.
    #[serde(deserialize_with = "required")]
    pub duration_ms: Option<Number>,
    /// What the session cost, in USD.
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
    /// Input plus output tokens.
    #[serde(deserialize_with = "required")]
    pub tokens: Option<Number>,
    /// Epoch ms of the last indexed turn, for recency colouring.
    #[serde(deserialize_with = "required")]
    pub last_activity_ms: Option<Number>,
    /// Where the owning task ended up: `'done'` (in a Done lane, or archived, which only a move
    /// into Done does), `'active'` (still open on the board), or null for a conversation with no
    /// task.
    #[serde(deserialize_with = "required")]
    pub outcome: Option<KnowledgeGraphNodeOutcome>,
    /// Which labelled region this node sits in, at each granularity.
    pub clusters: IndexMap<KnowledgeGraphGranularity, Number>,
}

string_enum! {
    /// How finely the map is cut into regions.
    pub enum KnowledgeGraphGranularity {
        Coarse = "coarse",
        Balanced = "balanced",
        Fine = "fine",
    }
}

/// One complete carve-up of the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGraphClustering {
    pub granularity: KnowledgeGraphGranularity,
    pub regions: Vec<KnowledgeGraphCluster>,
}

/// A named region of the map, derived from the layout and labelled from the terms most
/// over-represented in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGraphCluster {
    pub id: Number,
    pub label: String,
    /// Centroid of this cluster's members, where its label is anchored.
    pub x: Number,
    pub y: Number,
    pub z: Number,
    pub size: Number,
}

/// A similarity edge between two node indices.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGraphEdge {
    pub source: Number,
    pub target: Number,
    pub similarity: Number,
}

string_enum! {
    pub enum KnowledgeGraphCoverageBucketTone {
        Ok = "ok",
        Neutral = "neutral",
        Problem = "problem",
    }
}

/// A coverage bucket.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGraphCoverageBucket {
    pub documents: Number,
    pub chunks: Number,
    pub tone: KnowledgeGraphCoverageBucketTone,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphCoverageSummary {
    pub indexed: KnowledgeGraphCoverageBucket,
    pub source_missing_but_searchable: KnowledgeGraphCoverageBucket,
    pub empty: KnowledgeGraphCoverageBucket,
    pub failed: KnowledgeGraphCoverageBucket,
    pub not_yet_indexed: KnowledgeGraphCoverageBucket,
    pub total_documents_with_chunks: Number,
    pub total_chunks: Number,
    pub total_embedded_chunks: Number,
    pub embedded_fraction: Number,
    pub known_document_ids_matched: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGraphProjectionNodeNeighborItem {
    pub index: Number,
    pub similarity: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphProjection {
    pub nodes: Vec<KnowledgeGraphNode>,
    /// Every granularity, computed together.
    pub clusterings: Vec<KnowledgeGraphClustering>,
    pub edges: Vec<KnowledgeGraphEdge>,
    /// Each node's genuinely nearest conversations, most similar first, computed in FULL embedding
    /// dimensionality.
    pub node_neighbors: Vec<Vec<KnowledgeGraphProjectionNodeNeighborItem>>,
    pub signature: String,
    pub model_tag: String,
    /// Width of the EMBEDDINGS this was projected from (384 / 768 / 1024).
    pub dimensions: Number,
    /// Bytes the conversations occupy: chunk text plus vectors.
    pub storage_bytes: Number,
    pub built_at: String,
}

string_enum! {
    /// A corpus of the memory index, as the Index panel lists it.
    pub enum KnowledgeGraphIndexCorpus {
        Conversation = "conversation",
        Task = "task",
        Change = "change",
        Commit = "commit",
        Code = "code",
        CommandTerminal = "command_terminal",
    }
}

/// What one corpus holds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphIndexCorpusSummary {
    pub corpus: KnowledgeGraphIndexCorpus,
    /// Conversations, task records, sessions with changes, commits on the default branch, or source
    /// files: the corpus's documents.
    pub documents: Number,
    pub chunks: Number,
    /// Chunks with a vector; `chunks` minus these are still to be embedded.
    pub embedded_chunks: Number,
    /// False for a corpus kept as text only (session changes, commits), which is never embedded and
    /// so has no embedded share to show.
    pub embeds: bool,
}

/// What the index holds, every corpus, and its task summaries: one project's, or several summed
/// (`sumIndexCounts` in `shared/retrieval/index-summary.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGraphIndexCounts {
    /// One entry per corpus the store knows, in `INDEX_CORPORA` order, present with zeros when
    /// nothing of it is indexed yet.
    pub corpora: Vec<KnowledgeGraphIndexCorpusSummary>,
    /// One project's task summaries, or every summed project's.
    pub summaries: KnowledgeGraphSummaryCounts,
}

/// Everything the index holds, every corpus, for the Index panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphIndexSummary {
    /// One entry per corpus the store knows, in `INDEX_CORPORA` order, present with zeros when
    /// nothing of it is indexed yet.
    pub corpora: Vec<KnowledgeGraphIndexCorpusSummary>,
    /// One project's task summaries, or every summed project's.
    pub summaries: KnowledgeGraphSummaryCounts,
    /// Bytes every corpus occupies: text plus vectors.
    pub storage_bytes: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphRelatedTaskPassage {
    pub session_id: String,
    #[serde(deserialize_with = "required")]
    pub turn_uuid: Option<String>,
}

/// One task a Knowledge Graph question is about, as the map and the chat see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphRelatedTask {
    /// The task id, or `conversation:<docKey>` for a conversation with no task.
    pub key: String,
    #[serde(deserialize_with = "required")]
    pub task_id: Option<String>,
    /// The board ticket, `#561`.
    #[serde(deserialize_with = "required")]
    pub display_id: Option<Number>,
    pub title: String,
    /// 0 to 1: this task's match relative to the question's best.
    pub strength: Number,
    /// The task's conversations inside the map's filters, so the map can light them and a row can
    /// open one.
    pub doc_keys: Vec<String>,
    /// Where a source row opens: the conversation and turn of the passage that matched best, or
    /// null when no passage did (then the newest conversation).
    #[serde(deserialize_with = "required")]
    pub passage: Option<KnowledgeGraphRelatedTaskPassage>,
    /// The project the task belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    /// The ref the answer uses for this task, exactly as written: `#561`, or `mobile#88` for a task
    /// outside the open project in a question asked across projects, since ticket numbers repeat
    /// between projects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#ref: Option<String>,
}

/// One earlier turn of a Knowledge Graph chat, as a follow-up carries it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphAnswerHistoryTurn {
    pub question: String,
    pub answer: String,
    /// Keys of the tasks that turn was about, so "of those" has a referent.
    pub task_keys: Vec<String>,
}

/// What a question carries besides its text.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphAnswerContext {
    /// The chat this question belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    /// Earlier turns of the chat, oldest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<KnowledgeGraphAnswerHistoryTurn>>,
    /// The conversations inside the map's filters, or null when nothing is filtered.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub scope_doc_keys: Option<Option<Vec<String>>>,
    /// The projects a question is asked across, when the map shows more than one (or one that is
    /// not the open project).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_ids: Option<Vec<String>>,
}

/// The chat a Knowledge Graph prewarm starts the answering agent for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphAnswerPrewarm {
    /// The chat the warm session belongs to; the next question carries the same id.
    pub chat_id: String,
    /// The project the graph opened on, or null for the open project.
    #[serde(deserialize_with = "required")]
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum KnowledgeGraphAnswerResult {
    Ok {
        ok: Is<true>,
        /// The agent's prose, with its protocol line removed.
        answer: String,
        /// The tasks the answer is about, in the order to show them: the ones its prose names
        /// first, in the order named, then the rest of its selection.
        rows: Vec<KnowledgeGraphRelatedTask>,
        /// What the local search found, strongest first: the set the map lights.
        related: Vec<KnowledgeGraphRelatedTask>,
        /// How many of `related` the agent was handed ("Reading 14 related tasks").
        handed_count: Number,
        /// What this question cost to ask, in prompt tokens, estimated with the same function the
        /// chunker sizes text with.
        prompt_tokens: Number,
        /// Which agent produced it, so the surface can say whose answer this is.
        agent_name: String,
    },
    Failed {
        ok: Is<false>,
        reason: String,
        /// Set when the question could not run because the answering agent or its model has not
        /// been chosen yet.
        #[serde(skip_serializing_if = "Option::is_none")]
        setup: Option<AnswerSetupGap>,
    },
}

string_enum! {
    /// What is still missing before the Knowledge Graph can answer.
    pub enum AnswerSetupGap {
        Agent = "agent",
        Model = "model",
    }
}

/// One step of an answer in flight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum KnowledgeGraphAnswerStreamEvent {
    Set {
        related: Vec<KnowledgeGraphRelatedTask>,
        handed_count: Number,
    },
    Search {
        query: String,
        doc_keys: Vec<String>,
    },
    Text {
        text: String,
    },
    Tool {
        name: String,
    },
    Done,
}

/// A stream event as pushed, tagged with the question it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum KnowledgeGraphAnswerStreamPush {
    Set {
        related: Vec<KnowledgeGraphRelatedTask>,
        handed_count: Number,
        request_id: String,
    },
    Search {
        query: String,
        doc_keys: Vec<String>,
        request_id: String,
    },
    Text {
        text: String,
        request_id: String,
    },
    Tool {
        name: String,
        request_id: String,
    },
    Done {
        request_id: String,
    },
}

/// One project as the Knowledge Graph's Projects picker lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphProjectSummary {
    pub id: String,
    pub name: String,
    /// Indexed conversations, which is what its map draws. 0 means there is nothing to draw, and
    /// the picker lists it as not indexed.
    pub conversations: Number,
    /// Indexed task records (tasks and backlog items), searched but never drawn.
    pub task_records: Number,
    /// When its index last took in a conversation, epoch ms, so the picker can list projects by
    /// recent work.
    #[serde(deserialize_with = "required")]
    pub last_activity_ms: Option<Number>,
}

string_enum! {
    pub enum KnowledgeGraphBuildProgressStage {
        Reading = "reading",
        Placing = "placing",
        Naming = "naming",
    }
}

/// How far a project's first map has got, for the building card's progress row.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGraphBuildProgress {
    /// Identifies the pass, unique across retrieval worker restarts, so a reader holding an older
    /// pass's figure takes the newer pass's even when lower.
    pub pass: Number,
    pub stage: KnowledgeGraphBuildProgressStage,
    /// 0 to 99: it never reads 100 while work remains.
    pub percent: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphSnapshot {
    pub project_id: String,
    /// Null until the first projection pass completes.
    #[serde(deserialize_with = "required")]
    pub projection: Option<KnowledgeGraphProjection>,
    pub coverage: KnowledgeGraphCoverageSummary,
    /// Every corpus the index holds, for the Index panel.
    pub index: KnowledgeGraphIndexSummary,
    /// A projection pass is running for this project: the first build, or a refresh while the old
    /// map stays on screen.
    pub building: bool,
    /// The first build's progress while it runs; null otherwise, a refresh included.
    #[serde(deserialize_with = "required")]
    pub build_progress: Option<KnowledgeGraphBuildProgress>,
    /// Stale projections are still served: a slightly old map beats a blank one.
    pub stale: bool,
    pub semantic_available: bool,
    /// Identifies `projection` (its signature and the region names laid over it); null with no map.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub projection_key: Option<Option<String>>,
}

/// A snapshot as `graphSnapshot` returns it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphSnapshotWire {
    pub project_id: String,
    pub coverage: KnowledgeGraphCoverageSummary,
    /// Every corpus the index holds, for the Index panel.
    pub index: KnowledgeGraphIndexSummary,
    /// A projection pass is running for this project: the first build, or a refresh while the old
    /// map stays on screen.
    pub building: bool,
    /// The first build's progress while it runs; null otherwise, a refresh included.
    #[serde(deserialize_with = "required")]
    pub build_progress: Option<KnowledgeGraphBuildProgress>,
    /// Stale projections are still served: a slightly old map beats a blank one.
    pub stale: bool,
    pub semantic_available: bool,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub projection: Option<Option<KnowledgeGraphProjection>>,
    /// Identifies `projection` (its signature and the region names laid over it); null with no map.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub projection_key: Option<Option<String>>,
    /// The map as JSON, when the reader's key did not match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection_json: Option<String>,
    /// The reader's key still matches: keep the map it holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection_unchanged: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphStatus {
    pub indexing_enabled: bool,
    pub semantic: KnowledgeGraphSemanticState,
    /// Human-readable execution backend the embed worker actually initialized on (e.g. "DirectML
    /// (GPU)", "WebGPU (GPU)", "CPU"), for the settings model card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_backend: Option<String>,
    /// 0..1 while `semantic === 'downloading'`, else undefined.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_progress: Option<Number>,
    /// When `semantic === 'lexical'`, the reason sqlite-vec failed to load (so the Knowledge Graph
    /// tab can explain the degrade), or undefined if it simply is not loaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vec_error: Option<String>,
    /// When `semantic === 'error'` because the embedding worker crashed past its restart cap: how
    /// it stopped (`exited with code <n>` or `failed to start`) plus the first error line of its
    /// stderr (home directory redacted), so the Knowledge Graph tab can say why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_error: Option<String>,
    /// True, alongside `semantic === 'error'` and `workerError`, when the embedding worker could
    /// not load its native runtime (`ERR_DLOPEN_FAILED`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_load_failed: Option<bool>,
    /// The selected model + its download state (present once semantic is on).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<KnowledgeGraphModelStatus>,
    /// Task summaries summed over every indexed project, for their line in the Index card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summaries: Option<KnowledgeGraphSummaryStatus>,
    /// Source code summed over every indexed project, for its line in the Index card; the open
    /// project's branch size while none holds code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<KnowledgeGraphCodeStatus>,
    /// The always-indexed sources summed over every indexed project, for their lines in the Index
    /// card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<KnowledgeGraphSourcesStatus>,
}

/// What a Rebuild spends: the task summaries it rewrites, in every project.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphRebuildPlan {
    pub summaries_to_rewrite: Number,
}

/// The sources the index always holds: conversations and task records (searched by meaning too
/// while semantic search is on) and commits (by keyword only).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGraphSourcesStatus {
    pub conversations: KnowledgeGraphSourceStatus,
    pub tasks: KnowledgeGraphSourceStatus,
    pub commits: KnowledgeGraphSourceStatus,
}

/// One always-indexed source, as its Index card line reads it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphSourceStatus {
    /// Documents held: conversations, tasks, commits.
    pub count: Number,
    /// Share of its passages with a vector, 0..100 and rounded down, while some still wait for one.
    #[serde(deserialize_with = "required")]
    pub percent: Option<Number>,
    /// Minutes the waiting passages take at the measured background rate, or null while nothing
    /// waits or before a rate has been measured.
    #[serde(deserialize_with = "required")]
    pub minutes_left: Option<Number>,
}

string_enum! {
    pub enum KnowledgeGraphCodeStatusState {
        Estimate = "estimate",
        Reading = "reading",
        Indexing = "indexing",
        Ready = "ready",
        NothingCommitted = "nothing-committed",
    }
}

/// Source code, as the Index card's Source code line reads it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphCodeStatus {
    pub state: KnowledgeGraphCodeStatusState,
    pub files: Number,
    pub passages: Number,
    /// Passages with their vector: `passages` when ready, 0 in an estimate.
    pub embedded: Number,
    /// Minutes the passages without a vector take at this machine's measured background rate, or
    /// null before a rate has been measured this launch.
    #[serde(deserialize_with = "required")]
    pub minutes_left: Option<Number>,
}

string_enum! {
    pub enum KnowledgeGraphSummaryCountsState {
        Idle = "idle",
        Writing = "writing",
        Retrying = "retrying",
    }
}

/// Task summaries for one project, or for every project summed (`sumSummaryCounts` in
/// `shared/retrieval/index-summary.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphSummaryCounts {
    /// Summaries written, of the finished tasks (in a Done column) that can have one.
    pub written: Number,
    pub finished_tasks: Number,
    /// Summaries marked for rewriting and not rewritten yet.
    pub awaiting_rewrite: Number,
    /// The finished tasks' summaries by what wrote them, most first.
    pub written_with: Vec<SummaryChoiceCount>,
    /// Tasks the agent passed over this run of the app; asked again next launch.
    pub skipped: Number,
    /// What the scheduler is doing: `writing` while a pass runs or is queued, `retrying` while a
    /// failed call waits out its backoff.
    pub state: KnowledgeGraphSummaryCountsState,
    /// How long until a failed call is tried again, as of this read.
    #[serde(deserialize_with = "required")]
    pub retry_in_ms: Option<Number>,
    /// What a summary would be written with now: the Knowledge Graph's agent, its model, and the
    /// recommended effort main resolves for a summary.
    #[serde(deserialize_with = "required")]
    pub choice: Option<SummaryChoice>,
}

/// Task summaries as the Index card's Task summaries line reads them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphSummaryStatus {
    /// Summaries written, of the finished tasks (in a Done column) that can have one.
    pub written: Number,
    pub finished_tasks: Number,
    /// Summaries marked for rewriting and not rewritten yet.
    pub awaiting_rewrite: Number,
    /// The finished tasks' summaries by what wrote them, most first.
    pub written_with: Vec<SummaryChoiceCount>,
    /// Tasks the agent passed over this run of the app; asked again next launch.
    pub skipped: Number,
    /// What the scheduler is doing: `writing` while a pass runs or is queued, `retrying` while a
    /// failed call waits out its backoff.
    pub state: KnowledgeGraphSummaryCountsState,
    /// How long until a failed call is tried again, as of this read.
    #[serde(deserialize_with = "required")]
    pub retry_in_ms: Option<Number>,
    /// What a summary would be written with now: the Knowledge Graph's agent, its model, and the
    /// recommended effort main resolves for a summary.
    #[serde(deserialize_with = "required")]
    pub choice: Option<SummaryChoice>,
    /// Minutes the summaries still to write (and to rewrite) take at the current run's measured
    /// rate, or null before a pass of the run has written any.
    #[serde(deserialize_with = "required")]
    pub minutes_left: Option<Number>,
}

/// What wrote a summary: an adapter name, its model id, and the effort level it ran at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SummaryChoice {
    pub agent: String,
    #[serde(deserialize_with = "required")]
    pub model: Option<String>,
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SummaryChoiceCount {
    pub agent: String,
    #[serde(deserialize_with = "required")]
    pub model: Option<String>,
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
    pub count: Number,
}

string_enum! {
    /// Which local embedding model a setting means: the better one, or the smaller one.
    pub enum EmbeddingTier {
        Best = "best",
        Light = "light",
    }
}
