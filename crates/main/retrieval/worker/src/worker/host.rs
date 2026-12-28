//! What the worker's process has for the methods: the real databases, the thread that copies their logs, and the app at
//! the other end (`context` of `retrieval-worker.ts`).

use std::collections::HashSet;
use std::io;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::{Arc, Mutex};

use kangentic_activity_tracking::EventLogs;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_launch::conversation::stream_jsonl_records;
use kangentic_config::databases::{DatabaseHandle, Databases};
use kangentic_config::platform::AppNapCheckResult;
use kangentic_retrieval_index::branch_git::BranchGit;
use kangentic_retrieval_index::connection::{IndexDatabase, ProjectDatabases};
use kangentic_retrieval_index::worker_messages::{EventMessage, FromWorkerMessage};
use serde_json::{Map, Value};

use super::app_nap::{Post, WorkerAppNap};
use super::checkpoints::{CheckpointRow, CheckpointRunner, passive_checkpoint};
use super::methods::WorkerHost;
use crate::error::{WorkerDatabases, WorkerError};
use crate::lock;

pub(super) struct ProcessHost {
    pub databases: Databases,
    /// The projects the app closed. They are never opened again.
    pub closed: Mutex<HashSet<String>>,
    pub checkpoints: Arc<CheckpointRunner>,
    pub branch: BranchGit,
    /// Why the last database opened without its extension for vectors.
    pub vec_load_error: Arc<Mutex<Option<String>>>,
    pub app_nap: Arc<WorkerAppNap>,
    pub post: Post,
}

impl ProjectDatabases for ProcessHost {
    type Database = DatabaseHandle;

    fn open(&self, project_id: &str) -> Option<DatabaseHandle> {
        self.open_or_fail(project_id).ok()
    }
}

impl WorkerDatabases for ProcessHost {
    fn open_or_fail(&self, project_id: &str) -> Result<DatabaseHandle, WorkerError> {
        if self.is_closed(project_id) {
            return Err(WorkerError::ProjectClosed(project_id.to_owned()));
        }
        Ok(self.databases.project(project_id)?.handle())
    }
}

impl WorkerHost for ProcessHost {
    type Branch = BranchGit;

    fn branch(&self) -> &BranchGit {
        &self.branch
    }

    fn is_closed(&self, project_id: &str) -> bool {
        lock(&self.closed).contains(project_id)
    }

    async fn close(&self, project_id: &str) {
        // First, so that a request under way does not open it again.
        lock(&self.closed).insert(project_id.to_owned());
        self.databases.close_project(project_id);
        let path = self.databases.paths().project_database(project_id);
        self.checkpoints.close(&path).await;
    }

    async fn checkpoint(&self, project_id: &str) -> Result<Option<CheckpointRow>, WorkerError> {
        if self.is_closed(project_id) {
            return Err(WorkerError::ProjectClosed(project_id.to_owned()));
        }
        let path = self.databases.paths().project_database(project_id);
        if let Some(copied) = self.checkpoints.copy(&path)
            && let Ok(copied) = copied.await
        {
            let row = copied.map_err(|error| WorkerError::Read(error.to_string()))?;
            return Ok(Some(row));
        }
        // There is no thread, or it ended before it answered.
        let database = self.open_or_fail(project_id)?;
        let row = database.with(|connection| {
            tracing::trace_span!("db:checkpoint-tick")
                .in_scope(|| Ok(passive_checkpoint(connection)?))
        })?;
        Ok(Some(row))
    }

    fn vec_load_error(&self) -> Option<String> {
        lock(&self.vec_load_error).clone()
    }

    fn tell(&self, event: EventMessage) {
        (self.post)(FromWorkerMessage::Event(event));
    }

    fn app_nap_self_check(&self) -> AppNapCheckResult {
        self.app_nap.self_check()
    }
}

/// The event logs of the sessions, on this computer's disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemEventLogs;

impl EventLogs for SystemEventLogs {
    fn check(&self, file: &Path) -> io::Result<()> {
        std::fs::metadata(file).map(drop)
    }

    fn read_records(&self, file: &Path, on_record: &mut dyn FnMut(&Map<String, Value>)) -> bool {
        stream_jsonl_records(&SystemFiles, &file.to_string_lossy(), |record, _| {
            on_record(&record);
            ControlFlow::Continue(())
        })
    }
}
