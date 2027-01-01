//! The work on a project's database that reads no conversation (`index-methods.ts`): emptying the index for a rebuild,
//! cutting old transcripts into rows, and moving the vectors to the table with smaller blocks.

use std::fmt::Write as _;

use kangentic_config::outside::SyncWorkTimer;
use kangentic_database::write_transaction;
use kangentic_retrieval_embedder::summary::store::SummaryStore;
use kangentic_retrieval_index::retrieval_service::{ConvertedTranscripts, RebuiltIndex};
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError};
use kangentic_retrieval_index::store::index_builds::{
    BuiltIndex, QuietGateTiming, QuietWait, build_missing_indexes_when_quiet,
};
use kangentic_retrieval_index::store::vec::{has_vec_support, vec_layout};
use kangentic_retrieval_index::store::write_budget::{WorkClock, await_write_turn};
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, SummaryChoice};
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{WorkerDatabases, WorkerError, on};

/// The most characters of an old transcript one row gets.
const LEGACY_PIECE_CHARS: usize = 64 * 1024;

/// How many vectors are copied in one transaction.
const VEC_COPY_BATCH: usize = 16;

#[expect(clippy::cast_precision_loss, reason = "a count of rows or bytes")]
fn count_of(count: usize) -> Number {
    Number::new(count as f64)
}

/// A count as `SQLite` keeps it.
fn units_of(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

/// `index.rebuild`: forgets what was indexed, so that the sweeps do it again. A project that cannot be reset is left
/// out.
pub fn rebuild(
    databases: &impl WorkerDatabases,
    project_ids: &[String],
    choice: Option<&SummaryChoice>,
) -> RebuiltIndex {
    let mut to_rewrite = 0;
    let mut reset = Vec::new();
    for project_id in project_ids {
        let done = databases.open_or_fail(project_id).and_then(|database| {
            let marked = database.with(|connection| {
                RetrievalStore::new(connection).reset_index_state()?;
                choice.map_or(Ok(0), |choice| {
                    SummaryStore::new(connection).mark_for_rewrite(choice)
                })
            });
            Ok(marked?)
        });
        match done {
            Ok(marked) => {
                to_rewrite += marked;
                reset.push(project_id.clone());
            }
            Err(error) => {
                tracing::warn!("[retrieval] rebuild could not reset project={project_id}: {error}");
            }
        }
    }
    RebuiltIndex {
        summaries_to_rewrite: count_of(to_rewrite),
        reset,
    }
}

/// `index.rebuildPlan`: how many summaries such a rebuild would have written again.
pub fn plan_rebuild(
    databases: &impl WorkerDatabases,
    project_ids: &[String],
    choice: &SummaryChoice,
) -> Number {
    let mut to_rewrite = 0;
    for project_id in project_ids {
        let counted = databases.open_or_fail(project_id).and_then(|database| {
            let counted = database
                .with(|connection| SummaryStore::new(connection).count_not_written_with(choice));
            Ok(counted?)
        });
        match counted {
            Ok(count) => to_rewrite += count,
            Err(error) => {
                tracing::warn!(
                    "[retrieval] rebuild plan could not read project={project_id}: {error}"
                );
            }
        }
    }
    Number::from(to_rewrite)
}

/// Where each row's piece of the text begins and ends. No piece ends within an emoji.
fn legacy_pieces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let (mut start, mut units) = (0, 0);
    for (at, character) in text.char_indices() {
        if units + character.len_utf16() > LEGACY_PIECE_CHARS {
            pieces.push(&text[start..at]);
            (start, units) = (at, 0);
        }
        units += character.len_utf16();
    }
    if start < text.len() {
        pieces.push(&text[start..]);
    }
    pieces
}

fn has_session(connection: &Connection, session_id: &str) -> rusqlite::Result<bool> {
    connection
        .prepare_cached("SELECT 1 FROM sessions WHERE id = ?")?
        .exists([session_id])
}

/// Whether the project has the tables the pieces and their progress go to.
fn can_hold_pieces(connection: &Connection) -> rusqlite::Result<bool> {
    let sql = "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('session_transcript_chunks', 'memory_meta')";
    let found: i64 = connection.query_row(sql, [], |row| row.get(0))?;
    Ok(found == 2)
}

struct LegacyTranscript {
    text: String,
    created_at: Value,
    updated_at: Value,
}

fn read_legacy(
    connection: &Connection,
    session_id: &str,
) -> rusqlite::Result<Option<LegacyTranscript>> {
    let sql =
        "SELECT transcript, created_at, updated_at FROM session_transcripts WHERE session_id = ?";
    connection
        .query_row(sql, [session_id], |row| {
            let text = match row.get_ref(0)? {
                ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
                    String::from_utf8_lossy(bytes).into_owned()
                }
                _ => row.get(0)?,
            };
            Ok(LegacyTranscript {
                text,
                created_at: row.get(1)?,
                updated_at: row.get(2)?,
            })
        })
        .optional()
}

/// How far the pieces of one transcript are written. It survives the worker.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Progress {
    /// The number of the first piece's row.
    base: i64,
    written: usize,
}

impl Progress {
    fn save(self, connection: &Connection, key: &str) -> rusqlite::Result<()> {
        let sql = "INSERT INTO memory_meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value";
        let Self { base, written } = self;
        let value = format!(r#"{{"base":{base},"written":{written}}}"#);
        connection
            .prepare_cached(sql)?
            .execute([key, value.as_str()])?;
        Ok(())
    }

    /// What was saved. The first time the pieces get the numbers before the rows there are, because they are older.
    fn load(
        connection: &Connection,
        key: &str,
        session_id: &str,
        count: usize,
    ) -> Result<Self, WorkerError> {
        let saved: Option<String> = connection
            .query_row(
                "SELECT value FROM memory_meta WHERE key = ?",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(saved) = saved {
            return serde_json::from_str(&saved)
                .map_err(|error| WorkerError::Read(error.to_string()));
        }
        let sql = "SELECT MIN(seq) FROM session_transcript_chunks WHERE session_id = ?";
        let lowest: Option<i64> = connection.query_row(sql, [session_id], |row| row.get(0))?;
        let progress = Self {
            base: lowest.unwrap_or(0).min(0) - units_of(count),
            written: 0,
        };
        write_transaction(connection, |connection| progress.save(connection, key))?;
        Ok(progress)
    }
}

/// The conversions of older transcripts, one after the other.
pub struct LegacyTranscripts<'a, Databases> {
    pub databases: &'a Databases,
    pub clock: &'a dyn WorkClock,
    /// Whether the job may go on.
    pub should_continue: &'a (dyn Fn() -> bool + Send + Sync),
    pub is_closed: &'a (dyn Fn(&str) -> bool + Send + Sync),
}

impl<Databases: WorkerDatabases> LegacyTranscripts<'_, Databases> {
    /// The project that has the session, when this one does not.
    fn home_of(
        &self,
        session_id: &str,
        others: &[String],
    ) -> Option<(String, Databases::Database)> {
        others.iter().find_map(|other_id| {
            let database = self.databases.open(other_id)?;
            let is_home = database.with(|connection| {
                Ok(has_session(connection, session_id)? && can_hold_pieces(connection)?)
            });
            // A project that cannot be read is not the one.
            is_home
                .unwrap_or(false)
                .then(|| (other_id.clone(), database))
        })
    }

    /// `transcripts.convertLegacy`: turns each transcript that is one text into rows, and moves one that is in the
    /// wrong project to its own. A transcript that was begun goes on where it stopped.
    ///
    /// # Errors
    /// When a database does not answer.
    pub async fn convert(
        &self,
        project_id: &str,
        other_project_ids: &[String],
    ) -> Result<ConvertedTranscripts, WorkerError> {
        let mut result = ConvertedTranscripts::default();
        let Some(source) = self.databases.open(project_id) else {
            return Ok(result);
        };
        let mut bytes = 0;
        while (self.should_continue)() {
            let next = source.with(|connection| {
                let sql = "SELECT session_id FROM session_transcripts ORDER BY session_id LIMIT 1";
                Ok(connection
                    .query_row(sql, [], |row| row.get::<_, String>(0))
                    .optional()?)
            })?;
            let Some(session_id) = next else { break };
            let is_here = source.with(|connection| Ok(has_session(connection, &session_id)?))?;
            let home = if is_here {
                None
            } else {
                self.home_of(&session_id, other_project_ids)
            };
            let is_moved = home.is_some();
            let (target_id, target) = match &home {
                Some((id, database)) => (id.as_str(), database),
                None => (project_id, &source),
            };
            let legacy = source.with(|connection| Ok(read_legacy(connection, &session_id)?))?;
            let Some(legacy) = legacy else { continue };
            let progress_key = format!("transcript_legacy:{project_id}:{session_id}");
            if !self
                .write_pieces(target_id, target, &session_id, &legacy, &progress_key)
                .await?
            {
                break;
            }
            source.with(|connection| {
                write_transaction(connection, |connection| {
                    let sql = "DELETE FROM session_transcripts WHERE session_id = ?";
                    connection.execute(sql, [&session_id])?;
                    Ok::<_, IndexError>(())
                })
            })?;
            target.with(|connection| {
                write_transaction(connection, |connection| {
                    connection.execute("DELETE FROM memory_meta WHERE key = ?", [&progress_key])?;
                    Ok::<_, IndexError>(())
                })
            })?;
            result.converted += 1;
            result.moved += u64::from(is_moved);
            bytes += legacy.text.len();
            result.bytes = count_of(bytes);
            await_write_turn(&source, self.clock).await;
        }
        Ok(result)
    }

    /// Writes the pieces that are missing, each in a transaction of its own. False when it was stopped.
    async fn write_pieces(
        &self,
        target_id: &str,
        target: &Databases::Database,
        session_id: &str,
        legacy: &LegacyTranscript,
        progress_key: &str,
    ) -> Result<bool, WorkerError> {
        let pieces = legacy_pieces(&legacy.text);
        let may_go_on = || (self.should_continue)() && !(self.is_closed)(target_id);
        let mut progress = on(target, |connection| {
            Progress::load(connection, progress_key, session_id, pieces.len())
        })?;
        while let Some(piece) = pieces.get(progress.written).filter(|_| may_go_on()) {
            let is_last = progress.written + 1 == pieces.len();
            let created_at = if is_last {
                &legacy.updated_at
            } else {
                &legacy.created_at
            };
            let row = progress.base + units_of(progress.written);
            progress.written += 1;
            target.with(|connection| {
                write_transaction(connection, |connection| {
                    let sql = "INSERT INTO session_transcript_chunks (session_id, seq, chars, bytes, created_at, text) VALUES (?, ?, ?, ?, ?, ?)";
                    connection.prepare_cached(sql)?.execute(params![
                        session_id,
                        row,
                        units_of(js::length(piece)),
                        units_of(piece.len()),
                        created_at,
                        piece
                    ])?;
                    progress.save(connection, progress_key)?;
                    Ok::<_, IndexError>(())
                })
            })?;
            await_write_turn(target, self.clock).await;
        }
        Ok(progress.written >= pieces.len() && may_go_on())
    }
}

/// What a move of the vectors did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigratedVecLayout {
    pub copied: usize,
    /// Whether the new table is used from now on.
    pub switched: bool,
    pub freed_blocks: usize,
}

/// `vec.migrateLayout`: copies the vectors of the conversations to the new table, switches to it, and frees the old
/// one. Each step is short, so the job can be stopped and goes on the next time.
///
/// # Errors
/// When the database does not answer.
pub async fn migrate_vec_layout(
    databases: &impl WorkerDatabases,
    project_id: &str,
    clock: &dyn WorkClock,
    should_continue: impl Fn() -> bool,
) -> Result<MigratedVecLayout, WorkerError> {
    let mut result = MigratedVecLayout::default();
    let Some(database) = databases.open(project_id) else {
        return Ok(result);
    };
    if !database.with(|connection| Ok(has_vec_support(connection)))? {
        return Ok(result);
    }
    let started = clock.now();
    database.with(|connection| RetrievalStore::new(connection).begin_conversation_vec_copy())?;
    loop {
        if !should_continue() {
            return Ok(result);
        }
        let covered = database.with(|connection| {
            RetrievalStore::new(connection).copy_conversation_vec_batch(VEC_COPY_BATCH)
        })?;
        if covered == 0 {
            break;
        }
        result.copied += covered;
        await_write_turn(&database, clock).await;
    }
    if should_continue() {
        result.switched = database.with(|connection| {
            let is_copying = vec_layout(connection).copy_target.is_some();
            if is_copying {
                RetrievalStore::new(connection).finish_conversation_vec_copy()?;
            }
            Ok(is_copying)
        })?;
    }
    while should_continue()
        && database.with(|connection| {
            RetrievalStore::new(connection).free_legacy_conversation_vec_step()
        })?
    {
        result.freed_blocks += 1;
        await_write_turn(&database, clock).await;
    }
    if result.copied > 0 || result.freed_blocks > 0 {
        tracing::info!(
            "[retrieval] conversation vectors moved to chunk size 128: {} copied, {} old blocks freed, {} ms",
            result.copied,
            result.freed_blocks,
            js::round(clock.now() - started)
        );
    }
    Ok(result)
}

/// Why an index was built then, as the app is told.
#[must_use]
pub fn after_of(index: &BuiltIndex) -> &'static str {
    if index.after == QuietWait::Quiet {
        "quiet"
    } else {
        "cap"
    }
}

/// `index.buildWhenQuiet`: builds the missing indexes of large tables once nobody writes. Nothing is built for a
/// project that does not open.
///
/// # Errors
/// When the database does not answer.
pub async fn build_indexes_when_quiet(
    databases: &impl WorkerDatabases,
    project_id: &str,
    clock: &dyn WorkClock,
    timer: &SyncWorkTimer,
    should_continue: impl Fn() -> bool,
) -> Result<Vec<BuiltIndex>, WorkerError> {
    let Some(database) = databases.open(project_id) else {
        return Ok(Vec::new());
    };
    let built = build_missing_indexes_when_quiet(
        &database,
        clock,
        should_continue,
        QuietGateTiming::default(),
        timer,
    )
    .await?;
    for index in &built {
        let mut line = format!(
            "[retrieval] built {} for project {project_id} in {} ms, ",
            index.name,
            Number::new(index.ms)
        );
        // Writing to a text cannot fail.
        let _ = line.write_str(if index.after == QuietWait::Quiet {
            "once no other writer had committed for 2 s"
        } else {
            "after the 10 minute wait for quiet ran out"
        });
        tracing::info!("{line}");
    }
    Ok(built)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_never_ends_within_an_emoji() {
        assert!(legacy_pieces("").is_empty());
        let full = "a".repeat(LEGACY_PIECE_CHARS);
        assert_eq!(legacy_pieces(&full), [full.as_str()]);
        let text = format!("{}😀b", "a".repeat(LEGACY_PIECE_CHARS - 1));
        let pieces = legacy_pieces(&text);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[1], "😀b");
    }
}
