//! Keeps the commits in step with the default branch (`commit-indexer.ts`): one document for each, tied to the task
//! that wrote it.
//!
//! A branch that only moved on is read from the last commit on. One that was rewritten is read whole, and a commit
//! that is no longer on it leaves the index.

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_retrieval_index::branch_git::{read_indexed_head, write_indexed_head};
use kangentic_retrieval_index::retrieval_service::CommitSweepResult;
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::timed_slices::PreparedWrite;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use rusqlite::{Connection, OptionalExtension, params};

use super::record::{
    COMMIT_RECORD_VERSION, CommitEntry, LINK_GRACE_MS, commit_chunks, commit_link_phrase,
};
use crate::branch::DefaultBranch;
use crate::code::{holds_any, is_head};
use crate::sweep::{Record, Removal, Sweeps, Tally, document, slice_label, text_units};

const CORPUS: IndexCorpus = IndexCorpus::Commit;
/// Where the branch and the commit of the last sweep are kept.
const HEAD_META_KEY: &str = "commit_index_head";
/// The newest conversation that the last search for tasks saw.
const RELINK_MARKER_KEY: &str = "commit_relink_marker";
/// Only this many of the newest commits are in the index.
pub const MAX_COMMITS: usize = 5_000;
/// How long a task is looked for again when a commit has none. Its conversation may come into the index later.
pub const RELINK_WINDOW_MS: i64 = 14 * 24 * 60 * 60 * 1_000;

/// The task whose conversation said this subject first.
fn task_of(
    store: &RetrievalStore<'_>,
    subject: &str,
    committed_ms: f64,
) -> Result<Option<String>, IndexError> {
    commit_link_phrase(subject).map_or(Ok(None), |phrase| {
        store.first_task_mentioning(&phrase, committed_ms + LINK_GRACE_MS)
    })
}

impl<Projects: ProjectDatabases> Sweeps<Projects> {
    /// Brings the commits of a project up to date (`sweepCommitRecords`). A folder that is no repository is left as
    /// it is. Without `allow_full_read` a branch that has to be read whole waits, and the result says so.
    ///
    /// # Errors
    /// When the index stops answering.
    pub async fn sweep_commit_records(
        &self,
        git: &impl DefaultBranch,
        project_id: &str,
        project_path: Option<&str>,
        base_branch: &str,
        allow_full_read: bool,
        should_continue: impl Fn() -> bool + Send + Sync,
    ) -> Result<CommitSweepResult, IndexError> {
        let mut result = CommitSweepResult::default();
        let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
            return Ok(result);
        };
        let Some(database) = self.projects.open(project_id) else {
            tracing::warn!("[retrieval] commit sweep could not open the index");
            return Ok(result);
        };
        let Some(head) = git.read_head(project_path, base_branch).await else {
            return Ok(result);
        };
        if !should_continue() {
            return Ok(result);
        }
        let last = database.with(|connection| {
            let stored = read_indexed_head(&RetrievalStore::new(connection), HEAD_META_KEY);
            // An index that was emptied keeps the head, and holds nothing.
            let any = "SELECT 1 FROM memory_index_state WHERE corpus = 'commit' LIMIT 1";
            Ok(if holds_any(connection, any)? {
                stored
            } else {
                None
            })
        })?;
        let last = last
            .filter(|last| is_head(last, &head.reference, COMMIT_RECORD_VERSION))
            .map(|last| last.head.sha);

        if last.as_ref() != Some(&head.sha) {
            let since = match last {
                Some(last) if git.is_ancestor(project_path, &last, &head.sha).await => Some(last),
                _ => None,
            };
            if since.is_none() && !allow_full_read {
                result.deferred = true;
                return Ok(result);
            }
            let log = git
                .read_log(project_path, &head.sha, since.as_deref(), MAX_COMMITS)
                .await;
            let commits = match log {
                Ok(commits) => commits,
                Err(error) => {
                    tracing::warn!("[retrieval] commit sweep could not read the branch: {error}");
                    return Ok(result);
                }
            };
            if !should_continue() {
                return Ok(result);
            }
            let is_done = self
                .write_commits(
                    &database,
                    &commits,
                    since.is_none(),
                    &mut result,
                    &should_continue,
                )
                .await?;
            match is_done {
                Written::Stopped => return Ok(result),
                // The head stays where it was, or the next sweep would start after the commit that failed.
                Written::Incomplete => {}
                Written::All => database.with(|connection| {
                    let store = RetrievalStore::new(connection);
                    write_indexed_head(&store, HEAD_META_KEY, &head, COMMIT_RECORD_VERSION)
                })?,
            }
        }

        result.relinked = self
            .unlink_commits_of_deleted_tasks(&database, &should_continue)
            .await?;
        result.relinked += self
            .relink_young_commits(&database, &should_continue)
            .await?;
        Ok(result)
    }

    /// Writes the commits the index does not have. With the whole branch in `commits`, it also removes the others.
    async fn write_commits(
        &self,
        database: &Projects::Database,
        commits: &[CommitEntry],
        is_whole: bool,
        result: &mut CommitSweepResult,
        should_continue: &(impl Fn() -> bool + Send + Sync),
    ) -> Result<Written, IndexError> {
        let record_source = format!("commit-record-v{COMMIT_RECORD_VERSION}");
        let signatures =
            database.with(|connection| RetrievalStore::new(connection).index_signatures(CORPUS))?;
        let is_known = |commit: &CommitEntry| {
            let known = signatures.get(&commit.sha);
            known.and_then(|known| known.source_path.as_ref()) == Some(&record_source)
        };
        // The oldest first, so that a sweep that is stopped leaves no gap.
        let fresh: Vec<&CommitEntry> = commits
            .iter()
            .rev()
            .filter(|commit| !is_known(commit))
            .collect();
        let written = Arc::new(Tally::default());
        // The search for the task takes a while, so it is not in the transaction.
        let prepare = |connection: &Connection, commit: &&CommitEntry| {
            let store = RetrievalStore::new(connection);
            let task_id = task_of(&store, &commit.subject, commit.committed_ms.get())
                .inspect_err(|_| written.fail())?;
            let chunks = commit_chunks(commit);
            let units = text_units(&chunks);
            let entry_count = i64::from(task_id.is_some());
            let mut document = document(CORPUS, &commit.sha);
            document.task_id = task_id;
            let record = Record {
                document,
                chunks,
                source_path: record_source.clone(),
                source_mtime_ms: Some(commit.committed_ms),
                source_size: Number::from(units),
                // Whether it has a task, which `relink_young_commits` reads.
                entry_count,
            };
            let named = format!("commit {}", commit.sha);
            Ok(Some(record.prepare(units, named, &self.stamps, &written)))
        };
        let label = slice_label!("records:commit-slice");
        let finished = self
            .write(database, &fresh, prepare, label, should_continue)
            .await;
        result.indexed = written.done();
        if !finished {
            return Ok(Written::Stopped);
        }

        let removed = Arc::new(Tally::default());
        if is_whole {
            let on_branch: HashSet<&str> =
                commits.iter().map(|commit| commit.sha.as_str()).collect();
            let removal = Removal {
                label: slice_label!("records:commit-remove"),
                named: "commit ",
                tally: Arc::clone(&removed),
            };
            let finished = self
                .remove_gone(
                    database,
                    CORPUS,
                    &signatures,
                    &on_branch,
                    removal,
                    should_continue,
                )
                .await?;
            result.removed = removed.done();
            if !finished {
                return Ok(Written::Stopped);
            }
        }
        Ok(if written.failed() || removed.failed() {
            Written::Incomplete
        } else {
            Written::All
        })
    }

    /// Unties the commits whose task was deleted, so that another task can be found for them. Returns how many.
    async fn unlink_commits_of_deleted_tasks(
        &self,
        database: &Projects::Database,
        should_continue: &(impl Fn() -> bool + Send + Sync),
    ) -> Result<u64, IndexError> {
        let orphans =
            |connection: &Connection| RetrievalStore::new(connection).commits_of_deleted_tasks();
        let orphaned = database.with(orphans).unwrap_or_else(|error| {
            tracing::warn!("[retrieval] commits of deleted tasks could not be unlinked: {error}");
            Vec::new()
        });
        if orphaned.is_empty() {
            return Ok(0);
        }
        let tally = Arc::new(Tally::default());
        let prepare = |_: &Connection, doc_id: &String| {
            let (doc_id, tally, stamps) =
                (doc_id.clone(), Arc::clone(&tally), Arc::clone(&self.stamps));
            Ok(Some(PreparedWrite {
                // The passage, of which a commit has one, and its state.
                rows: 2,
                bytes: 0,
                write: Box::new(move |connection| {
                    // The state first. When the second write fails, the passage still names the deleted task, so the
                    // next sweep finds it.
                    let unlinked =
                        mark_linked(connection, &doc_id, false, &stamps.now()).and_then(|()| {
                            RetrievalStore::new(connection).set_document_task(CORPUS, &doc_id, None)
                        });
                    tally.count(unlinked, || format!("commit {doc_id} failed to unlink"));
                    Ok(())
                }),
            }))
        };
        let label = slice_label!("records:commit-unlink");
        let finished = self
            .write(database, &orphaned, prepare, label, should_continue)
            .await;
        let mut unlinked = tally.done();
        if !finished {
            // A slice that was undone counted its commits before that, so the index is asked.
            match database.with(orphans) {
                Ok(remaining) => {
                    let remaining: HashSet<String> = remaining.into_iter().collect();
                    let gone = orphaned
                        .iter()
                        .filter(|doc_id| !remaining.contains(*doc_id));
                    unlinked = gone.count() as u64;
                }
                Err(error) => {
                    tracing::warn!(
                        "[retrieval] commits of deleted tasks could not be counted: {error}"
                    );
                }
            }
        }
        if unlinked > 0 {
            // So that a task is looked for, although no conversation is new.
            let reset = database
                .with(|connection| RetrievalStore::new(connection).set_meta(RELINK_MARKER_KEY, ""));
            if let Err(error) = reset {
                tracing::warn!("[retrieval] the commit relink marker could not be reset: {error}");
            }
        }
        Ok(unlinked)
    }

    /// Looks for the task of the recent commits that have none. Only when a conversation came into the index since
    /// the last time, because nothing else changes the answer. Returns how many it tied.
    async fn relink_young_commits(
        &self,
        database: &Projects::Database,
        should_continue: &(impl Fn() -> bool + Send + Sync),
    ) -> Result<u64, IndexError> {
        let latest = "SELECT MAX(indexed_at) FROM memory_index_state WHERE corpus = 'conversation'";
        let marker = database.with(|connection| {
            Ok(connection.query_row(latest, [], |row| row.get::<_, Option<String>>(0))?)
        });
        let Ok(marker) = marker.map(Option::unwrap_or_default) else {
            return Ok(0);
        };
        let seen =
            database.with(|connection| RetrievalStore::new(connection).meta(RELINK_MARKER_KEY))?;
        if seen.as_ref() == Some(&marker) {
            return Ok(0);
        }
        let now = js::parse_date(&self.stamps.now(), &self.zone).unwrap_or_default();
        let Ok(unlinked) =
            database.with(|connection| read_unlinked_commits(connection, now - RELINK_WINDOW_MS))
        else {
            return Ok(0);
        };
        let tally = Arc::new(Tally::default());
        let prepare = |connection: &Connection, (doc_id, committed_ms): &(String, f64)| {
            let text: Option<String> = connection
                .prepare_cached(
                    "SELECT text FROM memory_chunks WHERE corpus = 'commit' AND doc_id = ? AND seq = 0",
                )?
                .query_row([doc_id], |row| row.get(0))
                .optional()?;
            let subject = text.as_deref().and_then(|text| text.split('\n').next());
            let store = RetrievalStore::new(connection);
            let task_id = task_of(&store, subject.unwrap_or_default(), *committed_ms)?;
            Ok(task_id.map(|task_id| {
                let (doc_id, tally, stamps) =
                    (doc_id.clone(), Arc::clone(&tally), Arc::clone(&self.stamps));
                PreparedWrite {
                    rows: 2,
                    bytes: 0,
                    write: Box::new(move |connection| {
                        let store = RetrievalStore::new(connection);
                        let linked = store
                            .set_document_task(CORPUS, &doc_id, Some(&task_id))
                            .and_then(|()| mark_linked(connection, &doc_id, true, &stamps.now()));
                        tally.count(linked, || format!("commit {doc_id} failed to relink"));
                        Ok(())
                    }),
                }
            }))
        };
        let label = slice_label!("records:commit-relink");
        // One that was stopped looks again the next time.
        if unlinked.is_empty()
            || self
                .write(database, &unlinked, prepare, label, should_continue)
                .await
        {
            database.with(|connection| {
                RetrievalStore::new(connection).set_meta(RELINK_MARKER_KEY, &marker)
            })?;
        }
        Ok(tally.done())
    }
}

/// How far [`Sweeps::write_commits`] came.
enum Written {
    All,
    /// A commit failed. The others are written.
    Incomplete,
    Stopped,
}

/// Notes in the state of a commit whether it has a task. The time moves too, because the summary of a task is made
/// of its commits, and that is how it hears of them.
fn mark_linked(
    connection: &Connection,
    doc_id: &str,
    linked: bool,
    now: &str,
) -> Result<(), IndexError> {
    connection
        .prepare_cached(
            "UPDATE memory_index_state SET entry_count = ?, indexed_at = ? WHERE corpus = 'commit' AND doc_id = ?",
        )?
        .execute(params![i64::from(linked), now, doc_id])?;
    Ok(())
}

fn read_unlinked_commits(
    connection: &Connection,
    since_ms: i64,
) -> Result<Vec<(String, f64)>, IndexError> {
    let mut statement = connection.prepare(
        "SELECT doc_id, source_mtime_ms FROM memory_index_state
         WHERE corpus = 'commit' AND entry_count = 0 AND source_mtime_ms >= ?",
    )?;
    let commits = statement.query_map([since_ms], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(commits.collect::<Result<_, _>>()?)
}
