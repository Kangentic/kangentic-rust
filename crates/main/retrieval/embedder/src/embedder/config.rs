//! How much the background embeds at once (`embedding-config.ts`). The list of models is
//! `kangentic_shared_content::retrieval::embedding_models`.

/// Nothing reads it, in the original either. It is what [`EMBED_DRAIN_BATCH`] has to stay under.
pub const EMBEDDING_MAX_BATCH: usize = 16;

/// The share of the time the background may keep the worker busy. It rests after each batch, by how long that
/// batch took, so a slow computer rests longer.
pub const EMBED_DUTY_CYCLE: f64 = 0.2;

/// Small, so that a question never waits long behind a batch.
pub const EMBED_DRAIN_BATCH: usize = 8;
