//! Turning text into vectors: the model itself, and in time the worker, its client and the engine.

mod model;
mod text_tokens;

pub use model::{Device, ModelError, ModelSettings, OnnxModel, Pooling, SentenceModel};
pub use text_tokens::{TextTokens, TokenBatch, TokensError};
