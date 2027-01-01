//! `transcript-service.ts`, for one session: the agent's own file, else the archive, else the search index.

use std::sync::{Arc, Mutex, Weak};

use kangentic_agent_common::agent::cli::cli_target::place_of_record;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_launch::conversation::{
    JsonlCursor, TruncatedHistory, prepend_truncation_marker,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::SessionRepository;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::IndexDatabase;
use kangentic_retrieval_index::types::StoredChunk;
use kangentic_shared_types::{
    ConversationExtent, Number, SessionRecord, TranscriptBlock, TranscriptEarlierHistory,
    TranscriptEntry, TranscriptSource, TranscriptSystemSubtype, TranscriptUnavailableReason,
};
use kangentic_workflows::{AgentRecordInput, workflow_agent_session_record};
use rusqlite::{Connection, OptionalExtension};

use super::cache::{TranscriptCache, clamp_span, truncate_entries};
use super::history::Timelines;
use super::stitch::{STITCH_MEMO_BYTE_BUDGET, Stitches};
use super::{ArchivedConversation, ConversationStore, Entries, TranscriptError, number};
use crate::adapter::{AgentAdapter, Conversation, Feature};
use crate::lock;
use crate::registry::AgentRegistry;

pub(super) const UNKNOWN_TASK: &str = "(unknown task)";

/// The record a conversation is found by.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptRecord {
    pub record: SessionRecord,
    /// Names the workflow, for the conversation of a workflow's own agent.
    pub title: Option<String>,
}

/// One session's conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTranscript {
    pub record: SessionRecord,
    pub task_title: String,
    pub agent_name: String,
    pub source: TranscriptSource,
    pub source_path: Option<String>,
    pub entries: Entries,
    /// Only the texts were kept, and not what they were part of.
    pub degraded: bool,
    pub unavailable_reason: Option<TranscriptUnavailableReason>,
    /// `None` when there is nothing to page through.
    pub extent: Option<ConversationExtent>,
}

/// What the app kept of a conversation whose file is gone.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedConversation {
    pub entries: Entries,
    /// [`TranscriptSource::Archive`] or [`TranscriptSource::Index`].
    pub source: TranscriptSource,
    /// The archive only.
    pub total_position: Option<Number>,
}

/// Reads whole conversations. The search worker has one.
pub struct Transcripts {
    pub(super) registry: Arc<AgentRegistry>,
    pub(super) cache: Arc<TranscriptCache>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) stitches: Mutex<Stitches>,
    pub(super) timelines: Mutex<Timelines>,
    /// What each archived read is shown as, for as long as someone holds the read. A poll then gets the same list.
    shown_archives: Mutex<Vec<(Weak<ArchivedConversation>, Entries)>>,
}

impl Transcripts {
    #[must_use]
    pub fn new(
        registry: Arc<AgentRegistry>,
        cache: Arc<TranscriptCache>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self::with_stitch_budget(registry, cache, clock, STITCH_MEMO_BYTE_BUDGET)
    }

    /// For a test that keeps less: `setStitchMemoBudgetForTests`.
    #[must_use]
    pub fn with_stitch_budget(
        registry: Arc<AgentRegistry>,
        cache: Arc<TranscriptCache>,
        clock: Arc<dyn Clock>,
        byte_budget: u64,
    ) -> Self {
        Self {
            registry,
            cache,
            clock,
            stitches: Mutex::new(Stitches::new(byte_budget)),
            timelines: Mutex::default(),
            shown_archives: Mutex::default(),
        }
    }

    /// `findTranscriptRecord(db, anyId)`: by the id of a session, by the agent's own id for one, or by that of a
    /// workflow's agent, which has no session.
    ///
    /// # Errors
    ///
    /// When the sessions cannot be read.
    pub fn find_record(
        &self,
        database: &impl IndexDatabase,
        any_id: &str,
    ) -> Result<Option<TranscriptRecord>, TranscriptError> {
        let found = database.with(|connection| {
            Ok(SessionRepository::new(connection, &SystemStamps).find_by_any_id(any_id))
        })??;
        if let Some(record) = found {
            return Ok(Some(TranscriptRecord {
                record,
                title: None,
            }));
        }
        // A database without the table has no workflow.
        let workflow = database.with(|connection| Ok(workflow_agent(connection, any_id)?));
        let Ok(Some(workflow)) = workflow else {
            return Ok(None);
        };
        let adapter = workflow
            .agent_name
            .as_deref()
            .and_then(|name| self.registry.get(name));
        let (Some(adapter), Some(cwd)) = (adapter, workflow.cwd.filter(|cwd| !cwd.is_empty()))
        else {
            return Ok(None);
        };
        Ok(Some(TranscriptRecord {
            title: Some(format!("Workflow agent: {}", workflow.title)),
            record: workflow_agent_session_record(AgentRecordInput {
                agent_session_id: workflow.agent_session_id,
                session_type: adapter.facts().session_type.to_owned(),
                cwd,
                started_at: workflow.created_at,
                cli_target: workflow.cli_target,
            }),
        }))
    }

    /// `resolveSessionTranscript(db, sessionId)`. `None` when no record has the id.
    ///
    /// # Errors
    ///
    /// When the project's database cannot be read. A file that cannot be is one that is gone.
    pub async fn resolve_session<Store: ConversationStore>(
        &self,
        store: &Store,
        session_id: &str,
    ) -> Result<Option<ResolvedTranscript>, TranscriptError> {
        let Some(TranscriptRecord { record, title }) =
            self.find_record(store.database(), session_id)?
        else {
            return Ok(None);
        };
        let task_title = title_of_task(store.database(), &record.task_id)?;
        let adapter = self.registry.get_by_session_type(&record.session_type);
        let mut resolved = ResolvedTranscript {
            task_title: title.unwrap_or(task_title),
            agent_name: agent_name(adapter.map(AsRef::as_ref), &record.session_type),
            source: TranscriptSource::None,
            source_path: None,
            entries: Entries::default(),
            degraded: false,
            unavailable_reason: None,
            extent: None,
            record,
        };
        let record = &resolved.record;
        let parses = adapter.is_some_and(|adapter| adapter.has(Feature::ParsesTranscript));
        let agent_session_id = record.agent_session_id.clone().filter(|id| !id.is_empty());
        let conversation = agent_session_id.map(|agent_session_id| Conversation {
            agent_session_id,
            cwd: record.cwd.clone(),
            place: place_of_record(record.cli_target.as_deref()),
            reported_path: record.transcript_path.clone(),
        });
        let parse = adapter.zip(conversation).and_then(|(adapter, asked)| {
            Some((
                asked.agent_session_id.clone(),
                adapter.parse_transcript(asked)?,
            ))
        });
        let is_parsed = parse.is_some();
        let mut saved_id = record
            .agent_session_id
            .clone()
            .unwrap_or_else(|| record.id.clone());
        if let Some((agent_session_id, parse)) = parse {
            let session_type = record.session_type.clone();
            match self
                .cache
                .get(&session_type, &agent_session_id, || parse)
                .await
            {
                Ok(read) => {
                    resolved.source_path = read.source_path;
                    if !read.entries.is_empty() {
                        resolved.source = TranscriptSource::Live;
                        resolved.extent = Some(extent_of(
                            adapter.map(AsRef::as_ref),
                            agent_session_id,
                            &read.entries,
                            read.total_position.unwrap_or(Number::ZERO),
                            adapter
                                .is_some_and(|adapter| adapter.has(Feature::ReadsTranscriptPage)),
                        ));
                        resolved.entries = read.entries;
                        return Ok(Some(resolved));
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        "transcript live-parse failed for session {agent_session_id}: {error}"
                    );
                }
            }
            saved_id = agent_session_id;
        }
        match self.read_saved(store, &saved_id).await {
            Some(saved) => {
                resolved.source = saved.source;
                resolved.degraded = saved.source == TranscriptSource::Index;
                if saved.source == TranscriptSource::Archive {
                    let total = saved.total_position.unwrap_or(Number::ZERO);
                    let adapter = adapter.map(AsRef::as_ref);
                    resolved.extent =
                        Some(extent_of(adapter, saved_id, &saved.entries, total, true));
                }
                resolved.entries = saved.entries;
            }
            None => {
                resolved.unavailable_reason = Some(if is_parsed {
                    TranscriptUnavailableReason::FileMissing
                } else if parses {
                    TranscriptUnavailableReason::NoAgentSessionId
                } else {
                    TranscriptUnavailableReason::UnsupportedAgent
                });
            }
        }
        Ok(Some(resolved))
    }

    /// `readSavedConversation(db, agentSessionId)`: from the archive, else the texts in the search index.
    pub async fn read_saved<Store: ConversationStore>(
        &self,
        store: &Store,
        agent_session_id: &str,
    ) -> Option<SavedConversation> {
        let archived = store
            .read_archived_conversation(agent_session_id, self.cache.window_bytes())
            .await
            .unwrap_or_else(|error| {
                tracing::warn!("transcript archive read failed for {agent_session_id}: {error}");
                None
            });
        if let Some(archived) = archived.filter(|archived| !archived.entries.is_empty()) {
            return Some(SavedConversation {
                entries: self.shown_archive(&archived, agent_session_id),
                source: TranscriptSource::Archive,
                total_position: Some(number(archived.total_bytes)),
            });
        }
        // Without the tables of the index there is nothing to fall back on.
        let chunks = store
            .database()
            .with(|connection| {
                RetrievalStore::new(connection).chunks_for_doc("conversation", agent_session_id)
            })
            .unwrap_or_default();
        (!chunks.is_empty()).then(|| SavedConversation {
            entries: Arc::new(chunks.into_iter().map(entry_of_chunk).collect()),
            source: TranscriptSource::Index,
            total_position: None,
        })
    }

    /// `archivedDisplayEntries(archived, agentSessionId)`: with the notice for what comes before, and long texts cut.
    fn shown_archive(
        &self,
        archived: &Arc<ArchivedConversation>,
        agent_session_id: &str,
    ) -> Entries {
        let mut shown = lock(&self.shown_archives);
        shown.retain(|(read, _)| read.strong_count() > 0);
        if let Some((_, entries)) = shown
            .iter()
            .find(|(read, _)| read.as_ptr() == Arc::as_ptr(archived))
        {
            return Arc::clone(entries);
        }
        let mut entries = truncate_entries(Arc::clone(&archived.entries));
        if archived.starts_at > 0 {
            let history = TruncatedHistory {
                conversation_id: agent_session_id.to_owned(),
                cursor: JsonlCursor {
                    byte: archived.starts_at,
                    line: None,
                }
                .encode(),
            };
            let (starts_at, total) = (archived.starts_at, archived.total_bytes);
            let rest = Arc::unwrap_or_clone(entries);
            entries = Arc::new(prepend_truncation_marker(
                rest,
                starts_at,
                total,
                Some(&history),
            ));
        }
        shown.push((Arc::downgrade(archived), Arc::clone(&entries)));
        entries
    }
}

pub(super) fn agent_name(adapter: Option<&dyn AgentAdapter>, session_type: &str) -> String {
    let name = adapter.map_or(session_type, |adapter| adapter.facts().display_name);
    name.to_owned()
}

pub(super) fn title_of_task(
    database: &impl IndexDatabase,
    task_id: &str,
) -> Result<String, TranscriptError> {
    let title = database.with(|connection| {
        let mut statement = connection.prepare_cached("SELECT title FROM tasks WHERE id = ?")?;
        Ok(statement
            .query_row([task_id], |row| row.get(0))
            .optional()?)
    })?;
    Ok(title.unwrap_or_else(|| UNKNOWN_TASK.to_owned()))
}

struct WorkflowAgent {
    title: String,
    agent_name: Option<String>,
    agent_session_id: String,
    cwd: Option<String>,
    cli_target: Option<String>,
    created_at: String,
}

fn workflow_agent(
    connection: &Connection,
    agent_session_id: &str,
) -> rusqlite::Result<Option<WorkflowAgent>> {
    let mut statement = connection.prepare_cached(
        "SELECT title, agent_name, agent_session_id, agent_cwd, agent_cli_target, created_at \
         FROM workflows WHERE agent_session_id = ?",
    )?;
    statement
        .query_row([agent_session_id], |row| {
            Ok(WorkflowAgent {
                title: row.get(0)?,
                agent_name: row.get(1)?,
                agent_session_id: row.get(2)?,
                cwd: row.get(3)?,
                cli_target: row.get(4)?,
                created_at: row.get(5)?,
            })
        })
        .optional()
}

/// The place in the source the entries start at: 0 when they are the whole conversation.
fn tail_start(entries: &[TranscriptEntry]) -> Number {
    earlier_history(entries).map_or(Number::ZERO, |history| history.position)
}

/// What the notice at the start of a shortened conversation says of the part that was left out.
pub(super) fn earlier_history(entries: &[TranscriptEntry]) -> Option<&TranscriptEarlierHistory> {
    entries.iter().find_map(|entry| match entry {
        TranscriptEntry::System {
            subtype,
            earlier_history,
            ..
        } if *subtype == TranscriptSystemSubtype::Truncated => earlier_history.as_ref(),
        _ => None,
    })
}

fn extent_of(
    adapter: Option<&dyn AgentAdapter>,
    conversation_id: String,
    entries: &[TranscriptEntry],
    total_position: Number,
    pageable: bool,
) -> ConversationExtent {
    ConversationExtent {
        conversation_id,
        total_position,
        tail_start_position: tail_start(entries),
        pageable,
        has_timestamps: adapter.is_none_or(|adapter| adapter.facts().transcript_has_timestamps),
    }
}

/// A text of the index as an entry. The index does not keep what the text was part of.
fn entry_of_chunk(chunk: StoredChunk) -> TranscriptEntry {
    let uuid = chunk
        .turn_uuid_start
        .unwrap_or_else(|| format!("chunk-{}", chunk.id));
    let ts = chunk.ts_start.unwrap_or(Number::ZERO);
    let text = clamp_span(&chunk.text).into_owned();
    match chunk.role.as_str() {
        "user" => TranscriptEntry::User {
            uuid,
            ts,
            ts_precision: None,
            text,
            origin: None,
            interrupt: None,
        },
        "tool_result" => TranscriptEntry::ToolResult {
            uuid,
            ts,
            ts_precision: None,
            tool_use_id: String::new(),
            content: text,
            is_error: None,
            approval: None,
            plan: None,
            answers: None,
            origin: None,
        },
        "system" => TranscriptEntry::System {
            uuid,
            ts,
            ts_precision: None,
            subtype: TranscriptSystemSubtype::Command.into(),
            text,
            origin: None,
            earlier_history: None,
        },
        // The agent's, and a mix of several.
        _ => TranscriptEntry::Assistant {
            uuid,
            ts,
            ts_precision: None,
            model: None,
            agent_name: None,
            usage: None,
            blocks: vec![TranscriptBlock::Text { text }],
            origin: None,
        },
    }
}
