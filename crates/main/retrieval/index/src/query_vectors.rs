//! The vectors of a question. The app makes them and sends them to the search worker, which has no model
//! (`query-vectors.ts`).

use std::collections::HashMap;
use std::sync::Arc;

use indexmap::IndexSet;
use kangentic_config::outside::Later;
use serde::{Deserialize, Serialize};

use crate::types::{EmbedError, EmbedOptions, Embedded, Embedder};

/// The vectors of some texts, and the model that made them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryVectors {
    pub model_tag: String,
    pub dimensions: usize,
    pub noise_floor: f64,
    /// Empty when the model gave no answer. The search then goes by words alone.
    pub vectors: Vec<(String, Vec<f32>)>,
}

/// The vectors of these texts. None when there is no model at all.
pub async fn embed_query_texts(
    embedder: Option<&dyn Embedder>,
    texts: &[String],
    timeout_ms: Option<u64>,
) -> Option<QueryVectors> {
    let embedder = embedder?;
    let unique: IndexSet<&String> = texts.iter().filter(|text| !text.is_empty()).collect();
    let unique: Vec<String> = unique.into_iter().cloned().collect();
    let mut vectors = Vec::new();
    if !unique.is_empty() {
        let options = EmbedOptions {
            timeout_ms,
            is_query: true,
        };
        let embedded = embedder.embed(unique.clone(), options).await;
        if let Ok(Some(embedded)) = embedded
            && embedded.len() == unique.len()
        {
            vectors = unique.into_iter().zip(embedded).collect();
        }
    }
    Some(QueryVectors {
        model_tag: embedder.model_tag().to_owned(),
        dimensions: embedder.dimensions(),
        noise_floor: embedder.noise_floor(),
        vectors,
    })
}

/// An [`Embedder`] that knows only the vectors it was sent (`precomputedEmbedder`).
#[derive(Debug, Clone)]
pub struct PrecomputedEmbedder {
    model_tag: String,
    dimensions: usize,
    noise_floor: f64,
    by_text: Arc<HashMap<String, Vec<f32>>>,
}

impl From<QueryVectors> for PrecomputedEmbedder {
    fn from(vectors: QueryVectors) -> Self {
        Self {
            model_tag: vectors.model_tag,
            dimensions: vectors.dimensions,
            noise_floor: vectors.noise_floor,
            by_text: Arc::new(vectors.vectors.into_iter().collect()),
        }
    }
}

impl Embedder for PrecomputedEmbedder {
    fn embed(&self, texts: Vec<String>, options: EmbedOptions) -> Later<Embedded> {
        let vectors: Option<Vec<Vec<f32>>> = texts
            .iter()
            .map(|text| self.by_text.get(text).cloned())
            .collect();
        let answer = match vectors {
            _ if !options.is_query => {
                Err("the retrieval worker embeds queries only, from vectors main sent")
            }
            Some(vectors) => Ok(Some(vectors)),
            None => Err("no query vector was sent for this text"),
        };
        let answer = answer.map_err(|problem| EmbedError(problem.to_owned()));
        Box::pin(std::future::ready(answer))
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn model_tag(&self) -> &str {
        &self.model_tag
    }

    fn noise_floor(&self) -> f64 {
        self.noise_floor
    }
}
