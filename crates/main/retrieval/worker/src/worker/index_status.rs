//! What the index of each project holds, for the settings page (`index-status.ts`).
//!
//! The page asks every few seconds and a large project takes long to count, so the slowest count is kept for a while.
//! A pass that runs out of time answers what it read before for the rest, which goes first the next time.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use kangentic_config::outside::SyncWorkTimer;
use kangentic_retrieval_embedder::summary::store::SummaryStore;
use kangentic_retrieval_index::retrieval_service::{
    IndexStatus, ProjectIndexRead, ReadIndexStatus,
};
use kangentic_retrieval_index::search::corpora::{IndexCorpus, index_corpus};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError};
use kangentic_retrieval_index::store::index_counts::{IndexCountsOptions, read_index_counts};
use kangentic_retrieval_index::store::timed_slices::time_sync_work;
use kangentic_retrieval_index::store::vec::has_vec_support;
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_retrieval_index::store::{CorpusTotals, RetrievalStore};
use kangentic_shared_content::retrieval::index_summary::is_indexed_project;
use kangentic_shared_types::Number;

use crate::error::WorkerDatabases;

/// How long the totals of a project are kept at least.
pub const SOURCE_TOTALS_TTL_MS: f64 = 30_000.0;

/// How long one pass may read.
pub const READ_BUDGET_MS: f64 = 2_000.0;

/// How long it may read before other requests get a turn.
const READ_SLICE_MS: f64 = 8.0;

/// How long the totals of this project are kept. The time differs from one project to the next, so that they are not
/// all counted again in one pass.
#[must_use]
pub fn totals_kept_ms(project_id: &str) -> f64 {
    let hash = project_id
        .encode_utf16()
        .fold(0_u32, |hash, unit| (hash * 31 + u32::from(unit)) % 1_000);
    SOURCE_TOTALS_TTL_MS + (f64::from(hash) / 1_000.0 * SOURCE_TOTALS_TTL_MS).floor()
}

struct Totals {
    expires_at: f64,
    totals: Vec<CorpusTotals>,
}

struct LastRead {
    at: f64,
    /// None for a project with no conversations.
    read: Option<ProjectIndexRead>,
}

pub struct IndexStatusReader {
    clock: Arc<dyn WorkClock>,
    timer: SyncWorkTimer,
    totals: RefCell<HashMap<String, Totals>>,
    last_reads: RefCell<HashMap<String, LastRead>>,
}

impl IndexStatusReader {
    #[must_use]
    pub fn new(clock: Arc<dyn WorkClock>, timer: SyncWorkTimer) -> Self {
        Self {
            clock,
            timer,
            totals: RefCell::default(),
            last_reads: RefCell::default(),
        }
    }

    fn totals_of(
        &self,
        project_id: &str,
        store: &RetrievalStore<'_>,
    ) -> Result<Vec<CorpusTotals>, IndexError> {
        let now = self.clock.now();
        if let Some(kept) = self.totals.borrow().get(project_id)
            && now < kept.expires_at
        {
            return Ok(kept.totals.clone());
        }
        let totals = time_sync_work(&self.timer, "status:source-totals", || {
            store.corpus_totals()
        })?;
        let kept = Totals {
            expires_at: now + totals_kept_ms(project_id),
            totals: totals.clone(),
        };
        self.totals.borrow_mut().insert(project_id.to_owned(), kept);
        Ok(totals)
    }

    /// Whether the project can be searched by meaning, and what its index holds.
    fn read_project(
        &self,
        database: &impl IndexDatabase,
        project_id: &str,
        request: &ReadIndexStatus,
    ) -> Result<Option<ProjectIndexRead>, IndexError> {
        database.with(|connection| {
            let store = RetrievalStore::new(connection);
            let totals = self.totals_of(project_id, &store)?;
            let conversations = totals
                .iter()
                .find(|row| index_corpus(&row.corpus) == Some(IndexCorpus::Conversation))
                .map_or(0, |row| row.documents);
            if !is_indexed_project(Number::from(conversations)) {
                return Ok(None);
            }
            let options = IndexCountsOptions {
                model_tag: &request.model_tag,
                semantic: request.semantic,
                summaries: request.summaries,
            };
            let counts =
                read_index_counts(&store, &SummaryStore::new(connection), &totals, options);
            Ok(Some(ProjectIndexRead {
                project_id: project_id.to_owned(),
                corpora: counts.corpora,
                summaries: counts.summaries,
            }))
        })
    }

    /// Reads the projects, the one whose last read is the oldest first. The answer has them in the order they were
    /// asked for, and leaves out those that cannot be read or have no conversations.
    pub async fn read_all(
        &self,
        databases: &impl WorkerDatabases,
        request: &ReadIndexStatus,
        vec_error: impl FnOnce() -> Option<String>,
    ) -> IndexStatus {
        let mut seen = HashSet::new();
        let project_ids: Vec<&String> = request
            .project_ids
            .iter()
            .filter(|project_id| seen.insert(*project_id))
            .collect();
        let mut order = project_ids.clone();
        {
            let last_reads = self.last_reads.borrow();
            let read_at =
                |id: &String| last_reads.get(id).map_or(f64::NEG_INFINITY, |last| last.at);
            order.sort_by(|left, right| read_at(left).total_cmp(&read_at(right)));
        }
        let mut has_vec = false;
        let mut fresh: HashMap<&String, Option<ProjectIndexRead>> = HashMap::new();
        let started_at = self.clock.now();
        let mut slice_started_at = started_at;
        for project_id in order {
            if self.clock.now() - started_at >= READ_BUDGET_MS {
                break;
            }
            let read = databases.open(project_id).and_then(|database| {
                has_vec = has_vec
                    || database
                        .with(|connection| Ok(has_vec_support(connection)))
                        .unwrap_or(false);
                time_sync_work(&self.timer, "status:project", || {
                    self.read_project(&database, project_id, request).ok()
                })
            });
            match read {
                Some(read) => {
                    let last = LastRead {
                        at: self.clock.now(),
                        read: read.clone(),
                    };
                    self.last_reads
                        .borrow_mut()
                        .insert(project_id.clone(), last);
                    fresh.insert(project_id, read);
                }
                None => {
                    self.last_reads.borrow_mut().remove(project_id);
                    fresh.insert(project_id, None);
                }
            }
            if self.clock.now() - slice_started_at >= READ_SLICE_MS {
                self.clock.yield_turn().await;
                slice_started_at = self.clock.now();
            }
        }
        let last_reads = self.last_reads.borrow();
        let projects = project_ids
            .into_iter()
            .filter_map(|project_id| match fresh.remove(project_id) {
                Some(read) => read,
                None => last_reads.get(project_id)?.read.clone(),
            })
            .collect();
        IndexStatus {
            has_vec,
            projects,
            vec_error: vec_error(),
        }
    }

    /// Drops what is kept of a project that is gone.
    pub fn forget(&self, project_id: &str) {
        self.totals.borrow_mut().remove(project_id);
        self.last_reads.borrow_mut().remove(project_id);
    }
}
