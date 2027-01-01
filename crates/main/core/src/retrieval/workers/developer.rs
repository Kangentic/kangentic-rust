//! What the developer tools ask of the index. Only a build for developers has it.

use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use kangentic_devtools_screens::worker::{
    DevIndexError, DevIndexMethods, DevIndexParts, GraphPass, TurnLedger,
    TurnUsageInput as SeededTurn, TurnUsageOwner as SeededOwner,
};
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_retrieval_index::store::EmbeddingSignature;
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_retrieval_worker::conversation::usage::{
    ConversationUsageStore, TurnUsageInput, TurnUsageOwner,
};
use kangentic_retrieval_worker::error::WorkerError;
use kangentic_retrieval_worker::worker::development::{DevelopmentMethods, DevelopmentParts};
use kangentic_shared_types::KnowledgeGraphProjection;
use rusqlite::Connection;
use serde_json::Value;

pub fn methods(parts: DevelopmentParts) -> Rc<dyn DevelopmentMethods> {
    let changes = parts.clone();
    Rc::new(DeveloperTools(DevIndexMethods::new(DevIndexParts {
        graph: Arc::new(Map(parts.clone())),
        turns: Arc::new(Ledger),
        stamps: Arc::clone(&parts.stamps),
        sync_work: Arc::new(|| LagMonitor::global().sync_work_by_label()),
        graph_changed: Arc::new(move |project_id| changes.graph_changed(project_id)),
        projects: parts,
    })))
}

struct DeveloperTools(DevIndexMethods<DevelopmentParts>);

impl DevelopmentMethods for DeveloperTools {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> LocalBoxFuture<'a, Option<Result<Value, WorkerError>>> {
        Box::pin(async move {
            let answered = self.0.handle(method, params).await?;
            Some(answered.map_err(|error| match error {
                DevIndexError::Index(error) => error.into(),
                error => WorkerError::Read(error.to_string()),
            }))
        })
    }
}

struct Map(DevelopmentParts);

#[async_trait]
impl GraphPass for Map {
    async fn run(
        &self,
        project_id: &str,
        embedding: EmbeddingSignature,
    ) -> Result<Option<KnowledgeGraphProjection>, IndexError> {
        self.0.build_map(project_id, embedding).await
    }

    fn write_cache(
        &self,
        connection: &Connection,
        projection: &KnowledgeGraphProjection,
    ) -> Result<(), IndexError> {
        self.0.write_map(connection, projection)
    }
}

struct Ledger;

impl TurnLedger for Ledger {
    fn record_turns(
        &self,
        connection: &Connection,
        owner: &SeededOwner,
        turns: &[SeededTurn],
        now: &str,
    ) -> Result<(), IndexError> {
        let owner = TurnUsageOwner {
            agent_session_id: owner.agent_session_id.clone(),
            session_id: owner.session_id.clone(),
            task_id: owner.task_id.clone(),
        };
        let turn = |turn: &SeededTurn| TurnUsageInput {
            turn_uuid: turn.turn_uuid.clone(),
            ts: turn.ts,
            model: turn.model.clone(),
            usage: turn.usage,
            subagent_id: turn.subagent_id.clone(),
            agent_type: turn.agent_type.clone(),
            spawn_depth: turn.spawn_depth,
            parent_tool_use_id: turn.parent_tool_use_id.clone(),
        };
        let turns: Vec<TurnUsageInput> = turns.iter().map(turn).collect();
        ConversationUsageStore::new(connection).record_turns(&owner, &turns, now)
    }
}
