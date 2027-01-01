//! What the four sweeps of records share. Each brings one kind of record up to date with where it comes from,
//! writes only what changed, and stops between two writes when it is told to.
//!
//! A sweep that cannot read its source logs that and did nothing. It fails only where the original does: when the
//! index itself stops answering in between.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use indexmap::{IndexMap, IndexSet};
use jiff::tz::TimeZone;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_database::Stamps;
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::timed_slices::{PreparedWrite, SliceLabel, write_in_slices};
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_retrieval_index::store::{RetrievalStore, SourceSignature};
use kangentic_retrieval_index::types::{ChunkInput, CorpusDocumentRef, IndexStateRow};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use rusqlite::Connection;

/// What a sweep works with.
pub struct Sweeps<Projects> {
    pub projects: Projects,
    /// The time each record is written at.
    pub stamps: Arc<dyn Stamps + Send + Sync>,
    pub clock: Arc<dyn WorkClock>,
    pub timer: SyncWorkTimer,
    /// The zone of the computer. A time without one is read in it.
    pub zone: TimeZone,
}

/// The names of a run of writes, as `timed_slices` wants them.
macro_rules! slice_label {
    ($name:literal) => {
        kangentic_retrieval_index::store::timed_slices::SliceLabel {
            write: $name,
            prepare: concat!($name, ":prepare"),
        }
    };
}
pub(crate) use slice_label;

impl<Projects: ProjectDatabases> Sweeps<Projects> {
    /// Writes a run of items. False when it did not end, and then nothing more is to be done.
    pub(crate) async fn write<Item>(
        &self,
        database: &Projects::Database,
        items: &[Item],
        prepare: impl Fn(&Connection, &Item) -> Result<Option<PreparedWrite>, IndexError>,
        label: SliceLabel,
        should_continue: impl Fn() -> bool,
    ) -> bool {
        let clock = &*self.clock;
        write_in_slices(
            database,
            items,
            prepare,
            label,
            should_continue,
            clock,
            &self.timer,
        )
        .await
    }

    /// Removes the documents that are in the index and not in `live`.
    pub(crate) async fn remove_gone(
        &self,
        database: &Projects::Database,
        corpus: IndexCorpus,
        known: &IndexMap<String, SourceSignature>,
        live: &HashSet<&str>,
        kind: Removal,
        should_continue: impl Fn() -> bool,
    ) -> Result<bool, IndexError> {
        let written =
            database.with(|connection| RetrievalStore::new(connection).document_ids(corpus))?;
        let in_index: IndexSet<&str> = known.keys().chain(&written).map(String::as_str).collect();
        let gone: Vec<&str> = in_index
            .into_iter()
            .filter(|doc_id| !live.contains(doc_id))
            .collect();
        let prepare = |connection: &Connection, doc_id: &&str| {
            // The original does not count this as a failed removal either, so the document stays until the
            // branch moves.
            let rows =
                RetrievalStore::new(connection).document_chunk_count(corpus.as_str(), doc_id)?;
            let (doc_id, tally) = ((*doc_id).to_owned(), Arc::clone(&kind.tally));
            Ok(Some(PreparedWrite {
                rows: usize::try_from(rows).unwrap_or(usize::MAX - 1) + 1,
                bytes: 0,
                write: Box::new(move |connection| {
                    let removed =
                        RetrievalStore::new(connection).delete_document(corpus.as_str(), &doc_id);
                    tally.count(removed, || {
                        format!("{}{doc_id} failed to remove", kind.named)
                    });
                    Ok(())
                }),
            }))
        };
        Ok(self
            .write(database, &gone, prepare, kind.label, should_continue)
            .await)
    }
}

/// How a sweep names what it removes.
pub(crate) struct Removal {
    pub label: SliceLabel,
    /// What a log line says before the id.
    pub named: &'static str,
    pub tally: Arc<Tally>,
}

/// How many writes of a run went well, and whether one did not.
#[derive(Debug, Default)]
pub(crate) struct Tally {
    done: AtomicU64,
    failed: AtomicBool,
}

impl Tally {
    /// Counts a write. One that failed is logged and passed over, so that it does not undo those beside it.
    pub fn count(&self, written: Result<(), IndexError>, failure: impl FnOnce() -> String) {
        match written {
            Ok(()) => {
                self.done.fetch_add(1, Ordering::Relaxed);
            }
            Err(error) => {
                self.fail();
                tracing::warn!("[retrieval] {}: {error}", failure());
            }
        }
    }

    pub fn fail(&self) {
        self.failed.store(true, Ordering::Relaxed);
    }

    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

/// A document as a sweep writes it: its passages, and what they were read from.
pub(crate) struct Record {
    pub document: CorpusDocumentRef,
    pub chunks: Vec<ChunkInput>,
    pub source_path: String,
    pub source_mtime_ms: Option<Number>,
    pub source_size: Number,
    pub entry_count: i64,
}

impl Record {
    /// The write of it, counted as `bytes` of text. `named` is what a log line calls it.
    pub fn prepare(
        self,
        bytes: usize,
        named: String,
        stamps: &Arc<dyn Stamps + Send + Sync>,
        tally: &Arc<Tally>,
    ) -> PreparedWrite {
        let (stamps, tally) = (Arc::clone(stamps), Arc::clone(tally));
        PreparedWrite {
            rows: self.chunks.len() + 1,
            bytes,
            write: Box::new(move |connection| {
                let written = self.write(connection, &*stamps);
                tally.count(written, || format!("{named} failed to index"));
                Ok(())
            }),
        }
    }

    fn write(self, connection: &Connection, stamps: &dyn Stamps) -> Result<(), IndexError> {
        let store = RetrievalStore::new(connection);
        store.upsert_document(&self.document, &self.chunks, 0, stamps)?;
        store.set_index_state(&IndexStateRow {
            corpus: self.document.corpus,
            doc_id: self.document.doc_id,
            session_id: self.document.session_id,
            source_path: Some(self.source_path),
            source_mtime_ms: self.source_mtime_ms,
            source_size: Some(self.source_size),
            entry_count: self.entry_count,
            chunk_count: i64::try_from(self.chunks.len()).unwrap_or(i64::MAX),
            status: "ok".to_owned(),
            indexed_at: stamps.now(),
            resume_point: None,
        })
    }
}

/// A document of this corpus that belongs to nothing yet.
pub(crate) fn document(corpus: IndexCorpus, doc_id: &str) -> CorpusDocumentRef {
    CorpusDocumentRef {
        corpus: corpus.as_str().to_owned(),
        doc_id: doc_id.to_owned(),
        session_id: None,
        task_id: None,
        agent_session_id: None,
        meta_json: None,
    }
}

/// How long the passages are together, in UTF-16.
pub(crate) fn text_units(chunks: &[ChunkInput]) -> usize {
    chunks.iter().map(|chunk| js::length(&chunk.text)).sum()
}
