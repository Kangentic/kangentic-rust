//! The methods a development build adds to the worker (`...devIndexHandlers` in `methods.ts`).
//!
//! They are in `crates/devtools/screens`, which no released program may hold. So this crate does not use it. The
//! program hands the methods in, and gets what they work with.

use std::panic::resume_unwind;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_config::databases::DatabaseHandle;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_database::Stamps;
use kangentic_retrieval_index::store::connection::{IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_retrieval_index::store::{EmbeddingSignature, RetrievalStore};
use kangentic_retrieval_index::worker::worker_messages::{EventMessage, RetrievalEventName};
use kangentic_shared_types::{KnowledgeGraphProjection, Number};
use rusqlite::Connection;
use serde_json::Value;
use tokio::task::spawn_local;

use super::host::ProcessHost;
use super::methods::{AgentNames, Worker, WorkerHost as _};
use crate::error::WorkerError;
use crate::graph::projection::{ProjectionPass, SCAN_BATCH, write_projection_cache};

/// Every method of a development build starts with it.
pub(super) const PREFIX: &str = "dev.";

/// `devIndexHandlers`
pub trait DevelopmentMethods {
    /// Answers one request. None for a method that is not one of these.
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> LocalBoxFuture<'a, Option<Result<Value, WorkerError>>>;
}

/// Makes the methods once the worker runs.
pub type MakeDevelopmentMethods = Box<dyn FnOnce(DevelopmentParts) -> Rc<dyn DevelopmentMethods>>;

/// What the methods work with: the worker's `context`, and the parts of this crate they import.
#[derive(Clone)]
pub struct DevelopmentParts {
    host: Arc<ProcessHost>,
    clock: Arc<dyn WorkClock>,
    timer: SyncWorkTimer,
    agent_names: AgentNames,
    pub stamps: Arc<dyn Stamps + Send + Sync>,
}

impl DevelopmentParts {
    pub(super) fn of(worker: &Worker<ProcessHost>) -> Self {
        Self {
            host: Arc::clone(&worker.host),
            clock: Arc::clone(&worker.tools.clock),
            timer: Arc::clone(&worker.tools.timer),
            agent_names: Arc::clone(&worker.agent_names),
            stamps: Arc::clone(&worker.tools.stamps),
        }
    }

    /// `emit('graph-changed', projectId)`
    pub fn graph_changed(&self, project_id: &str) {
        self.host.tell(EventMessage {
            event: RetrievalEventName::GraphChanged,
            project_id: project_id.to_owned(),
            progress: None,
        });
    }

    /// `runProjectionPass` with a `dutyCycle` of 1: it does not rest in between, and waits for no turn to write. None when
    /// the project's database cannot be opened.
    ///
    /// The pass stays on the worker's thread. Only the wait for it can be sent to another.
    ///
    /// # Errors
    /// When the database does not answer, or the vectors have no width.
    pub fn build_map(
        &self,
        project_id: &str,
        embedding: EmbeddingSignature,
    ) -> impl Future<Output = Result<Option<KnowledgeGraphProjection>, IndexError>> + Send + 'static
    {
        let (parts, project_id) = (self.clone(), project_id.to_owned());
        async move {
            let pass = spawn_local(async move { parts.run_pass(&project_id, &embedding).await });
            match pass.await {
                Ok(built) => built,
                Err(ended) => match ended.try_into_panic() {
                    Ok(panic) => resume_unwind(panic),
                    // The worker is ending.
                    Err(_) => Ok(None),
                },
            }
        }
    }

    async fn run_pass(
        &self,
        project_id: &str,
        embedding: &EmbeddingSignature,
    ) -> Result<Option<KnowledgeGraphProjection>, IndexError> {
        let Some(database) = self.open(project_id) else {
            return Ok(None);
        };
        let width = Number::new(embedding.dimensions).as_i64();
        let pass = ProjectionPass {
            database: &database,
            model_tag: &embedding.model_tag,
            // 0 when it is no width at all, which a pass refuses.
            dimensions: width
                .and_then(|width| usize::try_from(width).ok())
                .unwrap_or(0),
            duty_cycle: 1.0,
            scan_batch: SCAN_BATCH,
            waits_to_write: false,
            clock: &*self.clock,
            timer: &self.timer,
            stamps: &*self.stamps,
            agent_names: &*self.agent_names,
            aborted: &|| false,
            on_progress: &|_, _| {},
        };
        match pass.run().await {
            Ok(built) => Ok(built.map(|(projection, _)| projection)),
            Err(WorkerError::Index(error)) => Err(error),
            // It keeps its text.
            Err(error) => Err(rusqlite::Error::UserFunctionError(Box::new(error)).into()),
        }
    }

    /// `writeProjectionCache`
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn write_map(
        &self,
        connection: &Connection,
        projection: &KnowledgeGraphProjection,
    ) -> Result<(), IndexError> {
        write_projection_cache(&RetrievalStore::new(connection), projection, &self.timer)
    }
}

impl ProjectDatabases for DevelopmentParts {
    type Database = DatabaseHandle;

    fn open(&self, project_id: &str) -> Option<DatabaseHandle> {
        self.host.open(project_id)
    }
}
