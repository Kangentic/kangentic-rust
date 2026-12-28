//! Turning text into vectors: the model, the worker it runs in, the worker's client, and the engine that decides
//! what is embedded when.

mod client;
pub mod config;
mod engine;
pub mod messages;
mod model;
mod models;
mod process;
mod store_access;
mod text_tokens;
pub mod worker;

pub use client::{
    EmbedClient, EmbedClientParts, EmbedClients, EmbedWorkerClient, HEAVY_IDLE_SHUTDOWN,
    IDLE_SHUTDOWN, resolve_device_chain,
};
pub use engine::{
    CentralEmbedEngine, CreateEmbedClient, EmbedEngineParts, EmbedPacing, RATE_MIN_BATCHES,
    RECORD_PROGRESS_INTERVAL, compute_embed_sleep_ms,
};
pub use model::{Device, ModelError, ModelSettings, OnnxModel, SentenceModel};
pub use models::ModelsOnDisk;
pub use process::{
    EmbedWorkerEvent, EmbedWorkerLauncher, EmbedWorkerProcess, EmbedWorkerProgram,
    StartedEmbedWorker,
};
pub use store_access::{
    EmbedNextBatch, EmbedStoreAccess, EmbedWrite, LocalEmbedStore, WorkerEmbedStore,
};
pub use text_tokens::{TextTokens, TokenBatch, TokensError};
