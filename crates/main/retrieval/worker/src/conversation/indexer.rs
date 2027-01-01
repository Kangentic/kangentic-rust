//! Reads the agents' conversations into the index (`conversation-indexer.ts`).
//!
//! A conversation goes on for days, so a read starts where the last one stopped when nothing before that changed.

use std::sync::Arc;

use indexmap::IndexSet;
use kangentic_agent_common::agent::cli::cli_target::{place_from_stored, place_of_record};
use kangentic_agent_core::adapter::{
    AgentAdapter, Conversation, Feature, ParsedSubagentUsage, ParsedTranscript, SubagentUsageTurn,
    WindowRequest,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_database::Stamps;
use kangentic_db_repositories::{CommandTerminalHistoryRepository, SessionRepository};
use kangentic_retrieval_index::search::corpora::{COMMAND_TERMINAL_CORPUS, IndexCorpus};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, document_turn};
use kangentic_retrieval_index::store::timed_slices::time_sync_work;
use kangentic_retrieval_index::store::write_budget::{WorkClock, await_write_turn};
use kangentic_retrieval_index::store::{
    DocumentKey, RetrievalStore, purge_corpora, upsert_document_in_turns,
};
use kangentic_retrieval_index::types::{ChunkInput, CorpusDocumentRef, IndexStateRow};
use kangentic_shared_types::{Number, SessionRecord, StoredCliTarget, TranscriptEntry};
use serde::{Deserialize, Serialize};

use super::chunker::{CHUNKER_VERSION, chunk_transcript};
use super::usage::{
    ConversationUsageStore, SubagentSpawnLink, TURNS_PER_TRANSACTION, TurnUsageInput,
    TurnUsageOwner, turn_spawn_links, turn_usage_records,
};
use crate::agents::WorkerAgents;
use crate::archive::{ArchiveFiles, blocking, is_truncation_note};
use crate::error::{WorkerDatabases, WorkerError, on};
use crate::sha1_hex;

const CORPUS: IndexCorpus = IndexCorpus::Conversation;
const CHUNKER_VERSION_KEY: &str = "chunker_version";
const ORPHAN_PAGE: usize = 20;
/// The conversations one sweep reads. The next sweep reads the rest.
pub const MAX_SESSIONS_PER_SWEEP: usize = 25;
/// The sessions whose subagents one sweep reads.
pub const MAX_SUBAGENT_SESSIONS_PER_SWEEP: usize = 100;
/// What follows a conversation's id in the document that says what was read of its subagents.
pub const SUBAGENT_DOC_SUFFIX: &str = "#subagents";
/// How much of a conversation is parsed at once.
pub const INDEX_WINDOW_BYTES: u64 = 8 * 1024 * 1024;
/// How much before the place a read goes on from has to be as it was.
const RESUME_CHECK_BYTES: u64 = 4096;
const MAX_WINDOWS: usize = 4096;

/// How the read of one conversation went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IndexOutcome {
    Indexed,
    Skipped,
    Unsupported,
    MissingSource,
    Error,
}

impl IndexOutcome {
    /// Whether it cost a sweep something.
    const fn is_work(self) -> bool {
        matches!(self, Self::Indexed | Self::Error | Self::MissingSource)
    }

    const fn status(self) -> &'static str {
        match self {
            Self::Indexed => "ok",
            Self::Skipped => "skipped",
            Self::Unsupported => "unsupported",
            Self::MissingSource => "missing-source",
            Self::Error => "error",
        }
    }
}

/// The file a conversation was read from, as it was then.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceSignature {
    pub path: Option<String>,
    pub modified_ms: Option<Number>,
    pub size: Option<Number>,
}

/// Whether the source changed since it was read.
#[must_use]
pub fn needs_index(state: Option<&IndexStateRow>, signature: &SourceSignature) -> bool {
    state.is_none_or(|state| {
        state.status != IndexOutcome::Unsupported.status()
            && (state.source_path != signature.path
                || state.source_mtime_ms != signature.modified_ms
                || state.source_size != signature.size)
    })
}

/// Where the last window of a read started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowStart {
    offset: u64,
    chunk_count: i64,
    entry_count: i64,
    /// The messages whose usage was counted before it.
    carry: IndexSet<String>,
}

/// [`WindowStart`], and what has to be the same for the next read to go on from there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResumePoint {
    source_path: String,
    /// Of the bytes before the place.
    check_hash: String,
    session_id: String,
    task_id: Option<String>,
    #[serde(flatten)]
    start: WindowStart,
}

/// What a read of a conversation found.
#[derive(Default)]
struct Walked {
    source_path: Option<String>,
    entry_count: i64,
    /// The number of the first piece. Those before it stay as they are.
    from_seq: i64,
    chunks: Vec<ChunkInput>,
    usage_records: Vec<TurnUsageInput>,
    spawn_links: Vec<SubagentSpawnLink>,
    resume_at: Option<WindowStart>,
}

impl Walked {
    fn chunk_count(&self) -> i64 {
        self.from_seq + i64::try_from(self.chunks.len()).unwrap_or(i64::MAX)
    }

    fn collect(&mut self, mut entries: Vec<TranscriptEntry>, spawn_tool_names: &[&str]) {
        entries.retain(|entry| !is_truncation_note(entry));
        self.entry_count += i64::try_from(entries.len()).unwrap_or(i64::MAX);
        for chunk in chunk_transcript(&entries) {
            let seq = self.chunk_count();
            self.chunks.push(ChunkInput { seq, ..chunk });
        }
        self.usage_records.extend(turn_usage_records(&entries));
        self.spawn_links
            .extend(turn_spawn_links(&entries, spawn_tool_names));
    }
}

/// A run of an agent that belongs to no task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OffTaskRun {
    pub session_id: String,
    pub agent_session_id: String,
    pub session_type: String,
    pub cwd: String,
    #[serde(default)]
    pub cli_target: Option<StoredCliTarget>,
    #[serde(default)]
    pub transcript_path: Option<String>,
}

fn reads_transcripts(adapter: &dyn AgentAdapter) -> bool {
    adapter.has(Feature::ParsesTranscript) || adapter.has(Feature::ParsesTranscriptWindow)
}

/// Cuts what was read into pieces on a thread for work that blocks. A window of 8 MB takes a while.
async fn chunked(
    mut walked: Walked,
    collect: impl FnOnce(&mut Walked) + Send + 'static,
) -> Result<Walked, Caught> {
    let done = blocking(move || {
        collect(&mut walked);
        walked
    });
    done.await
        .map_err(|error| Caught::named("Error", &error.to_string()))
}

fn turn_of(turn: SubagentUsageTurn) -> TurnUsageInput {
    TurnUsageInput {
        turn_uuid: turn.turn_uuid,
        ts: turn.ts,
        model: turn.model,
        usage: turn.usage,
        subagent_id: Some(turn.subagent_id),
        agent_type: turn.agent_type,
        spawn_depth: turn.spawn_depth,
        parent_tool_use_id: turn.parent_tool_use_id,
    }
}

fn owner_of(record: &SessionRecord) -> TurnUsageOwner {
    TurnUsageOwner {
        agent_session_id: record.agent_session_id.clone(),
        session_id: Some(record.id.clone()),
        task_id: Some(record.task_id.clone()),
    }
}

#[expect(clippy::cast_precision_loss, reason = "no conversation is that long")]
const fn bytes(bytes: u64) -> Number {
    Number::new(bytes as f64)
}

/// Reads the conversations of the projects into their indexes.
pub struct ConversationIndexer<Databases> {
    pub databases: Arc<Databases>,
    pub agents: WorkerAgents,
    pub files: Arc<dyn ArchiveFiles>,
    pub stamps: Arc<dyn Stamps + Send + Sync>,
    pub clock: Arc<dyn WorkClock>,
    pub timer: SyncWorkTimer,
    /// How much of a conversation is parsed at once.
    pub window_bytes: u64,
}

impl<Databases: WorkerDatabases> ConversationIndexer<Databases> {
    async fn signature_of(
        &self,
        adapter: &dyn AgentAdapter,
        conversation: &Conversation,
    ) -> SourceSignature {
        if conversation.agent_session_id.is_empty() {
            return SourceSignature::default();
        }
        let located = adapter
            .locate_session_history_file(conversation.clone())
            .await
            .ok();
        let Some(path) = located.flatten().filter(|path| !path.is_empty()) else {
            return SourceSignature::default();
        };
        let (files, file) = (Arc::clone(&self.files), path.clone());
        let stat = blocking(move || files.stat(&file))
            .await
            .and_then(|stat| stat)
            .ok();
        SourceSignature {
            path: Some(path),
            modified_ms: stat.map(|stat| Number::new(stat.modified_ms)),
            size: stat.map(|stat| bytes(stat.size)),
        }
    }

    /// The hash of what is before `offset`. None when it cannot be read.
    async fn hash_before(&self, path: &str, offset: u64) -> Option<String> {
        let start = offset.saturating_sub(RESUME_CHECK_BYTES);
        let length = usize::try_from(offset - start).ok()?;
        let (files, path) = (Arc::clone(&self.files), path.to_owned());
        let read = blocking(move || files.read_at(&path, start, length)).await;
        let read = read.and_then(|read| read).ok()?;
        (read.len() == length).then(|| sha1_hex([&read]))
    }

    /// The row that says how a document was read.
    fn state_row(
        &self,
        corpus: &str,
        doc_id: String,
        session_id: Option<&str>,
        signature: &SourceSignature,
        outcome: IndexOutcome,
        counts: (i64, i64),
    ) -> IndexStateRow {
        IndexStateRow {
            corpus: corpus.to_owned(),
            doc_id,
            session_id: session_id.map(str::to_owned),
            source_path: signature.path.clone(),
            source_mtime_ms: signature.modified_ms,
            source_size: signature.size,
            entry_count: counts.0,
            chunk_count: counts.1,
            status: outcome.status().to_owned(),
            indexed_at: self.stamps.now(),
            resume_point: None,
        }
    }

    /// Notes that a session's conversation was not read, and gives the outcome back.
    fn note(
        &self,
        database: &Databases::Database,
        record: &SessionRecord,
        signature: &SourceSignature,
        outcome: IndexOutcome,
    ) -> Result<IndexOutcome, WorkerError> {
        let doc_id = record
            .agent_session_id
            .as_ref()
            .unwrap_or(&record.id)
            .clone();
        let row = self.state_row(
            CORPUS.as_str(),
            doc_id,
            Some(&record.id),
            signature,
            outcome,
            (0, 0),
        );
        database.with(|connection| RetrievalStore::new(connection).set_index_state(&row))?;
        Ok(outcome)
    }

    fn record_of(
        &self,
        database: &Databases::Database,
        session_id: &str,
    ) -> Result<Option<SessionRecord>, WorkerError> {
        on(database, |connection| {
            SessionRepository::new(connection, &*self.stamps).find_by_any_id(session_id)
        })
    }

    /// Where a read can go on, when nothing before that changed.
    async fn usable_resume_point(
        &self,
        database: &Databases::Database,
        record: &SessionRecord,
        state: Option<&IndexStateRow>,
        signature: &SourceSignature,
    ) -> Result<Option<ResumePoint>, WorkerError> {
        let read_well = state.filter(|state| state.status == IndexOutcome::Indexed.status());
        let point = read_well
            .and_then(|state| state.resume_point.as_deref())
            .and_then(|json| serde_json::from_str::<ResumePoint>(json).ok());
        let (Some(point), Some(agent_session_id)) = (point, record.agent_session_id.as_deref())
        else {
            return Ok(None);
        };
        let is_of_the_record = point.session_id == record.id
            && point.task_id.as_deref() == Some(record.task_id.as_str());
        let is_in_the_file = signature.path.as_deref() == Some(point.source_path.as_str())
            && signature
                .size
                .is_some_and(|size| size >= bytes(point.start.offset));
        if !is_of_the_record || !is_in_the_file {
            return Ok(None);
        }
        let kept = database.with(|connection| {
            RetrievalStore::new(connection).document_chunk_count_below(
                CORPUS.as_str(),
                agent_session_id,
                point.start.chunk_count,
            )
        })?;
        if kept != point.start.chunk_count {
            return Ok(None);
        }
        let hash = self
            .hash_before(&point.source_path, point.start.offset)
            .await;
        Ok((hash.as_deref() == Some(point.check_hash.as_str())).then_some(point))
    }

    async fn resume_point_after(
        &self,
        start: Option<WindowStart>,
        source_path: Option<String>,
        record: &SessionRecord,
    ) -> Option<String> {
        let start = start?;
        let source_path = source_path.filter(|path| !path.is_empty())?;
        let check_hash = self.hash_before(&source_path, start.offset).await?;
        let point = ResumePoint {
            source_path,
            check_hash,
            session_id: record.id.clone(),
            task_id: Some(record.task_id.clone()),
            start,
        };
        serde_json::to_string(&point).ok()
    }

    /// Reads one session's conversation, when it changed. Either id of the session names it.
    ///
    /// # Errors
    /// When the index cannot be read or written. A conversation that cannot be read is an outcome.
    pub async fn index_session(
        &self,
        project_id: &str,
        session_id: &str,
    ) -> Result<IndexOutcome, WorkerError> {
        let Ok(database) = self.databases.open_or_fail(project_id) else {
            return Ok(IndexOutcome::Error);
        };
        let Some(record) = self.record_of(&database, session_id)? else {
            return Ok(IndexOutcome::Skipped);
        };
        let nowhere = SourceSignature::default();
        let adapter = self
            .agents
            .of_session(&record.session_type)
            .filter(|adapter| reads_transcripts(*adapter));
        let Some(adapter) = adapter else {
            return self.note(&database, &record, &nowhere, IndexOutcome::Unsupported);
        };
        let Some(agent_session_id) = record.agent_session_id.clone().filter(|id| !id.is_empty())
        else {
            return self.note(&database, &record, &nowhere, IndexOutcome::MissingSource);
        };
        let conversation = Conversation {
            agent_session_id: agent_session_id.clone(),
            cwd: record.cwd.clone(),
            place: place_of_record(record.cli_target.as_deref()),
            reported_path: record.transcript_path.clone(),
        };
        if !self
            .agents
            .places
            .may_read(conversation.place.as_ref())
            .await
        {
            return Ok(IndexOutcome::Skipped);
        }
        let signature = self.signature_of(adapter, &conversation).await;
        let state = database.with(|connection| {
            RetrievalStore::new(connection).index_state(CORPUS.as_str(), &agent_session_id)
        })?;
        if !needs_index(state.as_ref(), &signature) {
            return Ok(IndexOutcome::Skipped);
        }
        let walked = async {
            let resume = self
                .usable_resume_point(&database, &record, state.as_ref(), &signature)
                .await?;
            let start = resume.map(|point| point.start);
            Ok::<_, WorkerError>(self.walk(adapter, &conversation, start).await?)
        };
        let Ok(mut walked) = walked.await else {
            return self.note(&database, &record, &signature, IndexOutcome::Error);
        };
        // Until the row that says how the document was read.
        let _turn = document_turn(&database).await;
        if walked.from_seq > 0 {
            // What had the turn before can have removed the pieces that this read goes on behind.
            let kept = database.with(|connection| {
                let store = RetrievalStore::new(connection);
                store.document_chunk_count_below(
                    CORPUS.as_str(),
                    &agent_session_id,
                    walked.from_seq,
                )
            })?;
            if kept != walked.from_seq {
                let Ok(whole) = self.walk(adapter, &conversation, None).await else {
                    return self.note(&database, &record, &signature, IndexOutcome::Error);
                };
                walked = whole;
            }
        }
        let source = SourceSignature {
            path: walked.source_path.clone().or(signature.path),
            ..signature
        };
        if walked.entry_count == 0 {
            return self.note(&database, &record, &source, IndexOutcome::MissingSource);
        }
        let document = CorpusDocumentRef {
            corpus: CORPUS.as_str().to_owned(),
            doc_id: agent_session_id.clone(),
            session_id: Some(record.id.clone()),
            task_id: Some(record.task_id.clone()),
            agent_session_id: Some(agent_session_id.clone()),
            meta_json: None,
        };
        self.write_pieces(&database, &document, &walked).await?;
        let owner = owner_of(&record);
        let recorded = self.record_usage(
            &database,
            &owner,
            &walked.usage_records,
            &walked.spawn_links,
        );
        if let Err(error) = recorded.await {
            tracing::warn!(
                "[retrieval] turn-usage record failed for session {}: {error}",
                record.id
            );
        }
        let counts = (walked.entry_count, walked.chunk_count());
        let resume_point = self
            .resume_point_after(walked.resume_at, source.path.clone(), &record)
            .await;
        let row = IndexStateRow {
            resume_point,
            ..self.state_row(
                CORPUS.as_str(),
                agent_session_id,
                Some(&record.id),
                &source,
                IndexOutcome::Indexed,
                counts,
            )
        };
        database.with(|connection| RetrievalStore::new(connection).set_index_state(&row))?;
        Ok(IndexOutcome::Indexed)
    }

    /// Writes the pieces of a conversation. What waits, a search above all, goes in between.
    async fn write_pieces(
        &self,
        database: &Databases::Database,
        document: &CorpusDocumentRef,
        walked: &Walked,
    ) -> Result<(), IndexError> {
        let yield_turn = || self.clock.yield_turn();
        let (chunks, from_seq) = (&walked.chunks, walked.from_seq);
        upsert_document_in_turns(
            database,
            document,
            chunks,
            from_seq,
            &*self.stamps,
            yield_turn,
        )
        .await?;
        Ok(())
    }

    /// Writes down what the turns used, also with a turn for others in between.
    async fn record_turns(
        &self,
        database: &Databases::Database,
        owner: &TurnUsageOwner,
        turns: &[TurnUsageInput],
    ) -> Result<(), IndexError> {
        let now = self.stamps.now();
        for batch in turns.chunks(TURNS_PER_TRANSACTION) {
            self.clock.yield_turn().await;
            database.with(|connection| {
                ConversationUsageStore::new(connection).record_turns(owner, batch, &now)
            })?;
        }
        Ok(())
    }

    async fn record_usage(
        &self,
        database: &Databases::Database,
        owner: &TurnUsageOwner,
        turns: &[TurnUsageInput],
        links: &[SubagentSpawnLink],
    ) -> Result<(), IndexError> {
        self.record_turns(database, owner, turns).await?;
        database.with(|connection| {
            ConversationUsageStore::new(connection).record_spawn_links(links, &self.stamps.now())
        })
    }

    /// Reads one conversation of a Command Terminal, when it changed. One nobody typed into leaves the index.
    pub async fn index_command_terminal_conversation(
        &self,
        project_id: &str,
        agent_session_id: &str,
    ) -> IndexOutcome {
        let read = async {
            let database = self.databases.open_or_fail(project_id)?;
            self.read_command_terminal_conversation(&database, agent_session_id)
                .await
        };
        read.await.unwrap_or_else(|error: WorkerError| {
            tracing::warn!(
                "[retrieval] Command Terminal conversation {agent_session_id} failed to index: {error}"
            );
            IndexOutcome::Error
        })
    }

    async fn read_command_terminal_conversation(
        &self,
        database: &Databases::Database,
        agent_session_id: &str,
    ) -> Result<IndexOutcome, WorkerError> {
        let row = on(database, |connection| {
            CommandTerminalHistoryRepository::new(connection, &*self.stamps).get(agent_session_id)
        })?;
        let used =
            |touched_at: &Option<String>| touched_at.as_ref().is_some_and(|at| !at.is_empty());
        let Some(row) = row.filter(|row| used(&row.touched_at)) else {
            let _turn = document_turn(database).await;
            database.with(|connection| {
                RetrievalStore::new(connection)
                    .delete_document(COMMAND_TERMINAL_CORPUS.as_str(), agent_session_id)
            })?;
            return Ok(IndexOutcome::Skipped);
        };
        let note = |signature: &SourceSignature, outcome: IndexOutcome, counts: (i64, i64)| {
            let row = self.state_row(
                COMMAND_TERMINAL_CORPUS.as_str(),
                agent_session_id.to_owned(),
                None,
                signature,
                outcome,
                counts,
            );
            database.with(|connection| RetrievalStore::new(connection).set_index_state(&row))?;
            Ok::<_, WorkerError>(outcome)
        };
        let adapter = self
            .agents
            .named(&row.agent_name)
            .filter(|adapter| reads_transcripts(*adapter));
        let Some(adapter) = adapter else {
            return note(
                &SourceSignature::default(),
                IndexOutcome::Unsupported,
                (0, 0),
            );
        };
        let conversation = Conversation {
            agent_session_id: agent_session_id.to_owned(),
            cwd: row.cwd,
            place: place_of_record(row.cli_target.as_deref()),
            reported_path: None,
        };
        if !self
            .agents
            .places
            .may_read(conversation.place.as_ref())
            .await
        {
            return Ok(IndexOutcome::Skipped);
        }
        let signature = self.signature_of(adapter, &conversation).await;
        let state = database.with(|connection| {
            RetrievalStore::new(connection)
                .index_state(COMMAND_TERMINAL_CORPUS.as_str(), agent_session_id)
        })?;
        if !needs_index(state.as_ref(), &signature) {
            return Ok(IndexOutcome::Skipped);
        }
        let Ok(walked) = self.walk(adapter, &conversation, None).await else {
            return note(&signature, IndexOutcome::Error, (0, 0));
        };
        let source = SourceSignature {
            path: walked.source_path.clone().or(signature.path),
            ..signature
        };
        if walked.entry_count == 0 {
            return note(&source, IndexOutcome::MissingSource, (0, 0));
        }
        let document = CorpusDocumentRef {
            corpus: COMMAND_TERMINAL_CORPUS.as_str().to_owned(),
            doc_id: agent_session_id.to_owned(),
            session_id: None,
            task_id: None,
            agent_session_id: Some(agent_session_id.to_owned()),
            meta_json: None,
        };
        let _turn = document_turn(database).await;
        self.write_pieces(database, &document, &walked).await?;
        note(
            &source,
            IndexOutcome::Indexed,
            (walked.entry_count, walked.chunk_count()),
        )
    }

    /// Reads the Command Terminal conversations that changed, after it dropped those that are gone.
    pub async fn sweep_command_terminal_conversations(
        &self,
        project_id: &str,
        should_continue: &dyn Fn() -> bool,
    ) {
        let swept = self
            .sweep_command_terminals(project_id, should_continue)
            .await;
        if let Err(error) = swept {
            tracing::warn!("[retrieval] Command Terminal sweep of {project_id} stopped: {error}");
        }
    }

    async fn sweep_command_terminals(
        &self,
        project_id: &str,
        should_continue: &dyn Fn() -> bool,
    ) -> Result<(), WorkerError> {
        let database = self.databases.open_or_fail(project_id)?;
        loop {
            if !should_continue() {
                return Ok(());
            }
            let orphans = database.with(|connection| {
                RetrievalStore::new(connection).orphaned_command_terminal_documents(ORPHAN_PAGE)
            })?;
            if orphans.is_empty() {
                break;
            }
            for doc_id in &orphans {
                if !should_continue() {
                    return Ok(());
                }
                self.purge_document(&database, COMMAND_TERMINAL_CORPUS.as_str(), doc_id)
                    .await?;
                await_write_turn(&database, &*self.clock).await;
            }
        }
        let used = on(&database, |connection| {
            CommandTerminalHistoryRepository::new(connection, &*self.stamps).list_used()
        })?;
        let mut parsed = 0;
        for row in used {
            if !should_continue() || parsed >= MAX_SESSIONS_PER_SWEEP {
                return Ok(());
            }
            let outcome = self
                .index_command_terminal_conversation(project_id, &row.agent_session_id)
                .await;
            parsed += usize::from(outcome.is_work());
            self.clock.yield_turn().await;
        }
        Ok(())
    }

    async fn purge_document(
        &self,
        database: &Databases::Database,
        corpus: &str,
        doc_id: &str,
    ) -> Result<(), IndexError> {
        let _turn = document_turn(database).await;
        database.with(|connection| {
            time_sync_work(&self.timer, "index:purge-deleted", || {
                RetrievalStore::new(connection).delete_document(corpus, doc_id)
            })
        })
    }

    /// Writes down what an agent used that worked for no task. Its words are not indexed.
    pub async fn record_off_task_agent_turns(
        &self,
        project_id: &str,
        run: &OffTaskRun,
    ) -> IndexOutcome {
        let Ok(database) = self.databases.open_or_fail(project_id) else {
            return IndexOutcome::Error;
        };
        let adapter = self
            .agents
            .of_session(&run.session_type)
            .filter(|adapter| reads_transcripts(*adapter));
        let Some(adapter) = adapter else {
            return IndexOutcome::Unsupported;
        };
        let conversation = Conversation {
            agent_session_id: run.agent_session_id.clone(),
            cwd: run.cwd.clone(),
            place: run.cli_target.as_ref().and_then(place_from_stored),
            reported_path: run.transcript_path.clone(),
        };
        let recorded = async {
            let walked = self.walk(adapter, &conversation, None).await?;
            if walked.entry_count == 0 {
                return Ok(IndexOutcome::MissingSource);
            }
            let owner = TurnUsageOwner {
                agent_session_id: Some(run.agent_session_id.clone()),
                session_id: Some(run.session_id.clone()),
                task_id: None,
            };
            self.record_turns(&database, &owner, &walked.usage_records)
                .await?;
            Ok(IndexOutcome::Indexed)
        };
        recorded.await.unwrap_or_else(|error: WorkerError| {
            tracing::warn!(
                "[retrieval] off-task agent turn usage failed for session {}: {error}",
                run.session_id
            );
            IndexOutcome::Error
        })
    }

    /// Writes down what the subagents of a session used, when their files changed.
    ///
    /// # Errors
    /// When the index cannot be read or written.
    pub async fn index_subagent_usage(
        &self,
        project_id: &str,
        session_id: &str,
    ) -> Result<IndexOutcome, WorkerError> {
        let Ok(database) = self.databases.open_or_fail(project_id) else {
            return Ok(IndexOutcome::Error);
        };
        let Some(record) = self.record_of(&database, session_id)? else {
            return Ok(IndexOutcome::Skipped);
        };
        let Some(agent_session_id) = record.agent_session_id.clone().filter(|id| !id.is_empty())
        else {
            return Ok(IndexOutcome::Skipped);
        };
        let adapter = self
            .agents
            .of_session(&record.session_type)
            .filter(|adapter| {
                adapter.has(Feature::ParsesSubagentUsage)
                    && adapter.has(Feature::StatsSubagentTranscripts)
            });
        let Some(adapter) = adapter else {
            return Ok(IndexOutcome::Skipped);
        };
        let conversation = Conversation {
            agent_session_id: agent_session_id.clone(),
            cwd: record.cwd.clone(),
            place: place_of_record(record.cli_target.as_deref()),
            reported_path: record.transcript_path.clone(),
        };
        if !self
            .agents
            .places
            .may_read(conversation.place.as_ref())
            .await
        {
            return Ok(IndexOutcome::Skipped);
        }
        let doc_id = format!("{agent_session_id}{SUBAGENT_DOC_SUFFIX}");
        let state = database.with(|connection| {
            RetrievalStore::new(connection).index_state(CORPUS.as_str(), &doc_id)
        })?;
        let signature = adapter
            .stat_subagent_transcripts(&conversation)
            .map_or_else(SourceSignature::default, |stats| SourceSignature {
                path: Some(format!("{doc_id}:{}", stats.file_count.get())),
                modified_ms: Some(stats.max_mtime_ms),
                size: Some(stats.total_size),
            });
        if !needs_index(state.as_ref(), &signature) {
            return Ok(IndexOutcome::Skipped);
        }
        let note = |outcome: IndexOutcome, turns: usize| {
            let turns = i64::try_from(turns).unwrap_or(i64::MAX);
            let row = self.state_row(
                CORPUS.as_str(),
                doc_id.clone(),
                Some(&record.id),
                &signature,
                outcome,
                (turns, 0),
            );
            database.with(|connection| RetrievalStore::new(connection).set_index_state(&row))?;
            Ok(outcome)
        };
        let parsed = match adapter.parse_subagent_usage(conversation) {
            Some(parsed) => parsed.await.ok(),
            None => None,
        };
        let Some(parsed) = parsed else {
            return note(IndexOutcome::Error, 0);
        };
        let ParsedSubagentUsage {
            directory_present,
            complete,
            turns,
            spawn_links,
            ..
        } = parsed;
        if !directory_present {
            return note(IndexOutcome::MissingSource, 0);
        }
        let turns: Vec<TurnUsageInput> = turns.into_iter().map(turn_of).collect();
        let links = spawn_links.into_iter().map(|link| SubagentSpawnLink {
            tool_use_id: link.tool_use_id,
            turn_uuid: link.turn_uuid,
        });
        let links: Vec<SubagentSpawnLink> = links.collect();
        let owner = owner_of(&record);
        if let Err(error) = self.record_usage(&database, &owner, &turns, &links).await {
            tracing::warn!(
                "[retrieval] subagent usage record failed for session {}: {error}",
                record.id
            );
            return note(IndexOutcome::Error, 0);
        }
        // What was read stays. An unfinished read is made again.
        let outcome = if complete {
            IndexOutcome::Indexed
        } else {
            IndexOutcome::Error
        };
        note(outcome, turns.len())
    }

    /// Reads a conversation a window at a time, from `start` on, or whole when its agent has no windows.
    async fn walk(
        &self,
        adapter: &dyn AgentAdapter,
        conversation: &Conversation,
        start: Option<WindowStart>,
    ) -> Result<Walked, Caught> {
        let spawn_tool_names = adapter.facts().subagent_spawn_tools;
        if !adapter.has(Feature::ParsesTranscriptWindow) {
            let mut walked = Walked::default();
            if let Some(parsed) = adapter.parse_transcript(conversation.clone()) {
                let ParsedTranscript {
                    entries,
                    source_path,
                    ..
                } = parsed.await?;
                walked.source_path = source_path;
                walked = chunked(walked, move |walked| {
                    walked.collect(Arc::unwrap_or_clone(entries), spawn_tool_names);
                })
                .await?;
            }
            return Ok(walked);
        }
        let mut next = start.unwrap_or(WindowStart {
            offset: 0,
            chunk_count: 0,
            entry_count: 0,
            carry: IndexSet::new(),
        });
        let mut walked = Walked {
            from_seq: next.chunk_count,
            entry_count: next.entry_count,
            ..Walked::default()
        };
        for _ in 0..MAX_WINDOWS {
            let request = WindowRequest {
                start_byte: next.offset,
                max_bytes: self.window_bytes,
                attributed_message_ids: next.carry.clone(),
            };
            let Some(window) = adapter.parse_transcript_window(conversation.clone(), request)
            else {
                break;
            };
            let window = window.await?;
            walked.source_path = window.source_path.or(walked.source_path);
            let (timer, entries) = (Arc::clone(&self.timer), window.entries);
            walked = chunked(walked, move |walked| {
                time_sync_work(&timer, "index:chunk-window", || {
                    walked.collect(entries, spawn_tool_names);
                });
            })
            .await?;
            if window.next_byte_offset <= next.offset {
                break;
            }
            let after = WindowStart {
                offset: window.next_byte_offset,
                chunk_count: walked.chunk_count(),
                entry_count: walked.entry_count,
                carry: window.attributed_message_ids,
            };
            walked.resume_at = Some(std::mem::replace(&mut next, after));
            if next.offset >= window.total_bytes {
                break;
            }
        }
        Ok(walked)
    }

    /// Drops the documents of sessions that are gone, and says how many. `from_chunks` also finds those the index has
    /// only pieces of.
    pub async fn purge_deleted_sessions(
        &self,
        project_id: &str,
        should_continue: &dyn Fn() -> bool,
        from_chunks: bool,
    ) -> usize {
        let mut removed = 0;
        let Ok(database) = self.databases.open_or_fail(project_id) else {
            return removed;
        };
        while should_continue() {
            let documents = database.with(|connection| {
                let store = RetrievalStore::new(connection);
                let documents = store.deleted_session_documents(ORPHAN_PAGE)?;
                if documents.is_empty() && from_chunks {
                    return store.deleted_session_chunk_documents(ORPHAN_PAGE);
                }
                Ok(documents)
            });
            let Ok(documents) = documents else {
                return removed;
            };
            if documents.is_empty() {
                return removed;
            }
            for DocumentKey { corpus, doc_id } in &documents {
                if !should_continue() {
                    return removed;
                }
                if let Err(error) = self.purge_document(&database, corpus, doc_id).await {
                    tracing::warn!(
                        "[retrieval] a deleted session's {corpus} document {doc_id} failed to remove: {error}"
                    );
                    return removed;
                }
                removed += 1;
                await_write_turn(&database, &*self.clock).await;
            }
        }
        removed
    }

    /// Reads the conversations of a project that changed, the newest session first. It empties the index first when the
    /// pieces were cut another way.
    ///
    /// # Errors
    /// When the index cannot be read or written.
    pub async fn sweep_project(
        &self,
        project_id: &str,
        should_continue: &dyn Fn() -> bool,
    ) -> Result<(), WorkerError> {
        if !should_continue() {
            return Ok(());
        }
        let Ok(database) = self.databases.open_or_fail(project_id) else {
            return Ok(());
        };
        let version = CHUNKER_VERSION.to_string();
        let stored = database
            .with(|connection| RetrievalStore::new(connection).meta(CHUNKER_VERSION_KEY))?;
        if stored.as_deref() != Some(version.as_str()) {
            let corpora = [CORPUS, IndexCorpus::Change, COMMAND_TERMINAL_CORPUS];
            let await_turn = || await_write_turn(&database, &*self.clock);
            let _turn = document_turn(&database).await;
            if !purge_corpora(&database, &corpora, await_turn, should_continue).await? {
                return Ok(());
            }
            database.with(|connection| {
                RetrievalStore::new(connection).set_meta(CHUNKER_VERSION_KEY, &version)
            })?;
        }
        let session_ids: Vec<String> = database.with(|connection| {
            let mut statement = connection.prepare_cached(
                "SELECT id FROM sessions WHERE agent_session_id IS NOT NULL ORDER BY started_at DESC",
            )?;
            let ids = statement.query_map([], |row| row.get(0))?;
            Ok(ids.collect::<Result<_, _>>()?)
        })?;
        let (mut parsed, mut parsed_subagents) = (0, 0);
        for session_id in &session_ids {
            if !should_continue() {
                return Ok(());
            }
            let has_budget = parsed < MAX_SESSIONS_PER_SWEEP;
            let has_subagent_budget = parsed_subagents < MAX_SUBAGENT_SESSIONS_PER_SWEEP;
            if !has_budget && !has_subagent_budget {
                return Ok(());
            }
            if has_budget {
                let outcome = self.index_session(project_id, session_id).await?;
                parsed += usize::from(outcome.is_work());
            }
            if has_subagent_budget {
                let outcome = self.index_subagent_usage(project_id, session_id).await?;
                parsed_subagents += usize::from(outcome.is_work());
            }
            self.clock.yield_turn().await;
        }
        Ok(())
    }
}
