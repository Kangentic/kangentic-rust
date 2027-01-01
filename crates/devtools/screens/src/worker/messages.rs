//! The requests a seed sends to the search worker, and their answers.

use indexmap::IndexMap;
use kangentic_devtools::seed;
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::types::{ChunkInput, CorpusDocumentRef};
use kangentic_retrieval_index::worker::calls::RetrievalRequest;
use kangentic_shared_types::{Number, TranscriptTurnUsage};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How the index says a document was left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SeedStatus {
    Ok,
    MissingSource,
}

impl SeedStatus {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::MissingSource => "missing-source",
        }
    }
}

/// A conversation to put in the index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedDocument {
    #[serde(rename = "ref")]
    pub reference: CorpusDocumentRef,
    pub chunks: Vec<ChunkInput>,
    /// One for each chunk. A chunk without one waits for the embedding.
    pub vectors: Vec<Option<Vec<f32>>>,
    pub status: SeedStatus,
    pub entry_count: i64,
}

/// `dev.writeDocuments`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteDocuments {
    pub project_id: String,
    pub dimensions: Number,
    pub model_tag: String,
    pub documents: Vec<SeedDocument>,
}

/// How many chunks went in, and how many of them wait for a vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WrittenChunks {
    pub chunks: usize,
    pub pending_chunks: usize,
}

/// A conversation to copy, and what it belongs to here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorDocument {
    pub doc_id: String,
    pub preview_session_id: String,
    pub preview_task_id: String,
    /// How many of its newest chunks to copy without their vectors.
    pub pending: usize,
}

/// `dev.mirrorIndex`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorIndex {
    pub project_id: String,
    pub source_db_path: String,
    pub source_name: String,
    pub dimensions: Number,
    pub model_tag: String,
    pub documents: Vec<MirrorDocument>,
}

/// `dev.buildGraphNow`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildGraphNow {
    pub project_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltGraph {
    pub nodes: usize,
    pub edges: usize,
    pub elapsed_ms: u64,
}

/// `dev.purgeCorpora`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgeCorpora {
    pub project_id: String,
    pub corpora: Vec<IndexCorpus>,
}

/// `dev.syncWork`: what the worker's own thread was held by, by label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SyncWork {}

/// The tokens of one turn of a conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnUsageInput {
    pub turn_uuid: String,
    pub ts: Option<Number>,
    pub model: Option<String>,
    pub usage: TranscriptTurnUsage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawn_depth: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_tool_use_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTurns {
    pub session_id: String,
    pub turns: Vec<TurnUsageInput>,
    pub indexed_at: String,
}

/// `dev.recordTurns`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordTurns {
    pub project_id: String,
    pub sessions: Vec<SessionTurns>,
}

impl RetrievalRequest for WriteDocuments {
    const METHOD: &'static str = "dev.writeDocuments";
    type Answer = WrittenChunks;
}

impl RetrievalRequest for MirrorIndex {
    const METHOD: &'static str = "dev.mirrorIndex";
    type Answer = WrittenChunks;
}

impl RetrievalRequest for BuildGraphNow {
    const METHOD: &'static str = "dev.buildGraphNow";
    type Answer = Option<BuiltGraph>;
}

impl RetrievalRequest for PurgeCorpora {
    const METHOD: &'static str = "dev.purgeCorpora";
    type Answer = ();
}

impl RetrievalRequest for SyncWork {
    const METHOD: &'static str = "dev.syncWork";
    /// `SyncWorkStats` by label, as it came: the inspection server hands it on.
    type Answer = IndexMap<String, Value>;
}

impl RetrievalRequest for RecordTurns {
    const METHOD: &'static str = "dev.recordTurns";
    type Answer = ();
}

impl From<seed::SeedDocument> for SeedDocument {
    fn from(document: seed::SeedDocument) -> Self {
        Self {
            reference: CorpusDocumentRef {
                corpus: document.corpus.to_owned(),
                doc_id: document.agent_session_id.clone(),
                session_id: Some(document.session_id),
                task_id: Some(document.task_id),
                agent_session_id: Some(document.agent_session_id),
                meta_json: Some(document.meta_json),
            },
            entry_count: i64::try_from(document.chunks.len()).unwrap_or(i64::MAX),
            chunks: document.chunks,
            vectors: document.vectors,
            status: SeedStatus::Ok,
        }
    }
}

impl From<seed::WriteDocuments> for WriteDocuments {
    fn from(write: seed::WriteDocuments) -> Self {
        Self {
            project_id: write.project_id,
            dimensions: write.dimensions.into(),
            model_tag: write.model_tag,
            documents: write.documents.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<seed::MirrorIndex> for MirrorIndex {
    fn from(mirror: seed::MirrorIndex) -> Self {
        let document = |document: seed::MirrorDocument| MirrorDocument {
            doc_id: document.doc_id,
            preview_session_id: document.preview_session_id,
            preview_task_id: document.preview_task_id,
            pending: document.pending,
        };
        Self {
            project_id: mirror.project_id,
            source_db_path: mirror.source_database,
            source_name: mirror.source_name,
            dimensions: mirror.dimensions,
            model_tag: mirror.model_tag,
            documents: mirror.documents.into_iter().map(document).collect(),
        }
    }
}

impl From<WrittenChunks> for seed::WrittenChunks {
    fn from(written: WrittenChunks) -> Self {
        Self {
            chunks: written.chunks,
            pending_chunks: written.pending_chunks,
        }
    }
}

impl From<seed::SeededTurns> for SessionTurns {
    fn from(seeded: seed::SeededTurns) -> Self {
        let turn = |turn: seed::SeededTurn| TurnUsageInput {
            turn_uuid: turn.turn_uuid,
            ts: Some(turn.ts.into()),
            model: turn.model.map(str::to_owned),
            usage: turn.usage,
            subagent_id: None,
            agent_type: None,
            spawn_depth: None,
            parent_tool_use_id: None,
        };
        Self {
            session_id: seeded.session_id,
            turns: seeded.turns.into_iter().map(turn).collect(),
            indexed_at: seeded.indexed_at,
        }
    }
}
