//! `transcript-service.ts`, for one task: every session it ever had, joined into one conversation.
//!
//! A joined list keeps the entries of the one before it where they are the same. So the few revisions a viewer
//! may still hold share their entries, and what changed since one of them is quick to tell.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Weak};

use indexmap::IndexMap;
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::SessionRepository;
use kangentic_diagnostics::event_loop_lag::time_sync_work;
use kangentic_search_index::connection::IndexDatabase;
use kangentic_shared_types::{
    ConversationExtent, ConversationSessionMeta, SessionRecord, TranscriptEntry, TranscriptSource,
    TranscriptSystemSubtype, TranscriptUnavailableReason,
};

use super::cache::FileSignature;
use super::resolve::{ResolvedTranscript, Transcripts, agent_name, title_of_task};
use super::{ConversationStore, TranscriptError, lock, time_of, uuid_of};
use crate::adapter::unblocked;

/// The entries of a whole task.
pub type StitchedEntries = Arc<Vec<Arc<TranscriptEntry>>>;

const STITCH_MEMO_LIMIT: usize = 64;
pub(super) const STITCH_MEMO_BYTE_BUDGET: u64 = 192 * 1024 * 1024;
const REVISIONS_KEPT: usize = 4;

/// `ResolvedTaskTranscript`. What is not a list describes the task's newest session.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTaskTranscript {
    pub record: SessionRecord,
    pub task_title: String,
    pub agent_name: String,
    pub source: TranscriptSource,
    pub source_path: Option<String>,
    pub entries: StitchedEntries,
    pub degraded: bool,
    pub unavailable_reason: Option<TranscriptUnavailableReason>,
    pub sessions: Vec<ConversationSessionMeta>,
    /// Goes up when the entries change. 0 for a conversation of no task.
    pub revision: u64,
    /// The agent of the newest session whose own file is gone and that the archive has.
    pub archived_agent_name: Option<String>,
    pub conversations: Vec<ConversationExtent>,
}

/// What a task's files say, which holds until one of them changes.
#[derive(Debug, Clone)]
struct FromFiles {
    source: TranscriptSource,
    source_path: Option<String>,
    degraded: bool,
    unavailable_reason: Option<TranscriptUnavailableReason>,
    agent_name: String,
    archived_agent_name: Option<String>,
    conversations: Vec<ConversationExtent>,
}

/// A session's list, which is the same one for as long as its file is. The weak reference holds no entries, and
/// keeps the address from being given to another list.
type Dependency = (String, Weak<Vec<TranscriptEntry>>);

#[derive(Debug, Clone)]
struct Memo {
    dependencies: Vec<Dependency>,
    /// The newest is last. There is always one.
    revisions: VecDeque<(u64, StitchedEntries)>,
    /// The file of each session. Empty when one has none, and then only a new join says whether all is as it was.
    files: Vec<FileSignature>,
    from_files: FromFiles,
}

impl Memo {
    fn newest(&self) -> (u64, StitchedEntries) {
        self.revisions
            .back()
            .map(|(revision, entries)| (*revision, Arc::clone(entries)))
            .unwrap_or_default()
    }
}

/// The last joined list of each task.
#[derive(Debug)]
pub(super) struct Stitches {
    byte_budget: u64,
    by_task: IndexMap<String, Memo>,
}

impl Stitches {
    pub(super) fn new(byte_budget: u64) -> Self {
        Self {
            byte_budget,
            by_task: IndexMap::new(),
        }
    }
}

/// `sameEntry(left, right)`: whether two entries are shown the same.
#[must_use]
pub fn same_entry(left: &Arc<TranscriptEntry>, right: &Arc<TranscriptEntry>) -> bool {
    Arc::ptr_eq(left, right) || left == right
}

/// `stampAgent(entry, agentName)`: an agent's message says which agent wrote it.
pub(super) fn stamp_agent(entry: &mut TranscriptEntry, agent: &str) {
    if let TranscriptEntry::Assistant { agent_name, .. } = entry {
        *agent_name = Some(agent.to_owned());
    }
}

/// Whether `entry` is `stamped` once it says which agent wrote it.
fn is_stamped_from(stamped: &TranscriptEntry, entry: &TranscriptEntry, agent: &str) -> bool {
    match (stamped, entry) {
        (
            TranscriptEntry::Assistant {
                uuid,
                ts,
                ts_precision,
                model,
                agent_name,
                usage,
                blocks,
                origin,
            },
            TranscriptEntry::Assistant {
                uuid: other_uuid,
                ts: other_ts,
                ts_precision: other_ts_precision,
                model: other_model,
                agent_name: _,
                usage: other_usage,
                blocks: other_blocks,
                origin: other_origin,
            },
        ) => {
            agent_name.as_deref() == Some(agent)
                && uuid == other_uuid
                && ts == other_ts
                && ts_precision == other_ts_precision
                && model == other_model
                && usage == other_usage
                && origin == other_origin
                && blocks == other_blocks
        }
        _ => stamped == entry,
    }
}

fn session_meta(record: &SessionRecord, agent_name: String) -> ConversationSessionMeta {
    ConversationSessionMeta {
        session_id: record.id.clone(),
        agent_session_id: Some(record.agent_session_id.clone()),
        agent_name,
        started_at: record.started_at.clone(),
        exited_at: record.exited_at.clone(),
        isolated_swimlane_id: record.isolated_swimlane_id.clone(),
        status: record.status.clone(),
    }
}

/// A session of the task, and its conversation. The record in the conversation can be another session's, whose
/// agent took this session's id for its own.
struct Part<'a> {
    session: &'a SessionRecord,
    read: ResolvedTranscript,
}

/// `uniqueExtents(resolved)`: sessions that went on with one conversation have it once.
fn unique_extents(parts: &[Part<'_>]) -> Vec<ConversationExtent> {
    let mut by_conversation = IndexMap::new();
    for extent in parts.iter().filter_map(|part| part.read.extent.as_ref()) {
        by_conversation
            .entry(extent.conversation_id.as_str())
            .or_insert(extent);
    }
    by_conversation.into_values().cloned().collect()
}

/// An entry, and the session that was the first to have it.
struct Tagged<'a> {
    entry: &'a TranscriptEntry,
    session_id: &'a str,
    agent: &'a str,
}

/// Every entry once, by its time, with a divider wherever the next is from another session. A resumed session's
/// file repeats all that came before it, and a session that was paused goes on after the one in between.
fn stitch(parts: &[Part<'_>], previous: &[Arc<TranscriptEntry>]) -> Vec<Arc<TranscriptEntry>> {
    let mut seen: HashSet<Cow<'_, str>> = HashSet::new();
    let mut tagged = Vec::new();
    for Part { session, read } in parts {
        for entry in read.entries.iter() {
            if seen.insert(entry.key()) {
                tagged.push(Tagged {
                    entry,
                    session_id: &session.id,
                    agent: &read.agent_name,
                });
            }
        }
    }
    // Two of the same time stay in the order of their sessions.
    tagged.sort_by(|left, right| time_of(left.entry).get().total_cmp(&time_of(right.entry).get()));

    let previous: HashMap<Cow<'_, str>, &Arc<TranscriptEntry>> =
        previous.iter().map(|entry| (entry.key(), entry)).collect();
    let mut entered: HashSet<&str> = HashSet::new();
    let mut last_session: Option<&str> = None;
    let mut entries = Vec::with_capacity(tagged.len());
    for Tagged {
        entry,
        session_id,
        agent,
    } in tagged
    {
        if last_session.is_some_and(|last| last != session_id) {
            let divider = boundary(entry, session_id, entered.contains(session_id));
            let known = previous.get(&divider.key()).filter(|known| ****known == divider);
            entries.push(known.map_or_else(|| Arc::new(divider.clone()), |known| Arc::clone(known)));
        }
        entered.insert(session_id);
        last_session = Some(session_id);
        let known = previous
            .get(&entry.key())
            .filter(|known| is_stamped_from(known, entry, agent));
        entries.push(known.map_or_else(
            || {
                let mut entry = entry.clone();
                stamp_agent(&mut entry, agent);
                Arc::new(entry)
            },
            |known| Arc::clone(known),
        ));
    }
    entries
}

/// The divider before `next`. Its id is that of the crossing: one session can be entered more than once.
fn boundary(next: &TranscriptEntry, session_id: &str, is_resumed: bool) -> TranscriptEntry {
    let call = match next {
        TranscriptEntry::ToolResult { tool_use_id, .. } => format!("-{tool_use_id}"),
        _ => String::new(),
    };
    TranscriptEntry::System {
        uuid: format!("session-boundary-{session_id}-{}{call}", uuid_of(next)),
        ts: time_of(next),
        ts_precision: None,
        subtype: TranscriptSystemSubtype::SessionBoundary.into(),
        text: if is_resumed {
            "Resumed session"
        } else {
            "New session"
        }
        .to_owned(),
        origin: None,
        earlier_history: None,
    }
}

impl Transcripts {
    /// `entriesAtRevision(taskId, revision)`: what a task had then, for as long as it is kept.
    #[must_use]
    pub fn entries_at_revision(&self, task_id: &str, revision: u64) -> Option<StitchedEntries> {
        let stitches = lock(&self.stitches);
        let revisions = &stitches.by_task.get(task_id)?.revisions;
        let held = revisions.iter().find(|(held, _)| *held == revision)?;
        Some(Arc::clone(&held.1))
    }

    /// How many tasks' joined lists are kept, and how many bytes of files they came from.
    #[must_use]
    pub fn stitches_held(&self) -> (usize, u64) {
        let stitches = lock(&self.stitches);
        let bytes = stitches
            .by_task
            .values()
            .map(|memo| self.source_bytes(memo))
            .sum();
        (stitches.by_task.len(), bytes)
    }

    fn source_bytes(&self, memo: &Memo) -> u64 {
        memo.files
            .iter()
            .map(|file| self.cache.retained_source_bytes(file.size))
            .sum()
    }

    fn touch(&self, stitches: &mut Stitches, task_id: &str, memo: Memo) {
        let options = BoundedLruOptions {
            limit: STITCH_MEMO_LIMIT,
            byte_budget: stitches.byte_budget,
            size_of: |memo: &Memo| self.source_bytes(memo),
            min_retained: 1,
        };
        touch_bounded(&mut stitches.by_task, task_id.to_owned(), memo, &options);
    }

    fn list_for_task(
        database: &impl IndexDatabase,
        task_id: &str,
    ) -> Result<Vec<SessionRecord>, TranscriptError> {
        let sessions = database.with(|connection| {
            Ok(SessionRepository::new(connection, &SystemStamps).list_for_task_newest_first(task_id))
        })??;
        Ok(sessions)
    }

    /// `resolveTaskTranscript(db, anchorSessionId, fallbackTaskId)`: the whole conversation of the task a session
    /// is of. A session of no task has its own. `None` when neither id is known.
    ///
    /// `fallback_task_id` is the task the app has the session under. A paused task has a session after a restart
    /// that was never written down.
    ///
    /// # Errors
    ///
    /// When the project's database cannot be read.
    pub async fn resolve_task<Store: ConversationStore>(
        &self,
        store: &Store,
        anchor_session_id: &str,
        fallback_task_id: Option<&str>,
    ) -> Result<Option<ResolvedTaskTranscript>, TranscriptError> {
        let database = store.database();
        let found = self.find_record(database, anchor_session_id)?;
        let (anchor, mut sessions) = if let Some(found) = found {
            let anchor = found.record;
            let sessions = if anchor.task_id.is_empty() {
                vec![anchor.clone()]
            } else {
                Self::list_for_task(database, &anchor.task_id)?
            };
            (anchor, sessions)
        } else {
            let Some(task_id) = fallback_task_id.filter(|id| !id.is_empty()) else {
                return Ok(None);
            };
            let sessions = Self::list_for_task(database, task_id)?;
            let Some(newest) = sessions.first().cloned() else {
                return Ok(None);
            };
            (newest, sessions)
        };
        // The oldest first.
        sessions.reverse();
        let task_id = Some(anchor.task_id.as_str()).filter(|id| !id.is_empty());

        if let Some(task_id) = task_id
            && let Some(memo) = self.unchanged_memo(task_id, sessions.len()).await
        {
            let (revision, entries) = memo.newest();
            let metas = sessions.iter().map(|session| {
                let adapter = self.registry.get_by_session_type(&session.session_type);
                session_meta(
                    session,
                    agent_name(adapter.map(AsRef::as_ref), &session.session_type),
                )
            });
            let from_files = memo.from_files;
            return Ok(Some(ResolvedTaskTranscript {
                task_title: title_of_task(database, task_id)?,
                sessions: metas.collect(),
                record: sessions.pop().unwrap_or(anchor),
                agent_name: from_files.agent_name,
                source: from_files.source,
                source_path: from_files.source_path,
                entries,
                degraded: from_files.degraded,
                unavailable_reason: from_files.unavailable_reason,
                revision,
                archived_agent_name: from_files.archived_agent_name,
                conversations: from_files.conversations,
            }));
        }

        let mut metas = Vec::new();
        let mut parts: Vec<Part<'_>> = Vec::new();
        for session in &sessions {
            let Some(read) = self.resolve_session(store, &session.id).await? else {
                continue;
            };
            metas.push(session_meta(session, read.agent_name.clone()));
            parts.push(Part { session, read });
        }
        let Some(latest) = parts.last().map(|part| &part.read) else {
            return Ok(None);
        };
        let archived = |part: &&Part<'_>| part.read.source == TranscriptSource::Archive;
        let from_files = FromFiles {
            source: latest.source,
            source_path: latest.source_path.clone(),
            degraded: parts.iter().any(|part| part.read.degraded),
            unavailable_reason: latest.unavailable_reason,
            agent_name: latest.agent_name.clone(),
            archived_agent_name: parts
                .iter()
                .rfind(archived)
                .map(|part| part.read.agent_name.clone()),
            conversations: unique_extents(&parts),
        };
        let (revision, entries) = match task_id {
            Some(task_id) => self.join(task_id, sessions.len(), &parts, &from_files),
            None => (
                0,
                Arc::new(time_sync_work("transcript:stitch", || stitch(&parts, &[]))),
            ),
        };
        Ok(Some(ResolvedTaskTranscript {
            record: latest.record.clone(),
            task_title: latest.task_title.clone(),
            agent_name: from_files.agent_name,
            source: from_files.source,
            source_path: from_files.source_path,
            entries,
            degraded: from_files.degraded,
            unavailable_reason: from_files.unavailable_reason,
            sessions: metas,
            revision,
            archived_agent_name: from_files.archived_agent_name,
            conversations: from_files.conversations,
        }))
    }

    /// The task's joined list, when the file of every session is still as it was. It costs a look at each file, and
    /// no read. A task resumed five times has five files that repeat each other.
    async fn unchanged_memo(&self, task_id: &str, sessions: usize) -> Option<Memo> {
        let memo = lock(&self.stitches).by_task.get(task_id).cloned()?;
        if memo.files.is_empty() || memo.files.len() != sessions {
            return None;
        }
        let (files, signatures) = (Arc::clone(self.cache.files()), memo.files.clone());
        if !unblocked(move || signatures.iter().all(|file| file.holds(&*files))).await {
            return None;
        }
        let mut stitches = lock(&self.stitches);
        // Another reader may have joined a newer list meanwhile, which is not to be put back.
        if let Some(held) = stitches.by_task.get(task_id).cloned() {
            self.touch(&mut stitches, task_id, held);
        }
        Some(memo)
    }

    /// Joins the sessions, unless each one's list is that of the last time. A list that comes out the same keeps
    /// its revision, so a viewer is sent nothing.
    fn join(
        &self,
        task_id: &str,
        sessions: usize,
        parts: &[Part<'_>],
        from_files: &FromFiles,
    ) -> (u64, StitchedEntries) {
        let dependencies: Vec<Dependency> = parts
            .iter()
            .map(|part| (part.session.id.clone(), Arc::downgrade(&part.read.entries)))
            .collect();
        let mut stitches = lock(&self.stitches);
        let previous = stitches.by_task.get(task_id);
        let (last_revision, last_entries) = previous.map(Memo::newest).unwrap_or_default();
        let is_same = |memo: &Memo| {
            let pairs = memo.dependencies.iter().zip(&dependencies);
            memo.dependencies.len() == dependencies.len()
                && pairs
                    .into_iter()
                    .all(|(left, right)| left.0 == right.0 && Weak::ptr_eq(&left.1, &right.1))
        };
        if previous.is_some_and(is_same) {
            return (last_revision, last_entries);
        }
        let mut revisions = previous.map(|memo| memo.revisions.clone()).unwrap_or_default();
        let entries = time_sync_work("transcript:stitch", || stitch(parts, &last_entries));
        let is_unchanged = previous.is_some()
            && last_entries.len() == entries.len()
            && last_entries
                .iter()
                .zip(&entries)
                .all(|(last, entry)| Arc::ptr_eq(last, entry));
        if !is_unchanged {
            revisions.push_back((last_revision + 1, Arc::new(entries)));
            if revisions.len() > REVISIONS_KEPT {
                revisions.pop_front();
            }
        }
        let files: Option<Vec<FileSignature>> = parts
            .iter()
            .map(|Part { session, .. }| {
                let agent_session_id = session.agent_session_id.as_deref()?;
                self.cache.signature_of(&session.session_type, agent_session_id)
            })
            .collect();
        let memo = Memo {
            dependencies,
            revisions,
            files: files.filter(|files| files.len() == sessions).unwrap_or_default(),
            from_files: from_files.clone(),
        };
        let newest = memo.newest();
        self.touch(&mut stitches, task_id, memo);
        newest
    }
}
