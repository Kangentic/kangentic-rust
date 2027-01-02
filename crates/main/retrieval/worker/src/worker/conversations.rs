//! The reads of conversations (`transcript-methods.ts`): for the viewer, the phones, the tools and the automations.

use std::fmt::Write as _;
use std::sync::Arc;

use kangentic_agent_commands::app::{HistoryAgent, StoredConversation};
use kangentic_agent_commands::retrieval::StructuredTranscript;
use kangentic_agent_commands::{
    ConversationReader, ParsedTranscript, ReadError, SavedConversation, SavedFrom,
    render_structured_transcript,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::place_from_stored;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_core::adapter::{AgentAdapter, Asked, Conversation, Feature, RunTranscript};
use kangentic_agent_core::transcripts::{
    ArchivedConversation, ArchivedPage, CommandTerminalTranscripts, ConversationStore,
    HistoryPageRequest, LocateRequest, PhoneTranscript, ReadFacts, ResolvedTaskTranscript,
    SessionFacts, TranscriptCache, Transcripts, TurnReader,
};
use kangentic_agent_launch::conversation::{CallWindow, format_conversation_tail};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_remote_link::Later;
use kangentic_retrieval_index::remote_targets::{RemoteTargets, adopt_remote_targets};
use kangentic_retrieval_index::store::connection::IndexDatabase;
use kangentic_retrieval_index::worker::calls::RetrievalRequest;
use kangentic_shared_types::{
    ConversationExtent, ConversationSessionMeta, Number, OrUnknown, SessionRecordStatus,
    TranscriptLocateResponse, TranscriptPageDirection, TranscriptPageResponse,
    TranscriptPageUnavailableReason, TranscriptSource, TranscriptTimelineResponse,
    TranscriptUnavailableReason,
};
use serde::Serialize;
use serde_json::{Value, json};

use super::failures;
use super::history_reads::{HistoryReadQueue, NotRead};
use super::methods::{Answered, WorkerHost, answer, unreadable, wire};
use super::phones::{PhoneTranscripts, Phones};
use super::read_again::ReadAgain;
use super::requests::{
    LocateTurn, MobileRelease, MobileSync, ReadFinalReply, ReadLatestTurnMessages,
    ReadOwnerReplies, ReadPage, ReadRecapTail, ReadTaskTranscript, ReadTimeline, ReadToolCounts,
    ReadToolResultTokens, ReadToolResultsWritten, ReadTrail, ReadTranscriptUsage,
    ReadTurnUserMessages, ReadWindow, RunTranscriptRef,
};
use crate::agents::WorkerAgents;
use crate::archive::{ArchiveReader, read_archived_page};
use crate::error::WorkerError;

/// A change goes out alone only while it is at most this part of the entries.
const DELTA_MAX_SHARE: f64 = 0.5;

/// A project's database, for the reader of conversations.
#[derive(Clone)]
struct Store<Database> {
    database: Database,
    archive: ArchiveReader,
}

fn caught(error: &WorkerError) -> Caught {
    let facts = Facts {
        error: failures::caught(error),
        ..Facts::default()
    };
    Caught::new(facts, None)
}

impl<Database: IndexDatabase> ConversationStore for Store<Database> {
    type Database = Database;

    fn database(&self) -> &Database {
        &self.database
    }

    async fn read_archived_conversation(
        &self,
        agent_session_id: &str,
        max_source_bytes: u64,
    ) -> Result<Option<Arc<ArchivedConversation>>, Caught> {
        self.archive
            .conversation(&self.database, agent_session_id, max_source_bytes)
            .await
            .map_err(|error| caught(&error))
    }

    async fn read_archived_page(
        &self,
        agent_session_id: &str,
        direction: TranscriptPageDirection,
        position: u64,
    ) -> Result<Option<ArchivedPage>, Caught> {
        read_archived_page(&self.database, agent_session_id, direction, position)
            .await
            .map_err(|error| caught(&error))
    }
}

/// What a tool's read of a conversation asks.
struct ToolReads<'a, Host> {
    agents: WorkerAgents,
    transcripts: Arc<Transcripts>,
    again: Arc<ReadAgain>,
    archive: ArchiveReader,
    host: &'a Host,
    project_id: Option<String>,
}

impl<Host: WorkerHost> ConversationReader for ToolReads<'_, Host> {
    fn agent(&self, session_type: &str) -> Option<HistoryAgent> {
        let adapter = self.agents.of_session(session_type)?;
        Some(HistoryAgent {
            name: adapter.name().to_owned(),
            display_name: adapter.facts().display_name.to_owned(),
            reads_transcripts: adapter.has(Feature::ParsesTranscript),
        })
    }

    fn parse(
        &self,
        session_type: &str,
        conversation: StoredConversation,
    ) -> Later<Result<ParsedTranscript, ReadError>> {
        let conversation = Conversation {
            agent_session_id: conversation.agent_session_id,
            cwd: conversation.cwd,
            place: conversation.place,
            reported_path: conversation.reported_path,
        };
        let parsing = self
            .agents
            .of_session(session_type)
            .and_then(|adapter| adapter.parse_transcript(conversation.clone()));
        let (again, session_type) = (Arc::clone(&self.again), session_type.to_owned());
        Box::pin(async move {
            let Some(parsing) = parsing else {
                return Ok(ParsedTranscript::default());
            };
            let parsed = again.read(&session_type, conversation, parsing).await?;
            Ok(ParsedTranscript {
                entries: parsed.entries,
                source_path: parsed.source_path,
            })
        })
    }

    fn saved(&self, agent_session_id: &str) -> Later<Result<Option<SavedConversation>, ReadError>> {
        // Opened only now, because most reads find the conversation where the agent keeps it.
        let opened = self.project_id.as_ref().and_then(|id| self.host.open(id));
        let store = opened.map(|database| Store {
            database,
            archive: self.archive.clone(),
        });
        let transcripts = Arc::clone(&self.transcripts);
        let agent_session_id = agent_session_id.to_owned();
        Box::pin(async move {
            let Some(store) = store else {
                return Ok(None);
            };
            let saved = transcripts.read_saved(&store, &agent_session_id).await;
            Ok(saved.map(|saved| SavedConversation {
                entries: saved.entries,
                from: if saved.source == TranscriptSource::Archive {
                    SavedFrom::Archive
                } else {
                    SavedFrom::Index
                },
            }))
        })
    }
}

/// What a task's conversation is, beside its entries.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Meta<'a> {
    session_id: &'a str,
    task_id: &'a str,
    task_title: &'a str,
    agent_name: &'a str,
    started_at: &'a str,
    session_status: &'a OrUnknown<SessionRecordStatus>,
    source: TranscriptSource,
    source_path: Option<&'a str>,
    degraded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    unavailable_reason: Option<TranscriptUnavailableReason>,
    sessions: &'a [ConversationSessionMeta],
    revision: u64,
    archived_agent_name: Option<&'a str>,
    conversations: &'a [ConversationExtent],
}

impl<'a> Meta<'a> {
    fn of(conversation: &'a ResolvedTaskTranscript) -> Self {
        Self {
            session_id: &conversation.record.id,
            task_id: &conversation.record.task_id,
            task_title: &conversation.task_title,
            agent_name: &conversation.agent_name,
            started_at: &conversation.record.started_at,
            session_status: &conversation.record.status,
            source: conversation.source,
            source_path: conversation.source_path.as_deref(),
            degraded: conversation.degraded,
            unavailable_reason: conversation.unavailable_reason,
            sessions: &conversation.sessions,
            revision: conversation.revision,
            archived_agent_name: conversation.archived_agent_name.as_deref(),
            conversations: &conversation.conversations,
        }
    }
}

/// `taskTranscriptJson`: the conversation, or only what changed since the revision the viewer has. It is text, because
/// a long one takes a while to write.
fn task_transcript_json(
    conversation: &ResolvedTaskTranscript,
    known_revision: Option<u64>,
    transcripts: &Transcripts,
) -> serde_json::Result<String> {
    let revision = conversation.revision;
    if known_revision == Some(revision) {
        return Ok(json!({ "unchanged": true, "revision": revision }).to_string());
    }
    let mut json = serde_json::to_string(&Meta::of(conversation))?;
    json.pop();
    let entries = &conversation.entries;
    let task_id = &conversation.record.task_id;
    let base = known_revision
        .filter(|_| !task_id.is_empty())
        .and_then(|known| Some((known, transcripts.entries_at_revision(task_id, known)?)));
    if let Some((base_revision, base)) = base {
        let changed: Vec<usize> = (0..entries.len())
            .filter(|index| {
                base.get(*index).is_none_or(|before| {
                    !Arc::ptr_eq(before, &entries[*index]) && before != &entries[*index]
                })
            })
            .collect();
        #[expect(clippy::cast_precision_loss, reason = "a count of entries")]
        if changed.len() as f64 <= entries.len() as f64 * DELTA_MAX_SHARE {
            let _ = write!(
                json,
                r#","delta":true,"baseRevision":{base_revision},"length":{},"upserts":["#,
                entries.len()
            );
            for (place, index) in changed.into_iter().enumerate() {
                let entry = serde_json::to_string(&*entries[index])?;
                let comma = if place == 0 { "" } else { "," };
                let _ = write!(json, "{comma}[{index},{entry}]");
            }
            json.push_str("]}");
            return Ok(json);
        }
    }
    json.push_str(r#","entries":["#);
    for (index, entry) in entries.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push_str(&serde_json::to_string(&**entry)?);
    }
    json.push_str("]}");
    Ok(json)
}

/// The conversation of a session nobody knows.
fn empty_task_json(session_id: &str) -> String {
    json!({
        "sessionId": session_id,
        "taskId": null,
        "taskTitle": "(unknown task)",
        "agentName": "",
        "startedAt": "",
        "sessionStatus": null,
        "source": "none",
        "sourcePath": null,
        "entries": [],
        "degraded": false,
        "unavailableReason": "file_missing",
        "sessions": [],
        "revision": 0,
    })
    .to_string()
}

/// A position from a request. JavaScript has no other whole numbers.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a cast ends at the limits of the type, and a position is a whole number"
)]
fn position(number: Number) -> u64 {
    number.get() as u64
}

/// Whether, and with what, the queue read.
fn read_in_turn<T>(
    read: Result<Result<T, WorkerError>, NotRead>,
    otherwise: impl FnOnce(NotRead) -> T,
) -> Result<T, WorkerError> {
    read.unwrap_or_else(|why| Ok(otherwise(why)))
}

fn text_of(response: &impl Serialize) -> Result<String, WorkerError> {
    serde_json::to_string(response).map_err(|error| unreadable(&error))
}

/// What an adapter that has no such read answers.
async fn asked<T>(asked: Option<Asked<Option<T>>>) -> Result<Option<T>, WorkerError> {
    match asked {
        Some(asked) => Ok(asked.await?),
        None => Ok(None),
    }
}

/// Reads the conversations of the worker's projects.
pub(super) struct Conversations {
    agents: WorkerAgents,
    transcripts: Arc<Transcripts>,
    /// For the phones.
    command_terminals: CommandTerminalTranscripts,
    /// For the tools.
    again: Arc<ReadAgain>,
    turns: TurnReader,
    archive: ArchiveReader,
    history: HistoryReadQueue,
    phones: Phones,
    platform: Platform,
}

impl Conversations {
    pub(super) fn new(
        agents: WorkerAgents,
        archive: ArchiveReader,
        files: Arc<dyn Files>,
        clock: Arc<dyn Clock>,
        phones: Arc<dyn PhoneTranscripts>,
        platform: Platform,
    ) -> Self {
        let again = Arc::new(ReadAgain::new(Arc::clone(&files), Arc::clone(&clock)));
        let cache = Arc::new(TranscriptCache::new(files));
        let registry = Arc::clone(&agents.registry);
        Self {
            command_terminals: CommandTerminalTranscripts::new(
                Arc::clone(&registry),
                Arc::clone(&cache),
                Arc::clone(&clock),
            ),
            transcripts: Arc::new(Transcripts::new(registry, Arc::clone(&cache), clock)),
            again,
            turns: TurnReader::new(cache),
            agents,
            archive,
            history: HistoryReadQueue::default(),
            phones: Phones::new(phones),
            platform,
        }
    }

    fn adopt(&self, targets: RemoteTargets) {
        adopt_remote_targets(&self.agents, targets);
    }

    fn store<Host: WorkerHost>(
        &self,
        host: &Host,
        project_id: &str,
    ) -> Option<Store<Host::Database>> {
        Some(self.store_in(host.open_or_fail(project_id).ok()?))
    }

    fn store_in<Database>(&self, database: Database) -> Store<Database> {
        Store {
            database,
            archive: self.archive.clone(),
        }
    }

    /// The conversation of the task a session is of.
    async fn of_task<Host: WorkerHost>(
        &self,
        host: &Host,
        project_id: &str,
        session_id: &str,
        task_id: Option<&str>,
    ) -> Result<Option<ResolvedTaskTranscript>, WorkerError> {
        let store = self.store_in(host.open_or_fail(project_id)?);
        Ok(self
            .transcripts
            .resolve_task(&store, session_id, task_id)
            .await?)
    }

    /// The conversation a phone reads: a Command Terminal's own, else the one of the session's task.
    async fn for_phone<Host: WorkerHost>(
        &self,
        host: &Host,
        project_id: &str,
        (session_id, task_id): (&str, Option<&str>),
        command_terminal: Option<&SessionFacts>,
    ) -> Result<Option<PhoneTranscript>, WorkerError> {
        if let Some(facts) = command_terminal {
            return Ok(self.command_terminals.resolve(session_id, facts).await);
        }
        let found = self.of_task(host, project_id, session_id, task_id).await?;
        Ok(found.map(PhoneTranscript::from))
    }

    /// The agent of a live session's conversation, and where that is.
    fn reads_of(
        &self,
        facts: super::requests::TrailFacts,
    ) -> (Option<&dyn AgentAdapter>, ReadFacts) {
        let facts = ReadFacts::from(facts);
        (self.agents.of_session(&facts.session_type), facts)
    }

    fn run_of(&self, run: RunTranscriptRef) -> Option<(&dyn AgentAdapter, RunTranscript)> {
        let adapter = self.agents.named(&run.agent_name)?;
        let transcript = RunTranscript {
            transcript_path: run.transcript_path,
            agent_session_id: run.agent_session_id,
            cwd: run.cwd,
            place: run.cli_target.as_ref().and_then(place_from_stored),
        };
        Some((adapter, transcript))
    }

    /// Answers one of the `transcript.*` methods.
    pub(super) async fn handle<Host: WorkerHost>(
        &self,
        host: &Host,
        method: &str,
        params: Value,
    ) -> Answered {
        match method {
            ReadTaskTranscript::METHOD
            | ReadWindow::METHOD
            | MobileSync::METHOD
            | MobileRelease::METHOD => self.whole(host, method, params).await,
            ReadPage::METHOD | LocateTurn::METHOD | ReadTimeline::METHOD => {
                self.history(host, method, params).await
            }
            ReadTranscriptUsage::METHOD
            | ReadToolCounts::METHOD
            | ReadToolResultTokens::METHOD
            | ReadToolResultsWritten::METHOD => self.run(method, params).await,
            StructuredTranscript::METHOD | ReadRecapTail::METHOD => {
                self.text(host, method, params).await
            }
            _ => self.turn(method, params).await,
        }
    }

    /// A whole conversation: a task's with all its sessions together, or a Command Terminal's for a phone.
    async fn whole<Host: WorkerHost>(&self, host: &Host, method: &str, params: Value) -> Answered {
        match method {
            ReadTaskTranscript::METHOD => {
                answer(params, async |request: ReadTaskTranscript| {
                    self.adopt(request.remote_targets);
                    let (session_id, task_id) = (&request.session_id, request.task_id.as_deref());
                    let found = self
                        .of_task(host, &request.project_id, session_id, task_id)
                        .await?;
                    let Some(found) = found else {
                        return Ok(empty_task_json(session_id));
                    };
                    task_transcript_json(&found, request.known_revision, &self.transcripts)
                        .map_err(|error| unreadable(&error))
                })
                .await
            }
            ReadWindow::METHOD => {
                answer(params, async |request: ReadWindow| {
                    self.adopt(request.remote_targets);
                    let session = (&*request.session_id, request.task_id.as_deref());
                    let terminal = request.command_terminal.as_ref();
                    let found = self
                        .for_phone(host, &request.project_id, session, terminal)
                        .await?;
                    Ok(self
                        .phones
                        .window(found.as_ref(), request.before_index, request.limit))
                })
                .await
            }
            MobileSync::METHOD => {
                answer(params, async |request: MobileSync| {
                    self.adopt(request.remote_targets);
                    let session = (&*request.session_id, request.task_id.as_deref());
                    let terminal = request.command_terminal.as_ref();
                    let read = self.for_phone(host, &request.project_id, session, terminal);
                    self.phones.sync(&request.sync_id, request.mode, read).await
                })
                .await
            }
            _ => {
                answer(params, async |request: MobileRelease| {
                    self.phones.release(&request.sync_id);
                    Ok(())
                })
                .await
            }
        }
    }

    /// The part of a long conversation the viewer does not have. One is read at a time.
    async fn history<Host: WorkerHost>(
        &self,
        host: &Host,
        method: &str,
        params: Value,
    ) -> Answered {
        let not_found = TranscriptPageUnavailableReason::NotFound;
        let transcripts = Arc::clone(&self.transcripts);
        match method {
            ReadPage::METHOD => {
                answer(params, async |request: ReadPage| {
                    self.adopt(request.remote_targets);
                    let Some(store) = self.store(host, &request.project_id) else {
                        return text_of(&TranscriptPageResponse::Unavailable { reason: not_found });
                    };
                    let asked = request.request;
                    let page = HistoryPageRequest {
                        cursor: asked.cursor,
                        position: asked.position.map(position),
                        until_position: asked.until_position.map(position),
                        source_token: asked.source_token,
                        ..HistoryPageRequest::new(asked.conversation_id, asked.direction)
                    };
                    let read =
                        async move { Ok(transcripts.read_history_page(&store, &page).await?) };
                    let read = self.history.run(asked.request_key.as_deref(), read).await;
                    let response = read_in_turn(read, |why| match why {
                        NotRead::Busy => TranscriptPageResponse::Busy,
                        NotRead::Superseded => TranscriptPageResponse::Superseded,
                    })?;
                    text_of(&response)
                })
                .await
            }
            LocateTurn::METHOD => {
                answer(params, async |request: LocateTurn| {
                    self.adopt(request.remote_targets);
                    let Some(store) = self.store(host, &request.project_id) else {
                        return text_of(&TranscriptLocateResponse::NotFound);
                    };
                    let asked = request.request;
                    let turn = LocateRequest {
                        session_id: asked.session_id,
                        turn_uuid: asked.turn_uuid,
                        turn_ts: asked.turn_ts.flatten(),
                        chunk_id: asked.chunk_id.flatten().and_then(Number::as_i64),
                    };
                    let read =
                        async move { Ok(transcripts.locate_history_turn(&store, &turn).await?) };
                    let read = self.history.run(asked.request_key.as_deref(), read).await;
                    let response = read_in_turn(read, |why| match why {
                        NotRead::Busy => TranscriptLocateResponse::Busy,
                        NotRead::Superseded => TranscriptLocateResponse::Superseded,
                    })?;
                    text_of(&response)
                })
                .await
            }
            _ => {
                answer(params, async |request: ReadTimeline| {
                    self.adopt(request.remote_targets);
                    let Some(store) = self.store(host, &request.project_id) else {
                        return Ok(TranscriptTimelineResponse::Unavailable { reason: not_found });
                    };
                    let (key, id) = (request.request.request_key, request.request.conversation_id);
                    let read =
                        async move { Ok(transcripts.read_history_timeline(&store, &id).await?) };
                    let read = self.history.run(key.as_deref(), read).await;
                    read_in_turn(read, |why| match why {
                        NotRead::Busy => TranscriptTimelineResponse::Busy,
                        NotRead::Superseded => TranscriptTimelineResponse::Superseded,
                    })
                })
                .await
            }
        }
    }

    /// The newest turns of one session's conversation.
    async fn turn(&self, method: &str, params: Value) -> Answered {
        match method {
            ReadTrail::METHOD => {
                answer(params, async |request: ReadTrail| {
                    self.adopt(request.remote_targets);
                    let (adapter, facts) = self.reads_of(request.facts);
                    let Some(adapter) = adapter else {
                        let cursor = request.cursor;
                        return Ok(
                            json!({ "previews": [], "cursor": cursor, "usedFallback": false }),
                        );
                    };
                    wire(
                        &self
                            .turns
                            .read_trail(adapter, &facts, request.cursor)
                            .await?,
                    )
                })
                .await
            }
            ReadFinalReply::METHOD => {
                answer(params, async |request: ReadFinalReply| {
                    self.adopt(request.remote_targets);
                    let (adapter, facts) = self.reads_of(request.facts);
                    let Some(adapter) = adapter else {
                        return Ok(Value::Null);
                    };
                    let since = request.since.map(Into::into);
                    wire(
                        &self
                            .turns
                            .read_final_reply(adapter, &facts, since.as_ref())
                            .await?,
                    )
                })
                .await
            }
            ReadTurnUserMessages::METHOD => {
                answer(params, async |request: ReadTurnUserMessages| {
                    self.adopt(request.remote_targets);
                    let (adapter, facts) = self.reads_of(request.facts);
                    let Some(adapter) = adapter else {
                        return Ok(Value::Null);
                    };
                    let since = request.since.map(Into::into);
                    let read = self
                        .turns
                        .read_turn_user_messages(adapter, &facts, since.as_ref());
                    // Nobody can tell what was typed then, which is an answer of its own.
                    wire(&read.await.unwrap_or_default())
                })
                .await
            }
            ReadOwnerReplies::METHOD => {
                answer(params, async |request: ReadOwnerReplies| {
                    self.adopt(request.remote_targets);
                    let (adapter, facts) = self.reads_of(request.facts);
                    let Some(adapter) = adapter else {
                        return Ok(Value::Null);
                    };
                    wire(
                        &self
                            .turns
                            .read_owner_replies(adapter, &facts, &request.marker)
                            .await?,
                    )
                })
                .await
            }
            ReadLatestTurnMessages::METHOD => {
                answer(params, async |request: ReadLatestTurnMessages| {
                    self.adopt(request.remote_targets);
                    let (adapter, facts) = self.reads_of(request.facts);
                    let Some(adapter) = adapter else {
                        return Ok(None);
                    };
                    Ok(self
                        .turns
                        .read_latest_turn_messages(adapter, &facts)
                        .await?)
                })
                .await
            }
            _ => Err(WorkerError::UnknownMethod(method.to_owned())),
        }
    }

    /// A conversation as text for an agent.
    async fn text<Host: WorkerHost>(&self, host: &Host, method: &str, params: Value) -> Answered {
        if method == ReadRecapTail::METHOD {
            return answer(params, async |request: ReadRecapTail| {
                let saved = match self.store(host, &request.project_id) {
                    Some(store) => {
                        self.transcripts
                            .read_saved(&store, &request.agent_session_id)
                            .await
                    }
                    None => None,
                };
                let entries = saved.map(|saved| saved.entries).unwrap_or_default();
                Ok(format_conversation_tail(&entries, request.max_chars))
            })
            .await;
        }
        answer(params, async |request: StructuredTranscript| {
            self.adopt(request.remote_targets);
            let reads = ToolReads {
                agents: self.agents.clone(),
                transcripts: Arc::clone(&self.transcripts),
                again: Arc::clone(&self.again),
                archive: self.archive.clone(),
                host,
                project_id: request.project_id.filter(|id| !id.is_empty()),
            };
            render_structured_transcript(&request.request, &reads, self.platform)
                .await
                .map_err(|error| match error.downcast::<Caught>() {
                    Ok(error) => WorkerError::Adapter(*error),
                    Err(error) => WorkerError::Read(error.to_string()),
                })
        })
        .await
    }

    /// What one run of an agent used, by its own conversation.
    async fn run(&self, method: &str, params: Value) -> Answered {
        match method {
            ReadTranscriptUsage::METHOD => {
                answer(params, async |request: ReadTranscriptUsage| {
                    let run = self.run_of(request.run);
                    asked(run.and_then(|(adapter, run)| adapter.transcript_usage(run))).await
                })
                .await
            }
            ReadToolCounts::METHOD => {
                answer(params, async |request: ReadToolCounts| {
                    let window = window_of(request.since_ms, request.until_ms);
                    let run = self.run_of(request.run);
                    asked(
                        run.and_then(|(adapter, run)| adapter.transcript_tool_counts(run, window)),
                    )
                    .await
                })
                .await
            }
            ReadToolResultTokens::METHOD => {
                answer(params, async |request: ReadToolResultTokens| {
                    let window = window_of(request.since_ms, request.until_ms);
                    let run = self.run_of(request.run);
                    asked(run.and_then(|(adapter, run)| {
                        adapter.transcript_tool_result_tokens(run, window)
                    }))
                    .await
                })
                .await
            }
            _ => {
                answer(params, async |request: ReadToolResultsWritten| {
                    let run = self.run_of(request.run);
                    let written = run.and_then(|(adapter, run)| {
                        adapter.transcript_tool_results_written(run, &request.tool_use_id)
                    });
                    asked(written).await
                })
                .await
            }
        }
    }
}

fn window_of(since_ms: Option<Number>, until_ms: Option<Number>) -> CallWindow {
    CallWindow {
        since_ms: since_ms.map(Number::get),
        until_ms: until_ms.map(Number::get),
    }
}
