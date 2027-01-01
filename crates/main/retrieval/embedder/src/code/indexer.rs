//! Keeps the source code in step with the default branch, as it is committed (`code-indexer.ts`): one document for
//! each file.
//!
//! A file is read again only when its content has another id in git. So it does not matter whether the branch moved
//! on, was rewritten, or is another one now.

use std::collections::HashSet;
use std::sync::Arc;

use indexmap::IndexSet;
use kangentic_retrieval_index::branch_git::{
    IndexedBranchHead, TreeEntry, read_indexed_head, write_indexed_head,
};
use kangentic_retrieval_index::retrieval_service::CodeSweepResult;
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::write_budget::await_write_turn;
use kangentic_retrieval_index::store::{RetrievalStore, purge_corpora};
use kangentic_shared_types::Number;
use rusqlite::Connection;

use super::record::{
    CODE_MAX_FILE_BYTES, CODE_RECORD_VERSION, code_chunks, is_indexable_code_path,
};
use crate::branch::DefaultBranch;
use crate::sweep::{Record, Removal, Sweeps, Tally, document, slice_label};

const CORPUS: IndexCorpus = IndexCorpus::Code;
/// Where the branch and the commit of the last sweep are kept.
const HEAD_META_KEY: &str = "code_index_head";
/// How much of the changed files is held at a time.
const BLOB_BATCH_BYTES: u64 = 16 * 1024 * 1024;

/// The files of a commit that the index holds.
#[must_use]
pub fn indexable_entries(entries: Vec<TreeEntry>) -> Vec<TreeEntry> {
    let is_kept = |entry: &TreeEntry| {
        entry.size <= CODE_MAX_FILE_BYTES && is_indexable_code_path(&entry.path)
    };
    entries.into_iter().filter(is_kept).collect()
}

/// The files in their order, in runs of at most `limit_bytes`. A file over the limit is a run of its own.
#[must_use]
pub fn batches_by_size(entries: Vec<TreeEntry>, limit_bytes: u64) -> Vec<Vec<TreeEntry>> {
    let mut batches: Vec<Vec<TreeEntry>> = Vec::new();
    let mut bytes = 0;
    for entry in entries {
        match batches.last_mut() {
            Some(batch) if bytes + entry.size <= limit_bytes => {
                bytes += entry.size;
                batch.push(entry);
            }
            _ => {
                bytes = entry.size;
                batches.push(vec![entry]);
            }
        }
    }
    batches
}

pub(crate) fn holds_any(connection: &Connection, sql: &str) -> Result<bool, IndexError> {
    Ok(connection.prepare(sql)?.exists([])?)
}

const ANY_INDEXED: &str = "SELECT 1 FROM memory_index_state WHERE corpus = 'code' LIMIT 1";
const ANY_CHUNK: &str = "SELECT 1 FROM memory_chunks WHERE corpus = 'code' LIMIT 1";

impl<Projects: ProjectDatabases> Sweeps<Projects> {
    /// Brings the source code of a project up to date (`sweepCodeRecords`). A folder that is no repository is left
    /// as it is. Without `allow_full_read` the first read of a branch waits, and the result says so.
    ///
    /// # Errors
    /// When the index stops answering.
    pub async fn sweep_code_records(
        &self,
        git: &impl DefaultBranch,
        project_id: &str,
        project_path: Option<&str>,
        base_branch: &str,
        allow_full_read: bool,
        should_continue: impl Fn() -> bool + Send + Sync,
    ) -> Result<CodeSweepResult, IndexError> {
        let mut result = CodeSweepResult::default();
        let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
            return Ok(result);
        };
        let Some(database) = self.projects.open(project_id) else {
            tracing::warn!("[retrieval] code sweep could not open the index");
            return Ok(result);
        };
        let Some(head) = git.read_head(project_path, base_branch).await else {
            return Ok(result);
        };
        if !should_continue() {
            return Ok(result);
        }
        let (any_indexed, stored) = database.with(|connection| {
            // An index that was emptied keeps the head, and holds nothing.
            let any_indexed = holds_any(connection, ANY_INDEXED)?;
            Ok((
                any_indexed,
                read_indexed_head(&RetrievalStore::new(connection), HEAD_META_KEY),
            ))
        })?;
        let is_same = |stored: &IndexedBranchHead| {
            is_head(stored, &head.reference, CODE_RECORD_VERSION) && stored.head.sha == head.sha
        };
        if any_indexed && stored.as_ref().is_some_and(is_same) {
            return Ok(result);
        }
        if !any_indexed && !allow_full_read {
            result.deferred = true;
            return Ok(result);
        }
        let entries = match git.list_tree(project_path, &head.sha).await {
            Ok(entries) => indexable_entries(entries),
            Err(error) => {
                tracing::warn!("[retrieval] code sweep could not list the branch: {error}");
                return Ok(result);
            }
        };
        if !should_continue() {
            return Ok(result);
        }

        let signatures =
            database.with(|connection| RetrievalStore::new(connection).index_signatures(CORPUS))?;
        let on_branch: HashSet<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
        let is_changed = |entry: &&TreeEntry| {
            let known = signatures.get(&entry.path);
            known.and_then(|known| known.source_path.as_deref())
                != Some(source_path(entry).as_str())
        };
        let changed: Vec<TreeEntry> = entries.iter().filter(is_changed).cloned().collect();
        let written = Arc::new(Tally::default());
        for batch in batches_by_size(changed, BLOB_BATCH_BYTES) {
            let blobs: IndexSet<&String> = batch.iter().map(|entry| &entry.blob).collect();
            let blobs: Vec<String> = blobs.into_iter().cloned().collect();
            let contents = match git.read_blobs(project_path, &blobs).await {
                Ok(contents) => contents,
                Err(error) => {
                    tracing::warn!(
                        "[retrieval] code sweep could not read the branch's files: {error}"
                    );
                    return Ok(result);
                }
            };
            if !should_continue() {
                return Ok(result);
            }
            let prepare = |_: &Connection, entry: &TreeEntry| {
                // Git may never have it, as in a partial clone. So it is no failure, or the whole branch would be
                // listed at every sweep.
                Ok(contents.get(&entry.blob).map(|content| {
                    let record = Record {
                        document: document(CORPUS, &entry.path),
                        chunks: code_chunks(&entry.path, &String::from_utf8_lossy(content)),
                        source_path: source_path(entry),
                        source_mtime_ms: None,
                        source_size: Number::from(entry.size),
                        entry_count: 1,
                    };
                    let bytes = usize::try_from(entry.size).unwrap_or(usize::MAX);
                    record.prepare(bytes, entry.path.clone(), &self.stamps, &written)
                }))
            };
            let label = slice_label!("records:code-slice");
            let finished = self
                .write(&database, &batch, prepare, label, &should_continue)
                .await;
            result.indexed = written.done();
            if !finished {
                return Ok(result);
            }
        }

        let removed = Arc::new(Tally::default());
        let removal = Removal {
            label: slice_label!("records:code-remove"),
            named: "",
            tally: Arc::clone(&removed),
        };
        let finished = self
            .remove_gone(
                &database,
                CORPUS,
                &signatures,
                &on_branch,
                removal,
                &should_continue,
            )
            .await?;
        result.removed = removed.done();
        // With a head that was kept, the next sweep would not look for the file that failed.
        if finished && !written.failed() && !removed.failed() {
            database.with(|connection| {
                let store = RetrievalStore::new(connection);
                write_indexed_head(&store, HEAD_META_KEY, &head, CODE_RECORD_VERSION)
            })?;
        }
        Ok(result)
    }

    /// Empties the index of the source code, which was switched off (`purgeCodeRecords`). True when it held any. One
    /// that was stopped goes on the next time.
    pub async fn purge_code_records(
        &self,
        project_id: &str,
        should_continue: impl Fn() -> bool + Send + Sync,
    ) -> bool {
        let Some(database) = self.projects.open(project_id) else {
            tracing::warn!("[retrieval] code index could not be cleared: it did not open");
            return false;
        };
        let purged = async {
            if !database.with(|connection| {
                Ok(holds_any(connection, ANY_INDEXED)? || holds_any(connection, ANY_CHUNK)?)
            })? {
                return Ok(false);
            }
            let turn = || await_write_turn(&database, &*self.clock);
            purge_corpora(&database, &[CORPUS], turn, should_continue).await?;
            Ok::<_, IndexError>(true)
        };
        purged.await.unwrap_or_else(|error| {
            tracing::warn!("[retrieval] code index could not be cleared: {error}");
            false
        })
    }
}

/// What the state of a file says it was read from.
fn source_path(entry: &TreeEntry) -> String {
    format!("code-record-v{CODE_RECORD_VERSION}:{}", entry.blob)
}

/// Whether the last sweep read this branch, with a reader of this version.
pub(crate) fn is_head(stored: &IndexedBranchHead, reference: &str, version: u32) -> bool {
    stored.head.reference == reference && Number::new(stored.version) == f64::from(version)
}
