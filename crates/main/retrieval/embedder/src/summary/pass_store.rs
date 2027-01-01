//! What a pass over the summaries reads and writes (`summary-pass-store.ts`). The search worker does both. The app
//! asks it, through [`WorkerSummaryStore`], and runs the agent in between itself.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_config::databases::ConnectionClosed;
use kangentic_config::outside::{Later, SyncWorkTimer};
use kangentic_database::write_transaction;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::timed_slices::time_sync_work;
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, RetrievalRequest, call,
};
use serde::{Deserialize, Serialize};

use super::sources::{SummaryCandidate, read_summary_candidates};
use super::store::{SummaryRow, SummaryStore};

/// The finished tasks whose summary is missing or old, without those of `skip`. The latest work comes first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadSummaryCandidates {
    pub project_id: String,
    pub skip: Vec<String>,
}

impl RetrievalRequest for ReadSummaryCandidates {
    const METHOD: &'static str = "summary.candidates";
    type Answer = Vec<SummaryCandidate>;
}

/// Keeps the summaries of a pass. The answer is how many were kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSummaries {
    pub project_id: String,
    pub rows: Vec<SummaryRow>,
}

impl RetrievalRequest for SaveSummaries {
    const METHOD: &'static str = "summary.save";
    type Answer = usize;
}

/// The two steps, wherever they run.
pub trait SummaryPassStore: Send + Sync {
    fn candidates(
        &self,
        request: ReadSummaryCandidates,
    ) -> Later<Result<Vec<SummaryCandidate>, CallError>>;
    fn save(&self, request: SaveSummaries) -> Later<Result<usize, CallError>>;
}

/// The search worker's. A pass is work of the background, so each step takes as long as it takes.
pub struct WorkerSummaryStore(pub Arc<dyn RetrievalCalls>);

impl SummaryPassStore for WorkerSummaryStore {
    fn candidates(
        &self,
        request: ReadSummaryCandidates,
    ) -> Later<Result<Vec<SummaryCandidate>, CallError>> {
        Box::pin(call(&*self.0, &request, CallTimeout::Never))
    }

    fn save(&self, request: SaveSummaries) -> Later<Result<usize, CallError>> {
        Box::pin(call(&*self.0, &request, CallTimeout::Never))
    }
}

/// The steps themselves, on databases this process has open (`localSummaryPassStore`).
pub struct LocalSummaryStore<Projects> {
    pub projects: Projects,
    pub clock: Arc<dyn WorkClock>,
    pub timer: SyncWorkTimer,
    /// The zone of the computer. A time without one is read in it.
    pub zone: TimeZone,
}

impl<Projects: ProjectDatabases> LocalSummaryStore<Projects> {
    fn open(&self, project_id: &str) -> Result<Projects::Database, IndexError> {
        self.projects
            .open(project_id)
            .ok_or(IndexError::Closed(ConnectionClosed))
    }

    /// Removes the summaries of tasks that are gone, too.
    ///
    /// # Errors
    /// When the database does not answer, or is closed meanwhile.
    pub async fn candidates(
        &self,
        request: &ReadSummaryCandidates,
    ) -> Result<Vec<SummaryCandidate>, IndexError> {
        let database = self.open(&request.project_id)?;
        let hashes = database.with(|connection| {
            let store = SummaryStore::new(connection);
            store.remove_orphans()?;
            store.input_hashes()
        })?;
        let skipped: HashSet<&String> = request.skip.iter().collect();
        let mut candidates = read_summary_candidates(&database, &*self.clock, &self.zone).await?;
        candidates.retain(|candidate| {
            let task_id = &candidate.input.task_id;
            hashes.get(task_id) != Some(&candidate.hash) && !skipped.contains(task_id)
        });
        candidates.sort_by_key(|candidate| Reverse(candidate.last_activity_ms));
        Ok(candidates)
    }

    /// One transaction for all. A summary the database does not take is logged and passed over.
    ///
    /// # Errors
    /// When the database does not answer, or was closed.
    pub fn save(&self, request: &SaveSummaries) -> Result<usize, IndexError> {
        self.open(&request.project_id)?.with(|connection| {
            time_sync_work(&self.timer, "summaries:write", || {
                write_transaction(connection, |connection| {
                    let store = SummaryStore::new(connection);
                    let mut saved = 0;
                    for row in &request.rows {
                        match store.write(row) {
                            Ok(()) => saved += 1,
                            Err(error) => {
                                tracing::warn!(
                                    "[retrieval] summary for {} failed to save: {error}",
                                    row.task_id
                                );
                            }
                        }
                    }
                    Ok(saved)
                })
            })
        })
    }
}
