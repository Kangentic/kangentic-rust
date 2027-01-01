//! What the embedding in the background reads and writes (`embed-store-access.ts`). The search worker does both.
//! The app asks it, through [`WorkerEmbedStore`].

use std::sync::Arc;

use kangentic_config::databases::ConnectionClosed;
use kangentic_config::outside::{Later, SyncWorkTimer};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::timed_slices::time_sync_work;
use kangentic_retrieval_index::store::vec::has_vec_support;
use kangentic_retrieval_index::store::write_budget::{WorkClock, await_write_turn};
use kangentic_retrieval_index::store::{
    EmbeddingWrite, RetrievalStore, VEC_DIMENSIONS_KEY, VEC_MODEL_KEY, reset_vec,
};
use kangentic_retrieval_index::types::StoredChunk;
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, RetrievalRequest, call,
};
use serde::{Deserialize, Serialize};

/// The next passages of a project that have no vector of this model. The answer is None for a project that
/// cannot keep vectors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedNextBatch {
    pub project_id: String,
    pub dimensions: usize,
    pub model_tag: String,
    pub limit: usize,
}

impl RetrievalRequest for EmbedNextBatch {
    const METHOD: &'static str = "embed.nextBatch";
    type Answer = Option<Vec<StoredChunk>>;
}

/// Keeps the vectors of a batch. A passage whose text changed since gets none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedWrite {
    pub project_id: String,
    pub rows: Vec<EmbeddingWrite>,
    pub model_tag: String,
}

impl RetrievalRequest for EmbedWrite {
    const METHOD: &'static str = "embed.write";
    type Answer = ();
}

/// The two steps, wherever they run.
pub trait EmbedStoreAccess: Send + Sync {
    fn next_batch(
        &self,
        request: EmbedNextBatch,
    ) -> Later<Result<Option<Vec<StoredChunk>>, CallError>>;
    fn write(&self, request: EmbedWrite) -> Later<Result<(), CallError>>;
}

/// The search worker's.
pub struct WorkerEmbedStore(pub Arc<dyn RetrievalCalls>);

impl EmbedStoreAccess for WorkerEmbedStore {
    /// It waits as long as it takes. The first batch of another model empties the tables of vectors.
    fn next_batch(
        &self,
        request: EmbedNextBatch,
    ) -> Later<Result<Option<Vec<StoredChunk>>, CallError>> {
        Box::pin(call(&*self.0, &request, CallTimeout::Never))
    }

    fn write(&self, request: EmbedWrite) -> Later<Result<(), CallError>> {
        Box::pin(call(&*self.0, &request, CallTimeout::Interactive))
    }
}

/// The steps themselves, on databases this process has open (`localEmbedStoreAccess`).
pub struct LocalEmbedStore<Projects> {
    pub projects: Projects,
    pub clock: Arc<dyn WorkClock>,
    pub timer: SyncWorkTimer,
}

impl<Projects: ProjectDatabases> LocalEmbedStore<Projects> {
    fn open(&self, project_id: &str) -> Result<Projects::Database, IndexError> {
        self.projects
            .open(project_id)
            .ok_or(IndexError::Closed(ConnectionClosed))
    }

    /// # Errors
    /// When the database does not answer, or was closed meanwhile.
    pub async fn next_batch(
        &self,
        request: &EmbedNextBatch,
    ) -> Result<Option<Vec<StoredChunk>>, IndexError> {
        let database = self.open(&request.project_id)?;
        if !database.with(|connection| Ok(has_vec_support(connection)))? {
            return Ok(None);
        }
        if !self.sync_vec_table(&database, request).await? {
            return Ok(None);
        }
        // Asked for again: the project may have been closed during the wait.
        self.open(&request.project_id)?.with(|connection| {
            RetrievalStore::new(connection)
                .chunks_needing_embedding(&request.model_tag, request.limit)
                .map(Some)
        })
    }

    /// Makes the tables fit the model. Another width or another model empties them, because vectors of two models
    /// cannot be compared, also when they are as long. False when there are no tables.
    async fn sync_vec_table(
        &self,
        database: &Projects::Database,
        model: &EmbedNextBatch,
    ) -> Result<bool, IndexError> {
        let dimensions = model.dimensions.to_string();
        let (stored_model, resets) = database.with(|connection| {
            let store = RetrievalStore::new(connection);
            let stored_model = store.meta(VEC_MODEL_KEY)?;
            let resets = store.meta(VEC_DIMENSIONS_KEY)?.as_deref() != Some(&dimensions)
                || !store.vec_holds_model(&model.model_tag)?;
            Ok((stored_model, resets))
        })?;
        if resets {
            reset_vec(database, model.dimensions, || {
                await_write_turn(database, &*self.clock)
            })
            .await?;
        }
        database.with(|connection| {
            let store = RetrievalStore::new(connection);
            if resets {
                store.set_meta(VEC_DIMENSIONS_KEY, &dimensions)?;
            } else {
                store.ensure_vec_table(model.dimensions);
            }
            if stored_model.as_deref() != Some(&model.model_tag) {
                store.set_meta(VEC_MODEL_KEY, &model.model_tag)?;
            }
            Ok(store.has_vec())
        })
    }

    /// # Errors
    /// When the database does not answer, or was closed.
    pub fn write(&self, request: &EmbedWrite) -> Result<(), IndexError> {
        self.open(&request.project_id)?.with(|connection| {
            time_sync_work(&self.timer, "embed:writeEmbeddings", || {
                RetrievalStore::new(connection).write_embeddings(&request.rows, &request.model_tag)
            })
        })
    }
}
