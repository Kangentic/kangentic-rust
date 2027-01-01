//! Keeps the conversations after the agents delete their own files (`transcript-archive.ts`).
//!
//! A conversation is read a window at a time, and each window is one row: its entries as JSON, compressed, in pieces that
//! are small enough for one short write. The next walk starts at the last row, which is written again because the
//! conversation went on in it.

use std::io;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::agent::cli::cli_target::place_of_record;
use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_agent_launch::disk::Disk;
use kangentic_database::{Stamps, write_transaction};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError};
use kangentic_retrieval_index::store::write_budget::{WorkClock, await_write_turn};
use kangentic_shared_domain::js;
use kangentic_shared_types::{OrUnknown, TranscriptEntry, TranscriptSystemSubtype};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

use crate::agents::{Conversation, ParsedTranscriptWindow, WindowRequest, WorkerAgents};
use crate::error::{WorkerDatabases, WorkerError};
use crate::{json, sha1_hex};

mod read;

pub use read::{
    ArchiveReader, ArchivedConversation, ArchivedPage, archive_row_line_start, read_archived_page,
};

const BROTLI_QUALITY: i32 = 9;
const PIECE_BYTES: usize = 48 * 1024;
const DELETES_PER_TRANSACTION: usize = 64;
/// How much before the place a walk goes on from has to be as it was.
const CHECK_BYTES: u64 = 4096;
const MAX_WINDOWS: usize = 4096;

/// How the archive of one conversation went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveOutcome {
    Archived,
    Unchanged,
    MissingSource,
    Unsupported,
    Skipped,
    Error,
}

impl ArchiveOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Archived => "archived",
            Self::Unchanged => "unchanged",
            Self::MissingSource => "missing-source",
            Self::Unsupported => "unsupported",
            Self::Skipped => "skipped",
            Self::Error => "error",
        }
    }
}

/// What a walk over a project did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArchiveSweep {
    pub archived: usize,
    pub purged: usize,
}

/// Runs work that blocks on a thread for it.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(io::Error::other)
}

/// A size or a position, as `SQLite` has it.
fn as_stored(bytes: u64) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

/// The other way round. Less than nothing is nothing.
fn as_bytes(stored: i64) -> u64 {
    u64::try_from(stored).unwrap_or_default()
}

/// `agentSessionId.slice(0, 8)`, for the log.
fn short_id(agent_session_id: &str) -> &str {
    js::first_units(agent_session_id, 8)
}

fn has_archive_tables(connection: &Connection) -> rusqlite::Result<bool> {
    let found: i64 = connection
        .prepare_cached(
            "SELECT COUNT(*) AS found FROM sqlite_master
             WHERE type = 'table' AND name IN ('transcript_archive_state', 'transcript_archive_rows')",
        )?
        .query_row([], |row| row.get(0))?;
    Ok(found == 2)
}

/// A conversation, and the newest session that had it.
struct ArchiveTarget {
    session_id: String,
    session_type: String,
    conversation: Conversation,
}

impl ArchiveTarget {
    fn read(row: &Row<'_>) -> rusqlite::Result<Option<Self>> {
        let Some(agent_session_id) = row.get::<_, Option<String>>("agent_session_id")? else {
            return Ok(None);
        };
        let cli_target: Option<String> = row.get("cli_target")?;
        Ok(Some(Self {
            session_id: row.get("id")?,
            session_type: row.get("session_type")?,
            conversation: Conversation {
                agent_session_id,
                cwd: row.get("cwd")?,
                place: place_of_record(cli_target.as_deref()),
                reported_path: row.get("transcript_path")?,
            },
        }))
    }

    fn agent_session_id(&self) -> &str {
        &self.conversation.agent_session_id
    }
}

/// How large the source is, and when it was changed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceStat {
    pub size: u64,
    /// `stat.mtimeMs`
    pub modified_ms: f64,
}

/// The agents' own files. The calls block, as the disk does.
pub trait ArchiveFiles: Send + Sync {
    /// # Errors
    /// When there is no such file.
    fn stat(&self, path: &str) -> io::Result<SourceStat>;

    /// The `length` bytes from `position` on, or fewer only where the file ends.
    ///
    /// # Errors
    /// When they cannot be read.
    fn read_at(&self, path: &str, position: u64, length: usize) -> io::Result<Vec<u8>>;
}

impl ArchiveFiles for SystemFiles {
    fn stat(&self, path: &str) -> io::Result<SourceStat> {
        const NS_PER_SECOND: i128 = 1_000_000_000;
        let stat = Files::stat(self, path)?;
        // Worked out as Node does: the Electron app wrote the same column.
        let seconds = stat.modified_ns.div_euclid(NS_PER_SECOND);
        let rest = stat.modified_ns.rem_euclid(NS_PER_SECOND);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a JavaScript number is one as well"
        )]
        let modified_ms = seconds as f64 * 1000.0 + rest as f64 / 1_000_000.0;
        Ok(SourceStat {
            size: stat.size,
            modified_ms,
        })
    }

    fn read_at(&self, path: &str, position: u64, length: usize) -> io::Result<Vec<u8>> {
        Disk::open(self, path)?.read_at(position, length)
    }
}

/// What the archive knows of a conversation's source.
struct ArchiveState {
    source_path: Option<String>,
    resume_offset: u64,
    check_hash: Option<String>,
    carry: Option<String>,
    source_size: Option<i64>,
    source_modified_ms: Option<f64>,
}

impl ArchiveState {
    fn of(connection: &Connection, agent_session_id: &str) -> rusqlite::Result<Option<Self>> {
        connection
            .prepare_cached(
                "SELECT source_path, resume_offset, check_hash, carry, source_size, source_mtime_ms
                 FROM transcript_archive_state WHERE agent_session_id = ?",
            )?
            .query_row([agent_session_id], |row| {
                Ok(Self {
                    source_path: row.get("source_path")?,
                    resume_offset: as_bytes(row.get("resume_offset")?),
                    check_hash: row.get("check_hash")?,
                    carry: row.get("carry")?,
                    source_size: row.get("source_size")?,
                    source_modified_ms: row.get("source_mtime_ms")?,
                })
            })
            .optional()
    }

    fn is_of(&self, source_path: &str) -> bool {
        self.source_path.as_deref() == Some(source_path)
    }

    fn is_unchanged_since(&self, source_path: &str, stat: SourceStat) -> bool {
        let is_as_old = self.source_modified_ms == Some(stat.modified_ms);
        self.is_of(source_path) && self.source_size == Some(as_stored(stat.size)) && is_as_old
    }
}

/// Where a walk starts, and the messages whose usage was counted before that.
#[derive(Clone, Default)]
struct WalkPoint {
    offset: u64,
    carry: IndexSet<String>,
}

/// The messages a state carries. A list that cannot be read is none.
fn parse_carry(raw: Option<&str>) -> IndexSet<String> {
    let values: Vec<Value> = raw
        .and_then(|raw| json::parse(raw).ok())
        .unwrap_or_default();
    let ids = values.into_iter().filter_map(|value| match value {
        Value::String(id) => Some(id),
        _ => None,
    });
    ids.collect()
}

pub(crate) fn is_truncation_note(entry: &TranscriptEntry) -> bool {
    matches!(
        entry,
        TranscriptEntry::System {
            subtype: OrUnknown::Known(TranscriptSystemSubtype::Truncated),
            ..
        }
    )
}

/// Archives the conversations of the projects.
pub struct TranscriptArchive<Databases> {
    pub databases: Databases,
    pub agents: WorkerAgents,
    pub files: Arc<dyn ArchiveFiles>,
    /// How much of a conversation one row holds.
    pub window_bytes: u64,
    pub stamps: Arc<dyn Stamps>,
    pub clock: Arc<dyn WorkClock>,
    /// Forgets what was purged.
    pub reader: ArchiveReader,
}

impl<Databases: WorkerDatabases> TranscriptArchive<Databases> {
    /// Archives the conversation of a session, which either of its ids names.
    ///
    /// # Errors
    /// When the database does not say which conversation that is. What fails after that is an outcome.
    pub async fn archive_session(
        &self,
        project_id: &str,
        session_id: &str,
    ) -> Result<ArchiveOutcome, WorkerError> {
        let database = match self.open(project_id) {
            Ok(Some(database)) => database,
            Ok(None) => return Ok(ArchiveOutcome::Skipped),
            Err(_) => return Ok(ArchiveOutcome::Error),
        };
        let target = database.with(|connection| {
            let target = connection
                .prepare_cached(
                    "SELECT id, agent_session_id, session_type, cwd, cli_target,
                            COALESCE(transcript_path, (
                              SELECT older.transcript_path FROM sessions older
                              WHERE older.agent_session_id = sessions.agent_session_id
                                AND older.transcript_path IS NOT NULL
                              ORDER BY older.started_at DESC LIMIT 1
                            )) AS transcript_path
                     FROM sessions WHERE id = ? OR agent_session_id = ? ORDER BY started_at DESC LIMIT 1",
                )?
                .query_row([session_id, session_id], ArchiveTarget::read)
                .optional()?;
            Ok(target.flatten())
        })?;
        let Some(target) = target.filter(|target| !target.agent_session_id().is_empty()) else {
            return Ok(ArchiveOutcome::Skipped);
        };
        let outcome = self.archive_conversation(&database, &target).await;
        Ok(outcome.unwrap_or_else(|error| {
            warn_failed(&target, &error);
            ArchiveOutcome::Error
        }))
    }

    /// Deletes what no session has any more, then archives each conversation that went on, the one that changed first
    /// before the others. It stops as soon as `should_continue` says so.
    ///
    /// # Errors
    /// When the database does not answer.
    pub async fn sweep(
        &self,
        project_id: &str,
        should_continue: &dyn Fn() -> bool,
    ) -> Result<ArchiveSweep, WorkerError> {
        let mut result = ArchiveSweep::default();
        let Ok(Some(database)) = self.open(project_id) else {
            return Ok(result);
        };
        result.purged = self.purge_orphans(&database, should_continue).await?;
        if !should_continue() {
            return Ok(result);
        }
        let mut behind: Vec<(ArchiveTarget, f64)> = Vec::new();
        for target in database.with(newest_per_conversation)? {
            if !should_continue() {
                return Ok(result);
            }
            let Some((source_path, stat)) = self.source_of(&target).await else {
                continue;
            };
            if !should_continue() {
                return Ok(result);
            }
            let state = database
                .with(|connection| Ok(ArchiveState::of(connection, target.agent_session_id())?))?;
            if !state.is_some_and(|state| state.is_unchanged_since(&source_path, stat)) {
                behind.push((target, stat.modified_ms));
            }
        }
        behind.sort_by(|(_, left), (_, right)| left.total_cmp(right));
        for (target, _) in &behind {
            if !should_continue() {
                return Ok(result);
            }
            match self.archive_conversation(&database, target).await {
                Ok(ArchiveOutcome::Archived) => result.archived += 1,
                Ok(_) => {}
                Err(error) => warn_failed(target, &error),
            }
            self.clock.yield_turn().await;
        }
        Ok(result)
    }

    /// Where the conversation is, for a walk that looks at each.
    async fn source_of(&self, target: &ArchiveTarget) -> Option<(String, SourceStat)> {
        if !self.agents.reads_windows(&target.session_type) {
            return None;
        }
        let place = target.conversation.place.as_ref();
        if !self.agents.places.may_read(place).await {
            return None;
        }
        self.locate(target).await
    }

    async fn locate(&self, target: &ArchiveTarget) -> Option<(String, SourceStat)> {
        let located = self
            .agents
            .locate(&target.session_type, &target.conversation)
            .await;
        let source_path = located.filter(|path| !path.is_empty())?;
        let (files, path) = (Arc::clone(&self.files), source_path.clone());
        let stat = blocking(move || files.stat(&path))
            .await
            .and_then(|stat| stat)
            .ok()?;
        Some((source_path, stat))
    }

    /// Deletes the conversations no session names, and says how many.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub async fn purge_orphans(
        &self,
        database: &Databases::Database,
        should_continue: &dyn Fn() -> bool,
    ) -> Result<usize, WorkerError> {
        let orphans: Vec<String> = database.with(|connection| {
            let mut statement = connection.prepare_cached(
                "SELECT agent_session_id FROM transcript_archive_state
                 WHERE agent_session_id NOT IN (SELECT agent_session_id FROM sessions WHERE agent_session_id IS NOT NULL)
                 UNION
                 SELECT DISTINCT agent_session_id FROM transcript_archive_rows
                 WHERE agent_session_id NOT IN (SELECT agent_session_id FROM sessions WHERE agent_session_id IS NOT NULL)",
            )?;
            let rows = statement.query_map([], |row| row.get(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })?;
        let mut purged = 0;
        for agent_session_id in &orphans {
            if !should_continue() {
                return Ok(purged);
            }
            self.delete_rows(database, agent_session_id, 0, should_continue)
                .await?;
            if !should_continue() {
                return Ok(purged);
            }
            database.with(|connection| {
                write_transaction(connection, |connection| {
                    connection.execute(
                        "DELETE FROM transcript_archive_state WHERE agent_session_id = ?",
                        [agent_session_id],
                    )
                })?;
                self.reader.forget(connection, agent_session_id);
                Ok(())
            })?;
            purged += 1;
            await_write_turn(database, &*self.clock).await;
        }
        Ok(purged)
    }

    async fn archive_conversation(
        &self,
        database: &Databases::Database,
        target: &ArchiveTarget,
    ) -> Result<ArchiveOutcome, WorkerError> {
        if !self.agents.reads_windows(&target.session_type) {
            return Ok(ArchiveOutcome::Unsupported);
        }
        let place = target.conversation.place.as_ref();
        if !self.agents.places.may_read(place).await {
            return Ok(ArchiveOutcome::Skipped);
        }
        let Some((source_path, stat)) = self.locate(target).await else {
            return Ok(ArchiveOutcome::MissingSource);
        };
        let agent_session_id = target.agent_session_id();
        let state =
            database.with(|connection| Ok(ArchiveState::of(connection, agent_session_id)?))?;
        if let Some(state) = &state
            && state.is_unchanged_since(&source_path, stat)
        {
            return Ok(ArchiveOutcome::Unchanged);
        }

        let mut start = WalkPoint::default();
        if let Some(state) = &state
            && state.is_of(&source_path)
            && state.resume_offset > 0
            && state.resume_offset <= stat.size
        {
            let hash = self.hash_before(&source_path, state.resume_offset).await?;
            if Some(hash) == state.check_hash {
                start.offset = state.resume_offset;
                start.carry = parse_carry(state.carry.as_deref());
            }
        }

        let mut replaced = false;
        let has_state = state.is_some();
        let walked = async {
            let from = start.offset;
            let last = self.walk(database, target, start, &mut replaced).await?;
            if !replaced && from == 0 && has_state {
                self.note_source(database, target, &source_path, stat)?;
                return Ok(ArchiveOutcome::Unchanged);
            }
            let check_hash = self.hash_before(&source_path, last.offset).await?;
            self.write_state(database, target, &source_path, stat, &last, &check_hash)?;
            Ok(ArchiveOutcome::Archived)
        };
        let walked: Result<ArchiveOutcome, WorkerError> = walked.await;
        match walked {
            Err(error) if replaced => {
                // Some rows are new, so what was read before is stale.
                self.count_revision(database, agent_session_id)?;
                Err(error)
            }
            Ok(ArchiveOutcome::Archived) if !replaced => Ok(ArchiveOutcome::Unchanged),
            walked => walked,
        }
    }

    /// Reads the conversation from `start` on, and writes a row for each window with something in it. The last row's
    /// start is where the next walk goes on.
    async fn walk(
        &self,
        database: &Databases::Database,
        target: &ArchiveTarget,
        start: WalkPoint,
        replaced: &mut bool,
    ) -> Result<WalkPoint, WorkerError> {
        let agent_session_id = target.agent_session_id();
        let from = start.offset;
        let mut last = start.clone();
        let mut next = start;
        for _ in 0..MAX_WINDOWS {
            let window = WindowRequest {
                start_byte: next.offset,
                max_bytes: self.window_bytes,
                attributed_message_ids: next.carry.clone(),
            };
            let ParsedTranscriptWindow {
                mut entries,
                next_byte_offset,
                total_bytes,
                attributed_message_ids,
                ..
            } = self
                .agents
                .read_window(&target.session_type, &target.conversation, window)
                .await?;
            entries.retain(|entry| !is_truncation_note(entry));
            if !entries.is_empty() {
                if !*replaced {
                    self.delete_rows(database, agent_session_id, from, &|| true)
                        .await?;
                    *replaced = true;
                }
                self.write_row(
                    database,
                    agent_session_id,
                    next.offset,
                    next_byte_offset,
                    entries,
                )
                .await?;
            }
            last = next;
            if next_byte_offset <= last.offset || next_byte_offset >= total_bytes {
                break;
            }
            next = WalkPoint {
                offset: next_byte_offset,
                carry: attributed_message_ids,
            };
        }
        Ok(last)
    }

    /// The source changed, and still has nothing to archive.
    fn note_source(
        &self,
        database: &Databases::Database,
        target: &ArchiveTarget,
        source_path: &str,
        stat: SourceStat,
    ) -> Result<(), IndexError> {
        database.with(|connection| {
            write_transaction(connection, |connection| {
                connection.execute(
                    "UPDATE transcript_archive_state
                     SET source_path = ?, source_size = ?, source_mtime_ms = ?, updated_at = ?
                     WHERE agent_session_id = ?",
                    params![
                        source_path,
                        as_stored(stat.size),
                        stat.modified_ms,
                        self.stamps.now(),
                        target.agent_session_id()
                    ],
                )
            })?;
            Ok(())
        })
    }

    fn write_state(
        &self,
        database: &Databases::Database,
        target: &ArchiveTarget,
        source_path: &str,
        stat: SourceStat,
        last: &WalkPoint,
        check_hash: &str,
    ) -> Result<(), IndexError> {
        let carry: Value = last.carry.iter().map(String::as_str).collect();
        database.with(|connection| {
            write_transaction(connection, |connection| {
                connection.execute(
                    "INSERT INTO transcript_archive_state
                       (agent_session_id, session_id, source_path, resume_offset, check_hash, carry, source_size,
                        source_mtime_ms, revision, updated_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, ?)
                     ON CONFLICT(agent_session_id) DO UPDATE SET
                       session_id = excluded.session_id,
                       source_path = excluded.source_path,
                       resume_offset = excluded.resume_offset,
                       check_hash = excluded.check_hash,
                       carry = excluded.carry,
                       source_size = excluded.source_size,
                       source_mtime_ms = excluded.source_mtime_ms,
                       revision = transcript_archive_state.revision + 1,
                       updated_at = excluded.updated_at",
                    params![
                        target.agent_session_id(),
                        target.session_id,
                        source_path,
                        as_stored(last.offset),
                        check_hash,
                        carry.to_string(),
                        as_stored(stat.size),
                        stat.modified_ms,
                        self.stamps.now(),
                    ],
                )
            })?;
            Ok(())
        })
    }

    fn count_revision(
        &self,
        database: &Databases::Database,
        agent_session_id: &str,
    ) -> Result<(), IndexError> {
        database.with(|connection| {
            write_transaction(connection, |connection| {
                connection.execute(
                    "UPDATE transcript_archive_state SET revision = revision + 1 WHERE agent_session_id = ?",
                    [agent_session_id],
                )
            })?;
            Ok(())
        })
    }

    async fn write_row(
        &self,
        database: &Databases::Database,
        agent_session_id: &str,
        row_start: u64,
        source_end: u64,
        entries: Vec<TranscriptEntry>,
    ) -> Result<(), WorkerError> {
        let entry_count = entries.len() as u64;
        let payload = blocking(move || compressed(&entries)).await??;
        // Something compressed is never empty, so there is a piece.
        let piece_count = payload.len().div_ceil(PIECE_BYTES) as u64;
        for (piece, slice) in (0_i64..).zip(payload.chunks(PIECE_BYTES)) {
            database.with(|connection| {
                write_transaction(connection, |connection| {
                    connection
                        .prepare_cached(
                            "INSERT OR REPLACE INTO transcript_archive_rows
                               (agent_session_id, row_start, piece, piece_count, source_end, entry_count, payload)
                             VALUES (?, ?, ?, ?, ?, ?, ?)",
                        )?
                        .execute(params![
                            agent_session_id,
                            as_stored(row_start),
                            piece,
                            as_stored(piece_count),
                            as_stored(source_end),
                            as_stored(entry_count),
                            slice,
                        ])
                })?;
                Ok(())
            })?;
            await_write_turn(database, &*self.clock).await;
        }
        Ok(())
    }

    async fn delete_rows(
        &self,
        database: &Databases::Database,
        agent_session_id: &str,
        from: u64,
        should_continue: &dyn Fn() -> bool,
    ) -> Result<(), WorkerError> {
        let sql = format!(
            "DELETE FROM transcript_archive_rows WHERE rowid IN (
               SELECT rowid FROM transcript_archive_rows WHERE agent_session_id = ? AND row_start >= ?
               LIMIT {DELETES_PER_TRANSACTION}
             )"
        );
        loop {
            let deleted = database.with(|connection| {
                Ok(write_transaction(connection, |connection| {
                    connection
                        .prepare_cached(&sql)?
                        .execute(params![agent_session_id, as_stored(from)])
                })?)
            })?;
            if deleted < DELETES_PER_TRANSACTION {
                return Ok(());
            }
            await_write_turn(database, &*self.clock).await;
            if !should_continue() {
                return Ok(());
            }
        }
    }

    /// What the source has right before a position. While that is the same, all before it is taken to be.
    async fn hash_before(&self, source_path: &str, offset: u64) -> Result<String, WorkerError> {
        let length = CHECK_BYTES.min(offset);
        let (files, path) = (Arc::clone(&self.files), source_path.to_owned());
        let read = blocking(move || {
            // It counts as zeros where the file is shorter by now.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "it is no more than CHECK_BYTES"
            )]
            let length = length as usize;
            let mut bytes = if length > 0 {
                files.read_at(&path, offset - length as u64, length)?
            } else {
                Vec::new()
            };
            bytes.resize(length, 0);
            Ok::<_, io::Error>(bytes)
        });
        Ok(sha1_hex([read.await??]))
    }

    /// The project's database, when it has an archive.
    fn open(&self, project_id: &str) -> Result<Option<Databases::Database>, WorkerError> {
        let database = self.databases.open_or_fail(project_id)?;
        let has_tables = database.with(|connection| Ok(has_archive_tables(connection)?))?;
        Ok(has_tables.then_some(database))
    }
}

fn warn_failed(target: &ArchiveTarget, error: &WorkerError) {
    let id = short_id(target.agent_session_id());
    tracing::warn!("[retrieval] archive of {id} failed: {error}");
}

/// Each conversation with its newest session, the newest first. A path an older session was told stands in for one the
/// newest has not.
fn newest_per_conversation(connection: &Connection) -> Result<Vec<ArchiveTarget>, IndexError> {
    let mut statement = connection.prepare_cached(
        "SELECT id, agent_session_id, session_type, cwd, cli_target, transcript_path FROM sessions
         WHERE agent_session_id IS NOT NULL ORDER BY started_at DESC",
    )?;
    let mut newest: IndexMap<String, ArchiveTarget> = IndexMap::new();
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let Some(target) = ArchiveTarget::read(row)? else {
            continue;
        };
        if let Some(newer) = newest.get_mut(target.agent_session_id()) {
            let reported = &mut newer.conversation.reported_path;
            *reported = reported.take().or(target.conversation.reported_path);
        } else {
            newest.insert(target.agent_session_id().to_owned(), target);
        }
    }
    Ok(newest.into_values().collect())
}

fn compressed(entries: &[TranscriptEntry]) -> io::Result<Vec<u8>> {
    let json = serde_json::to_vec(entries)?;
    let params = brotli::enc::BrotliEncoderParams {
        quality: BROTLI_QUALITY,
        ..Default::default()
    };
    let mut payload = Vec::new();
    brotli::BrotliCompress(&mut json.as_slice(), &mut payload, &params)?;
    Ok(payload)
}
