//! Keeps the changed files in step with the conversations (`change-indexer.ts`): one document for each
//! conversation, under the same id.
//!
//! It is read again when its conversation was indexed since. A running session is indexed at every turn, so its
//! whole text is read, some passages at a time.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_retrieval_index::retrieval_service::ChangeSweepResult;
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::timed_slices::{PREPARE_BUDGET_MS, time_sync_work};
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use rusqlite::{Connection, OptionalExtension};

use super::record::{
    CHANGE_RECORD_VERSION, ChangedFile, change_record_chunks, changed_files_from_chunk_texts,
    repo_relative_path,
};
use crate::sweep::{Record, Sweeps, Tally, document, slice_label, text_units};

const CORPUS: IndexCorpus = IndexCorpus::Change;
/// How many passages are read at a time.
const CHUNKS_PER_PAGE: usize = 400;

/// The tools of an agent that change files, by the type of its sessions
/// (`agentRegistry.getBySessionType(...).fileChangeTools`). None for an agent that says nothing of them.
pub type FileChangeToolsFor = Arc<dyn Fn(&str) -> Vec<FileChangeTool> + Send + Sync>;

/// Whose files they are, and how they are found in a conversation.
#[derive(Clone)]
pub struct ChangeReader {
    pub tools_for: FileChangeToolsFor,
    pub platform: Platform,
}

struct ConversationState {
    doc_id: String,
    session_id: Option<String>,
    indexed_ms: Option<Number>,
}

/// What one conversation changed.
struct DerivedChange<'state> {
    conversation: &'state ConversationState,
    session_id: Option<String>,
    task_id: Option<String>,
    by_path: IndexMap<String, u64>,
    last_ms: Option<Number>,
}

/// Lets others go first once the time for one piece of work is over.
struct Pause<'clock> {
    clock: &'clock dyn WorkClock,
    started_at: f64,
}

impl<'clock> Pause<'clock> {
    fn new(clock: &'clock dyn WorkClock) -> Self {
        let started_at = clock.now();
        Self { clock, started_at }
    }

    async fn if_spent(&mut self) {
        if self.clock.now() - self.started_at >= PREPARE_BUDGET_MS {
            self.clock.yield_turn().await;
            self.started_at = self.clock.now();
        }
    }
}

impl<Projects: ProjectDatabases> Sweeps<Projects> {
    /// Brings the changed files of a project's sessions up to date (`sweepChangeRecords`). `project_path` is what a
    /// path in the main checkout is cut by. One in a worktree says itself where its repository starts.
    pub async fn sweep_change_records(
        &self,
        project_id: &str,
        project_path: Option<&str>,
        reader: &ChangeReader,
        should_continue: impl Fn() -> bool + Send + Sync,
    ) -> ChangeSweepResult {
        let source_path = format!("change-record-v{CHANGE_RECORD_VERSION}");
        let mut result = ChangeSweepResult::default();
        let Some(database) = self.projects.open(project_id) else {
            tracing::warn!("[retrieval] change sweep could not read the index: it did not open");
            return result;
        };
        let read = database.with(|connection| {
            let conversations = self.read_conversations(connection)?;
            Ok((
                conversations,
                RetrievalStore::new(connection).index_signatures(CORPUS)?,
            ))
        });
        let (mut stale, signatures) = match read {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!("[retrieval] change sweep could not read the index: {error}");
                return result;
            }
        };
        stale.retain(|conversation| {
            !signatures.get(&conversation.doc_id).is_some_and(|known| {
                known.source_path.as_ref() == Some(&source_path)
                    && known.source_mtime_ms == conversation.indexed_ms
            })
        });

        let mut pause = Pause::new(&*self.clock);
        let mut derived = Vec::new();
        for conversation in &stale {
            if !should_continue() {
                return result;
            }
            match self
                .read_change(&database, conversation, project_path, reader, &mut pause)
                .await
            {
                Ok(change) => derived.extend(change),
                Err(error) => tracing::warn!(
                    "[retrieval] session changes for {} failed to read: {error}",
                    conversation.doc_id
                ),
            }
            pause.if_spent().await;
        }

        let written = Arc::new(Tally::default());
        let prepare = |_: &Connection, change: &DerivedChange<'_>| {
            let files = change.by_path.iter().map(|(path, &changes)| ChangedFile {
                path: path.clone(),
                changes,
            });
            let chunks = change_record_chunks(files.collect(), change.last_ms);
            let units = text_units(&chunks);
            let doc_id = &change.conversation.doc_id;
            let mut document = document(CORPUS, doc_id);
            document.session_id.clone_from(&change.session_id);
            document.task_id.clone_from(&change.task_id);
            document.agent_session_id = Some(doc_id.clone());
            // Also written for a session that changed nothing, so that it is not read again and what it had before
            // is gone.
            let record = Record {
                document,
                chunks,
                source_path: source_path.clone(),
                source_mtime_ms: change.conversation.indexed_ms,
                source_size: Number::from(change.by_path.len()),
                entry_count: i64::try_from(change.by_path.len()).unwrap_or(i64::MAX),
            };
            let named = format!("session changes for {doc_id}");
            Ok(Some(record.prepare(units, named, &self.stamps, &written)))
        };
        let label = slice_label!("records:change-slice");
        self.write(&database, &derived, prepare, label, should_continue)
            .await;
        result.indexed = written.done();
        result
    }

    fn read_conversations(
        &self,
        connection: &Connection,
    ) -> Result<Vec<ConversationState>, IndexError> {
        let mut statement = connection.prepare(
            "SELECT doc_id, session_id, indexed_at FROM memory_index_state WHERE corpus = 'conversation'",
        )?;
        let conversations = statement.query_map([], |row| {
            Ok(ConversationState {
                doc_id: row.get(0)?,
                session_id: row.get(1)?,
                indexed_ms: js::parse_date(&row.get::<_, String>(2)?, &self.zone).map(Number::from),
            })
        })?;
        Ok(conversations.collect::<Result<_, _>>()?)
    }

    /// The files one conversation changed. None for one with no text yet.
    async fn read_change<'state>(
        &self,
        database: &Projects::Database,
        conversation: &'state ConversationState,
        project_path: Option<&str>,
        reader: &ChangeReader,
        pause: &mut Pause<'_>,
    ) -> Result<Option<DerivedChange<'state>>, IndexError> {
        let mut counts: IndexMap<String, u64> = IndexMap::new();
        let mut tools = None;
        let mut last = None;
        let mut last_ms: Option<Number> = None;
        loop {
            let after = last.as_ref().map_or(-1, |(seq, _, _)| *seq);
            let page = database.with(|connection| {
                let page = time_sync_work(&self.timer, "records:change-read", || {
                    RetrievalStore::new(connection).chunk_text_page(
                        IndexCorpus::Conversation.as_str(),
                        &conversation.doc_id,
                        after,
                        CHUNKS_PER_PAGE,
                    )
                })?;
                // All of a conversation is from one agent, so the first page says which tools it has.
                if let (None, Some(last)) = (&tools, page.last()) {
                    let session = last
                        .session_id
                        .as_ref()
                        .or(conversation.session_id.as_ref());
                    tools = Some(match session.filter(|session| !session.is_empty()) {
                        Some(session) => tools_of_session(connection, session, reader)?,
                        None => Vec::new(),
                    });
                }
                Ok(page)
            })?;
            let texts = page.iter().map(|chunk| chunk.text.as_str());
            for (path, changes) in
                changed_files_from_chunk_texts(texts, tools.as_deref().unwrap_or_default())
            {
                *counts.entry(path).or_insert(0) += changes;
            }
            for ended in page.iter().filter_map(|chunk| chunk.ts_end) {
                if last_ms.is_none_or(|last| ended.get() > last.get()) {
                    last_ms = Some(ended);
                }
            }
            let is_whole = page.len() == CHUNKS_PER_PAGE;
            if let Some(chunk) = page.into_iter().next_back() {
                last = Some((chunk.seq, chunk.session_id, chunk.task_id));
            }
            if !is_whole {
                break;
            }
            pause.if_spent().await;
        }
        let Some((_, session_id, task_id)) = last else {
            return Ok(None);
        };
        let mut by_path = IndexMap::new();
        for (path, changes) in counts {
            if let Some(path) = repo_relative_path(&path, project_path, reader.platform) {
                *by_path.entry(path).or_insert(0) += changes;
            }
        }
        Ok(Some(DerivedChange {
            conversation,
            session_id: session_id.or_else(|| conversation.session_id.clone()),
            task_id,
            by_path,
            last_ms,
        }))
    }
}

fn tools_of_session(
    connection: &Connection,
    session_id: &str,
    reader: &ChangeReader,
) -> Result<Vec<FileChangeTool>, IndexError> {
    let session_type: Option<String> = connection
        .prepare_cached("SELECT session_type FROM sessions WHERE id = ?")?
        .query_row([session_id], |row| row.get(0))
        .optional()?;
    let session_type = session_type.filter(|session_type| !session_type.is_empty());
    Ok(session_type.map_or_else(Vec::new, |session_type| (reader.tools_for)(&session_type)))
}
