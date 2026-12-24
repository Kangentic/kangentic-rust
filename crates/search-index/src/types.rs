//! The rows of the index, and what turns text into vectors (`types.ts`).
//!
//! A number that can have a fraction in JavaScript, such as a time, is a [`Number`]. Ids, places and counts
//! are `i64`.

use kangentic_app_config::outside::Later;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

/// One piece of a document, before it is stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkInput {
    pub seq: i64,
    pub text: String,
    pub content_hash: String,
    pub token_estimate: i64,
    pub role: String,
    pub ts_start: Option<Number>,
    pub ts_end: Option<Number>,
    pub turn_uuid_start: Option<String>,
    pub turn_uuid_end: Option<String>,
}

/// Which document a piece belongs to, and whose it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusDocumentRef {
    pub corpus: String,
    pub doc_id: String,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    pub agent_session_id: Option<String>,
    pub meta_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredChunk {
    pub id: i64,
    pub corpus: String,
    pub doc_id: String,
    pub seq: i64,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    pub agent_session_id: Option<String>,
    pub role: String,
    pub text: String,
    pub content_hash: String,
    pub token_estimate: i64,
    pub ts_start: Option<Number>,
    pub ts_end: Option<Number>,
    pub turn_uuid_start: Option<String>,
    pub turn_uuid_end: Option<String>,
    pub embedded_model: Option<String>,
}

/// A piece found by its words. The rank starts at 1, and a lower `bm25` is a better match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LexicalHit {
    pub chunk_id: i64,
    pub rank: usize,
    pub bm25: f64,
    pub snippet: String,
}

/// Where a piece belongs, without its text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkPlacement {
    pub id: i64,
    pub corpus: String,
    pub doc_id: String,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    pub ts_start: Option<Number>,
    pub turn_uuid_start: Option<String>,
}

/// A piece found by its meaning. The rank starts at 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticHit {
    pub chunk_id: i64,
    pub rank: usize,
    pub distance: f64,
}

/// How a document was left when it was indexed last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStateRow {
    pub corpus: String,
    pub doc_id: String,
    pub session_id: Option<String>,
    pub source_path: Option<String>,
    pub source_mtime_ms: Option<Number>,
    pub source_size: Option<Number>,
    pub entry_count: i64,
    pub chunk_count: i64,
    /// `ok`, `unsupported`, `missing-source` or `error`.
    pub status: String,
    pub indexed_at: String,
    #[serde(default)]
    pub resume_point: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EmbedOptions {
    pub timeout_ms: Option<u64>,
    /// A question of the user. It goes ahead of the pieces that wait, and some models read it another way.
    pub is_query: bool,
}

/// Why texts got no vectors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct EmbedError(pub String);

/// What [`Embedder::embed`] answers: one vector for each text, or None when it cannot now.
pub type Embedded = Result<Option<Vec<Vec<f32>>>, EmbedError>;

/// Turns texts into vectors.
pub trait Embedder: Send + Sync {
    fn embed(&self, texts: Vec<String>, options: EmbedOptions) -> Later<Embedded>;

    /// How many numbers a vector has.
    fn dimensions(&self) -> usize;

    /// The model and how it is run. Vectors of two tags cannot be compared.
    fn model_tag(&self) -> &str;

    /// How alike two texts are that have nothing to do with each other.
    fn noise_floor(&self) -> f64;
}
