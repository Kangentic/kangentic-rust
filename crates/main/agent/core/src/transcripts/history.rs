//! `transcript-history.ts`: the part of a long conversation the viewer does not have, one page at a time.
//!
//! The search worker runs these one after another.

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::place_of_record;
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_agent_launch::conversation::{
    JsonlCursor, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::SessionRepository;
use kangentic_retrieval_index::store::connection::IndexDatabase;
use kangentic_shared_domain::conversation::HISTORY_PAGE_BYTES;
use kangentic_shared_types::{
    Number, SessionRecord, TranscriptEntry, TranscriptHistoryPage, TranscriptLocateResponse,
    TranscriptPageDirection, TranscriptPageResponse, TranscriptPageUnavailableReason as Reason,
    TranscriptSource, TranscriptTimelineResponse, TranscriptTimelineResponseOkSample as Sample,
};
use rusqlite::{OptionalExtension, params_from_iter};

use super::cache::clamp_entry;
use super::resolve::{Transcripts, agent_name, earlier_history};
use super::stitch::stamp_agent;
use super::{
    ConversationStore, TranscriptError, number, origin_position, position, time_of, uuid_of,
};
use crate::adapter::{Conversation, Feature};
use crate::lock;

const ARCHIVE_TOKEN_PREFIX: &str = "archive:";

const TIMELINE_PROBES: u64 = 64;
const TIMELINE_PROBE_MAX_BYTES: u64 = 64 * 1024;
const TIMELINE_PROBE_MIN_BYTES: u64 = 1024;
const TIMELINE_LIMIT: usize = 32;
const TIMELINE_BYTE_BUDGET: u64 = 1024 * 1024;
/// How long one timeline may take. A probe passes over any line longer than itself, so a file of very long lines
/// is slow.
const TIMELINE_MAX_MS: i64 = 6_000;

const LOCATE_WALK_MAX_BYTES: u64 = 512 * 1024 * 1024;
/// One deadline for a whole search, all conversations together.
const LOCATE_MAX_MS: i64 = 6_000;
const LOCATE_MAX_CONVERSATIONS: usize = 3;

/// `HistoryPageRequest`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPageRequest {
    pub conversation_id: String,
    pub direction: TranscriptPageDirection,
    pub cursor: Option<String>,
    pub position: Option<u64>,
    pub until_position: Option<u64>,
    pub source_token: Option<String>,
    /// How much one page reads. The viewer's is `HISTORY_PAGE_BYTES`.
    pub max_bytes: u64,
}

impl HistoryPageRequest {
    #[must_use]
    pub fn new(conversation_id: impl Into<String>, direction: TranscriptPageDirection) -> Self {
        Self {
            conversation_id: conversation_id.into(),
            direction,
            cursor: None,
            position: None,
            until_position: None,
            source_token: None,
            max_bytes: HISTORY_PAGE_BYTES,
        }
    }
}

/// `LocateRequest`
#[derive(Debug, Clone, PartialEq)]
pub struct LocateRequest {
    /// Any session of the task, by the app's id or the agent's.
    pub session_id: String,
    pub turn_uuid: String,
    pub turn_ts: Option<Number>,
    pub chunk_id: Option<i64>,
}

/// Which times a conversation has at which places.
#[derive(Debug, Clone)]
pub(super) struct Timeline {
    source_token: String,
    total_position: u64,
    samples: Vec<Sample>,
}

pub(super) type Timelines = IndexMap<String, Timeline>;

/// The conversation an id stands for.
struct Found<'a> {
    conversation_id: String,
    agent_name: String,
    adapter: Option<&'a dyn crate::adapter::AgentAdapter>,
    /// `None` when the agent has no id for it yet.
    conversation: Option<Conversation>,
}

/// What the search index knows of a turn.
struct TurnFacts {
    conversation_id: String,
    ts: Option<Number>,
}

const fn unavailable(reason: Reason) -> TranscriptPageResponse {
    TranscriptPageResponse::Unavailable { reason }
}

/// `displayEntries(entries, agentName)`: as the viewer shows the end of a conversation.
fn display_entries(entries: Vec<TranscriptEntry>, agent: &str) -> Vec<TranscriptEntry> {
    let mut seen = HashSet::new();
    let mut shown = entries;
    shown.retain(|entry| seen.insert(entry.key().into_owned()));
    for entry in &mut shown {
        clamp_entry(entry);
        stamp_agent(entry, agent);
    }
    shown
}

fn page_of(response: TranscriptPageResponse) -> Option<TranscriptHistoryPage> {
    match response {
        TranscriptPageResponse::Ok(page) => Some(page),
        _ => None,
    }
}

fn holds(page: &TranscriptHistoryPage, turn_uuid: &str) -> bool {
    page.entries.iter().any(|entry| uuid_of(entry) == turn_uuid)
}

/// `timelineProbeBytes(totalPosition)`: about one probe's share of the file, so that those of a small file do not
/// all read the same lines.
fn timeline_probe_bytes(total_position: u64) -> u64 {
    (total_position / TIMELINE_PROBES).clamp(TIMELINE_PROBE_MIN_BYTES, TIMELINE_PROBE_MAX_BYTES)
}

/// `positionForTime(samples, ts)`: between the samples before and after it.
fn position_for_time(samples: &[Sample], ts: Number) -> Option<u64> {
    let (first, last) = (samples.first()?, samples.last()?);
    if ts <= first.ts {
        return Some(position(first.position));
    }
    let between = samples.windows(2).find(|pair| ts <= pair[1].ts);
    let Some([previous, next]) = between else {
        return Some(position(last.position));
    };
    let span = next.ts.get() - previous.ts.get();
    let fraction = if span > 0.0 {
        (ts.get() - previous.ts.get()) / span
    } else {
        0.0
    };
    let place =
        previous.position.get() + fraction * (next.position.get() - previous.position.get());
    Some(position(Number::new((place + 0.5).floor())))
}

impl Transcripts {
    fn conversation_of(
        &self,
        database: &impl IndexDatabase,
        conversation_id: &str,
    ) -> Result<Option<Found<'_>>, TranscriptError> {
        let Some(found) = self.find_record(database, conversation_id)? else {
            return Ok(None);
        };
        let record = found.record;
        let adapter = self
            .registry
            .get_by_session_type(&record.session_type)
            .map(AsRef::as_ref);
        Ok(Some(Found {
            conversation_id: record
                .agent_session_id
                .clone()
                .unwrap_or_else(|| conversation_id.to_owned()),
            agent_name: agent_name(adapter, &record.session_type),
            adapter,
            conversation: record.agent_session_id.filter(|id| !id.is_empty()).map(
                |agent_session_id| Conversation {
                    agent_session_id,
                    cwd: record.cwd,
                    place: place_of_record(record.cli_target.as_deref()),
                    reported_path: record.transcript_path,
                },
            ),
        }))
    }

    /// `readHistoryPage(db, request)`: from the agent's own file, else from the archive.
    ///
    /// # Errors
    ///
    /// When the project's database cannot be read.
    pub async fn read_history_page<Store: ConversationStore>(
        &self,
        store: &Store,
        request: &HistoryPageRequest,
    ) -> Result<TranscriptPageResponse, TranscriptError> {
        let Some(found) = self.conversation_of(store.database(), &request.conversation_id)? else {
            return Ok(unavailable(Reason::NotFound));
        };
        let of_archive = |token: &String| token.starts_with(ARCHIVE_TOKEN_PREFIX);
        let read = found.adapter.zip(found.conversation.clone());
        let read = read.and_then(|(adapter, conversation)| {
            let request = TranscriptPageReadRequest {
                direction: request.direction,
                cursor: request.cursor.clone(),
                position: request.position,
                until_position: request.until_position,
                max_bytes: request.max_bytes,
                // The archive's token says nothing of the file.
                source_token: request
                    .source_token
                    .clone()
                    .filter(|token| !of_archive(token)),
                probe: false,
            };
            adapter.read_transcript_page(conversation, request)
        });
        let read = match read {
            Some(read) => read
                .await
                .unwrap_or(TranscriptPageRead::Unavailable(Reason::ReadFailed)),
            None => TranscriptPageRead::Unavailable(Reason::UnsupportedAgent),
        };
        Ok(match read {
            TranscriptPageRead::Page(mut page) => {
                page.entries = display_entries(page.entries, &found.agent_name);
                TranscriptPageResponse::Ok(page.of_conversation(found.conversation_id))
            }
            TranscriptPageRead::Reset => TranscriptPageResponse::Reset {
                conversation_id: found.conversation_id,
            },
            TranscriptPageRead::Unavailable(
                reason @ (Reason::FileMissing | Reason::UnsupportedAgent),
            ) => match self.read_archive_page(store, found, request).await? {
                TranscriptPageResponse::Unavailable { .. } => unavailable(reason),
                archived => archived,
            },
            TranscriptPageRead::Unavailable(reason) => unavailable(reason),
        })
    }

    async fn read_archive_page<Store: ConversationStore>(
        &self,
        store: &Store,
        found: Found<'_>,
        request: &HistoryPageRequest,
    ) -> Result<TranscriptPageResponse, TranscriptError> {
        let asked = match request.direction {
            TranscriptPageDirection::Around => Some(request.position.unwrap_or(0)),
            _ => request
                .cursor
                .as_deref()
                .and_then(JsonlCursor::decode)
                .map(|cursor| cursor.byte),
        };
        let Some(asked) = asked else {
            return Ok(unavailable(Reason::FileMissing));
        };
        let page = store
            .read_archived_page(&found.conversation_id, request.direction, asked)
            .await?;
        let Some(page) = page else {
            return Ok(unavailable(Reason::FileMissing));
        };
        let source_token = format!("{ARCHIVE_TOKEN_PREFIX}{}", page.revision);
        // The file and the archive have the same positions, so going from one to the other is no reset.
        let is_other_archive =
            |token: &String| token.starts_with(ARCHIVE_TOKEN_PREFIX) && *token != source_token;
        if request.source_token.as_ref().is_some_and(is_other_archive) {
            return Ok(TranscriptPageResponse::Reset {
                conversation_id: found.conversation_id,
            });
        }
        let until = request
            .until_position
            .map_or(page.total_position, |until| until.min(page.total_position));
        let cursor = |byte| JsonlCursor { byte, line: None }.encode();
        Ok(TranscriptPageResponse::Ok(TranscriptHistoryPage {
            conversation_id: found.conversation_id,
            source_token,
            start_cursor: cursor(page.start_position),
            end_cursor: cursor(page.end_position),
            start_position: number(page.start_position),
            end_position: number(page.end_position),
            total_position: number(page.total_position),
            reached_start: page.reached_start,
            reached_end: page.end_position >= until,
            entries: display_entries(page.entries, &found.agent_name),
        }))
    }

    /// `readHistoryTimeline(db, conversationId)`: which times a conversation has at which places, from a look at 64
    /// of them.
    ///
    /// # Errors
    ///
    /// When the project's database or the file cannot be read.
    pub async fn read_history_timeline<Store: ConversationStore>(
        &self,
        store: &Store,
        conversation_id: &str,
    ) -> Result<TranscriptTimelineResponse, TranscriptError> {
        let deadline = self.clock.now_ms() + TIMELINE_MAX_MS;
        self.timeline_until(store, conversation_id, deadline).await
    }

    async fn timeline_until<Store: ConversationStore>(
        &self,
        store: &Store,
        conversation_id: &str,
        deadline: i64,
    ) -> Result<TranscriptTimelineResponse, TranscriptError> {
        let unavailable = |reason| Ok(TranscriptTimelineResponse::Unavailable { reason });
        let Some(found) = self.conversation_of(store.database(), conversation_id)? else {
            return unavailable(Reason::NotFound);
        };
        let pages = found.adapter.filter(|adapter| {
            adapter.has(Feature::ReadsTranscriptPage) && adapter.facts().transcript_has_timestamps
        });
        let (Some(adapter), Some(conversation)) = (pages, found.conversation) else {
            return unavailable(Reason::UnsupportedAgent);
        };
        let resolved = self.resolve_session(store, conversation_id).await?;
        let resolved = resolved.filter(|resolved| resolved.source == TranscriptSource::Live);
        let Some(resolved) = resolved else {
            return unavailable(Reason::FileMissing);
        };
        let total = resolved
            .extent
            .as_ref()
            .map_or(0, |extent| position(extent.total_position));
        if total == 0 {
            return unavailable(Reason::FileMissing);
        }

        let probe_bytes = timeline_probe_bytes(total);
        let probe = |position, until_position, source_token| {
            let request = TranscriptPageReadRequest {
                direction: TranscriptPageDirection::Around,
                cursor: None,
                position: Some(position),
                until_position,
                max_bytes: probe_bytes,
                source_token,
                probe: true,
            };
            adapter.read_transcript_page(conversation.clone(), request)
        };
        let cached = lock(&self.timelines).get(&found.conversation_id).cloned();
        // Until the file is a quarter larger: what is added moves no earlier sample.
        let is_near =
            |held: &Timeline| total >= held.total_position && total * 4 < held.total_position * 5;
        if let Some(held) = cached.filter(is_near)
            && let Some(check) = probe(0, None, Some(held.source_token.clone()))
            && check.await? != TranscriptPageRead::Reset
        {
            let samples = held.samples.clone();
            self.keep_timeline(&found.conversation_id, held);
            return Ok(TranscriptTimelineResponse::Ok {
                conversation_id: found.conversation_id,
                samples,
            });
        }

        let mut samples: Vec<Sample> = Vec::new();
        let mut add = |sample: Sample| {
            if samples
                .last()
                .is_none_or(|last| sample.position > last.position)
            {
                samples.push(sample);
            }
        };
        let mut source_token = None;
        let mut is_complete = true;
        for index in 0..TIMELINE_PROBES {
            if self.clock.now_ms() >= deadline {
                is_complete = false;
                break;
            }
            let Some(read) = probe(total * index / TIMELINE_PROBES, Some(total), None) else {
                break;
            };
            let TranscriptPageRead::Page(page) = read.await? else {
                continue;
            };
            source_token.get_or_insert(page.source_token);
            if let Some(dated) = page.entries.iter().find(|entry| time_of(entry) > 0.0) {
                add(Sample {
                    position: origin_position(dated).unwrap_or_else(|| number(page.start_position)),
                    ts: time_of(dated),
                });
            }
        }
        // The end the viewer has says exactly when its first entry is from.
        let of_tail = resolved
            .entries
            .iter()
            .filter(|entry| time_of(entry) > 0.0)
            .find_map(|entry| Some((entry, origin_position(entry)?)));
        if let Some((entry, position)) = of_tail {
            add(Sample {
                position,
                ts: time_of(entry),
            });
        }
        if let Some(source_token) = source_token
            && is_complete
        {
            let timeline = Timeline {
                source_token,
                total_position: total,
                samples: samples.clone(),
            };
            self.keep_timeline(&found.conversation_id, timeline);
        }
        Ok(TranscriptTimelineResponse::Ok {
            conversation_id: found.conversation_id,
            samples,
        })
    }

    fn keep_timeline(&self, conversation_id: &str, timeline: Timeline) {
        let options = BoundedLruOptions {
            limit: TIMELINE_LIMIT,
            byte_budget: TIMELINE_BYTE_BUDGET,
            size_of: |timeline: &Timeline| timeline.samples.len() as u64 * 16,
            min_retained: 1,
        };
        let key = conversation_id.to_owned();
        touch_bounded(&mut lock(&self.timelines), key, timeline, &options);
    }

    /// Every session of the task a session is of.
    fn sessions_beside(
        &self,
        database: &impl IndexDatabase,
        session_id: &str,
    ) -> Result<Vec<SessionRecord>, TranscriptError> {
        let Some(found) = self.find_record(database, session_id)? else {
            return Ok(Vec::new());
        };
        let anchor = found.record;
        if anchor.task_id.is_empty() {
            return Ok(vec![anchor]);
        }
        Ok(database.with(|connection| {
            Ok(SessionRepository::new(connection, &SystemStamps)
                .list_for_task_newest_first(&anchor.task_id))
        })??)
    }

    /// `chunkFacts(db, chunkId)`
    fn chunk_facts(database: &impl IndexDatabase, chunk_id: i64) -> Option<TurnFacts> {
        let sql = "SELECT agent_session_id, ts_start FROM memory_chunks WHERE id = ?";
        let facts = database.with(|connection| {
            let mut statement = connection.prepare_cached(sql)?;
            Ok(statement.query_row([chunk_id], turn_facts_of).optional()?)
        });
        let facts = facts.ok().flatten().flatten();
        facts.filter(|facts| !facts.conversation_id.is_empty())
    }

    /// `turnFacts(db, sessionId, turnUuid)`: a chunk starts at the turn a search finds, so its first turn names it.
    fn turn_facts(
        &self,
        database: &impl IndexDatabase,
        session_id: &str,
        turn_uuid: &str,
    ) -> Option<TurnFacts> {
        let sessions = self.sessions_beside(database, session_id).ok()?;
        if sessions.is_empty() {
            return None;
        }
        let marks = vec!["?"; sessions.len()].join(", ");
        let sql = format!(
            "SELECT agent_session_id, ts_start FROM memory_chunks \
             WHERE session_id IN ({marks}) \
             AND turn_uuid_start = ? AND agent_session_id IS NOT NULL LIMIT 1"
        );
        let ids = sessions.iter().map(|session| session.id.as_str());
        let values = params_from_iter(ids.chain([turn_uuid]));
        let facts = database.with(|connection| {
            Ok(connection
                .query_row(&sql, values, turn_facts_of)
                .optional()?)
        });
        facts.ok().flatten().flatten()
    }

    /// `locateHistoryTurn(db, request)`: the page that holds one turn, for a search that found it.
    ///
    /// # Errors
    ///
    /// When the project's database or the file cannot be read.
    pub async fn locate_history_turn<Store: ConversationStore>(
        &self,
        store: &Store,
        request: &LocateRequest,
    ) -> Result<TranscriptLocateResponse, TranscriptError> {
        let deadline = self.clock.now_ms() + LOCATE_MAX_MS;
        let database = store.database();
        let facts = match request.chunk_id {
            Some(chunk_id) => Self::chunk_facts(database, chunk_id),
            None => self.turn_facts(database, &request.session_id, &request.turn_uuid),
        };
        let turn_ts = request
            .turn_ts
            .or(facts.as_ref().and_then(|facts| facts.ts));
        let conversations = match facts {
            Some(facts) => vec![facts.conversation_id],
            None => {
                let sessions = self.sessions_beside(database, &request.session_id)?;
                let ids = sessions
                    .into_iter()
                    .filter_map(|session| session.agent_session_id);
                let unique: indexmap::IndexSet<String> = ids.filter(|id| !id.is_empty()).collect();
                unique.into_iter().take(LOCATE_MAX_CONVERSATIONS).collect()
            }
        };
        for conversation_id in &conversations {
            if self.clock.now_ms() >= deadline {
                break;
            }
            let answer = self
                .locate_in(
                    store,
                    conversation_id,
                    &request.turn_uuid,
                    turn_ts,
                    deadline,
                )
                .await?;
            if let Some(answer) = answer {
                return Ok(answer);
            }
        }
        Ok(TranscriptLocateResponse::NotFound)
    }

    async fn locate_in<Store: ConversationStore>(
        &self,
        store: &Store,
        conversation_id: &str,
        turn_uuid: &str,
        turn_ts: Option<Number>,
        deadline: i64,
    ) -> Result<Option<TranscriptLocateResponse>, TranscriptError> {
        let Some(resolved) = self.resolve_session(store, conversation_id).await? else {
            return Ok(None);
        };
        if resolved
            .entries
            .iter()
            .any(|entry| uuid_of(entry) == turn_uuid)
        {
            return Ok(Some(TranscriptLocateResponse::InTail));
        }
        let extent = resolved.extent.filter(|extent| extent.pageable);
        let Some(extent) = extent.filter(|extent| extent.tail_start_position > 0.0) else {
            return Ok(None);
        };
        let until = position(extent.tail_start_position);
        let request = |direction| HistoryPageRequest {
            until_position: Some(until),
            ..HistoryPageRequest::new(conversation_id, direction)
        };
        let is_late = || self.clock.now_ms() >= deadline;

        if let Some(ts) = turn_ts.filter(|_| extent.has_timestamps) {
            let place = match self
                .timeline_until(store, conversation_id, deadline)
                .await?
            {
                TranscriptTimelineResponse::Ok { samples, .. } => position_for_time(&samples, ts),
                _ => None,
            };
            if let Some(place) = place.filter(|_| !is_late()) {
                let around = HistoryPageRequest {
                    position: Some(place.min(until)),
                    ..request(TranscriptPageDirection::Around)
                };
                if let Some(around) = page_of(self.read_history_page(store, &around).await?) {
                    let beside = [
                        (
                            around.reached_start,
                            TranscriptPageDirection::Before,
                            around.start_cursor.clone(),
                        ),
                        (
                            around.reached_end,
                            TranscriptPageDirection::After,
                            around.end_cursor.clone(),
                        ),
                    ];
                    if holds(&around, turn_uuid) {
                        return Ok(Some(TranscriptLocateResponse::Found { page: around }));
                    }
                    for (is_last, direction, cursor) in beside {
                        if is_last || is_late() {
                            continue;
                        }
                        let next = HistoryPageRequest {
                            cursor: Some(cursor),
                            ..request(direction)
                        };
                        let page = page_of(self.read_history_page(store, &next).await?);
                        if let Some(page) = page.filter(|page| holds(page, turn_uuid)) {
                            return Ok(Some(TranscriptLocateResponse::Found { page }));
                        }
                    }
                }
            }
        }

        // The times are out of order, or there are none: back from the end, page by page.
        let mut cursor = earlier_history(&resolved.entries).map(|history| history.cursor.clone());
        let mut walked = 0;
        while let Some(before) = cursor.take().filter(|cursor| !cursor.is_empty()) {
            if walked >= LOCATE_WALK_MAX_BYTES || is_late() {
                break;
            }
            let next = HistoryPageRequest {
                cursor: Some(before),
                ..request(TranscriptPageDirection::Before)
            };
            let Some(page) = page_of(self.read_history_page(store, &next).await?) else {
                break;
            };
            if holds(&page, turn_uuid) {
                return Ok(Some(TranscriptLocateResponse::Found { page }));
            }
            if page.reached_start || page.start_position >= page.end_position {
                break;
            }
            walked += position(page.end_position) - position(page.start_position);
            cursor = Some(page.start_cursor);
        }
        Ok(None)
    }
}

fn turn_facts_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<TurnFacts>> {
    let conversation_id: Option<String> = row.get(0)?;
    let ts: Option<f64> = row.get(1)?;
    Ok(conversation_id.map(|conversation_id| TurnFacts {
        conversation_id,
        ts: ts.map(Number::new),
    }))
}
