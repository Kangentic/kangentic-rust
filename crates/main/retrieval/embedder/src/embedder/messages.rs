//! What the app and the embedding worker say to each other, one JSON object a line.

use std::path::PathBuf;

use kangentic_shared_content::retrieval::embedding_models::{EmbeddingDtype, EmbeddingPooling};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum EmbedRequest {
    /// Load the model. Always the first.
    Init(EmbedInit),
    Embed {
        id: u64,
        texts: Vec<String>,
        /// Put the model's prefix for questions in front of each text.
        is_query: bool,
    },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedInit {
    /// The model's folder under `model_dir`.
    pub model_id: String,
    pub model_dir: PathBuf,
    /// Where onnxruntime is. The original has `wasmDir` here, which nothing in Node reads any more.
    pub library_dir: PathBuf,
    pub dtype: EmbeddingDtype,
    pub pooling: EmbeddingPooling,
    /// Empty for a model that reads questions as it reads anything else.
    pub query_prefix: String,
    /// What to run on, the best first. The first that works is used.
    pub devices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum EmbedReply {
    Ready {
        device: String,
    },
    Result {
        id: u64,
        vectors: Vec<Vec<f32>>,
    },
    Error {
        /// None when the model could not be loaded.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        message: String,
    },
}
