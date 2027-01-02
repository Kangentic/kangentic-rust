//! A Command Terminal's conversation, for a paired phone.
//!
//! No record leads to it, so every read is told where the live session's conversation is, and reads that one file.
//! Nothing of the archive or the search index stands in for it: an agent whose conversations cannot be parsed stays
//! without one.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::place_from_stored;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_shared_types::{TranscriptEntry, TranscriptSource};
use tokio::sync::Mutex as Turn;

use super::cache::{FileSignature, TranscriptCache};
use super::stitch::{
    ResolvedTaskTranscript, STITCH_MEMO_BYTE_BUDGET, STITCH_MEMO_LIMIT, StitchedEntries,
    is_stamped_from, stamp_agent,
};
use super::trail::SessionFacts;
use crate::adapter::{AgentAdapter, Conversation, Feature, unblocked};
use crate::lock;
use crate::registry::AgentRegistry;

/// What a phone is sent of a conversation, a task's or a Command Terminal's.
#[derive(Debug, Clone, PartialEq)]
pub struct PhoneTranscript {
    /// Goes up when the entries change.
    pub revision: u64,
    pub entries: StitchedEntries,
    pub source: TranscriptSource,
    pub degraded: bool,
}

impl From<ResolvedTaskTranscript> for PhoneTranscript {
    fn from(task: ResolvedTaskTranscript) -> Self {
        Self {
            revision: task.revision,
            entries: task.entries,
            source: task.source,
            degraded: task.degraded,
        }
    }
}

#[derive(Debug, Clone)]
struct Memo {
    agent_session_id: String,
    revision: u64,
    entries: StitchedEntries,
    /// The file they are from. Without one the next read parses.
    file: Option<FileSignature>,
}

impl Memo {
    fn shown(&self) -> PhoneTranscript {
        shown(self.revision, Arc::clone(&self.entries))
    }
}

const fn shown(revision: u64, entries: StitchedEntries) -> PhoneTranscript {
    PhoneTranscript {
        revision,
        entries,
        source: TranscriptSource::Live,
        degraded: false,
    }
}

/// Reads the conversations of Command Terminals. The search worker has one.
pub struct CommandTerminalTranscripts {
    registry: Arc<AgentRegistry>,
    cache: Arc<TranscriptCache>,
    clock: Arc<dyn Clock>,
    /// By the id of the terminal's session, which one start has to itself. Its task id is not: a restart gives the
    /// next session the same one.
    memos: Mutex<IndexMap<String, Memo>>,
    /// One read of a terminal at a time. A phone that opens one asks twice at once, and the second read then costs a
    /// look at the file.
    turns: Mutex<HashMap<String, Weak<Turn<()>>>>,
    last_revision: Mutex<u64>,
}

impl CommandTerminalTranscripts {
    #[must_use]
    pub fn new(
        registry: Arc<AgentRegistry>,
        cache: Arc<TranscriptCache>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            registry,
            cache,
            clock,
            memos: Mutex::default(),
            turns: Mutex::default(),
            last_revision: Mutex::default(),
        }
    }

    /// The terminal's conversation. `None` for an agent whose conversations cannot be parsed.
    ///
    /// Without an id, or without a file yet, it is an empty one and not `None`. What a phone is sent starts from it,
    /// so the first message goes out alone.
    pub async fn resolve(&self, session_id: &str, facts: &SessionFacts) -> Option<PhoneTranscript> {
        let turn = self.turn_of(session_id);
        let _reading = turn.lock().await;
        self.read(session_id, facts).await
    }

    fn turn_of(&self, session_id: &str) -> Arc<Turn<()>> {
        let mut turns = lock(&self.turns);
        turns.retain(|_, turn| turn.strong_count() > 0);
        if let Some(turn) = turns.get(session_id).and_then(Weak::upgrade) {
            return turn;
        }
        let turn = Arc::default();
        turns.insert(session_id.to_owned(), Arc::downgrade(&turn));
        turn
    }

    async fn read(&self, session_id: &str, facts: &SessionFacts) -> Option<PhoneTranscript> {
        let adapter = self
            .registry
            .get_by_session_type(&facts.session_type)
            .filter(|adapter| adapter.has(Feature::ParsesTranscript))?;
        let Some(agent_session_id) = facts.known_id() else {
            return Some(shown(0, StitchedEntries::default()));
        };
        // `/clear` takes the terminal to another conversation, and nothing of the old one answers for that.
        let memo = lock(&self.memos)
            .get(session_id)
            .filter(|memo| memo.agent_session_id == agent_session_id)
            .cloned();
        if let Some(memo) = &memo
            && self.is_unchanged(memo).await
        {
            self.remember(session_id, memo.clone());
            return Some(memo.shown());
        }
        let parse = adapter.parse_transcript(Conversation {
            agent_session_id: agent_session_id.to_owned(),
            cwd: facts.cwd.clone(),
            place: facts.cli_target.as_ref().and_then(place_from_stored),
            reported_path: facts.transcript_path.clone(),
        })?;
        let read = self
            .cache
            .get(&facts.session_type, agent_session_id, || parse)
            .await;
        let parsed = read.map(|read| read.entries).unwrap_or_else(|error| {
            // The phone keeps what it has until the next read.
            tracing::warn!(
                "command terminal transcript read failed for session {agent_session_id}: {error}"
            );
            Arc::default()
        });
        if parsed.is_empty()
            && let Some(memo) = &memo
        {
            // A conversation never goes back to empty, so this read missed the file.
            return Some(memo.shown());
        }
        let file = (!parsed.is_empty())
            .then(|| {
                self.cache
                    .signature_of(&facts.session_type, agent_session_id)
            })
            .flatten();
        let next = self.memo_of(agent_session_id, memo.as_ref(), &parsed, &**adapter, file);
        let answer = next.shown();
        self.remember(session_id, next);
        Some(answer)
    }

    async fn is_unchanged(&self, memo: &Memo) -> bool {
        let Some(file) = memo.file.clone() else {
            return false;
        };
        let files = Arc::clone(self.cache.files());
        unblocked(move || file.holds(&*files)).await
    }

    /// What was parsed, with each entry once and the agent's name in it. What is as it was keeps its entries, and the
    /// revision too when nothing else came.
    fn memo_of(
        &self,
        agent_session_id: &str,
        before: Option<&Memo>,
        parsed: &[TranscriptEntry],
        adapter: &dyn AgentAdapter,
        file: Option<FileSignature>,
    ) -> Memo {
        let agent = adapter.facts().display_name;
        let held = before.map_or(&[][..], |memo| &memo.entries);
        let mut seen = HashSet::new();
        let mut entries = Vec::with_capacity(parsed.len());
        let mut is_unchanged = before.is_some();
        for entry in parsed.iter().filter(|entry| seen.insert(entry.key())) {
            let same = held
                .get(entries.len())
                .filter(|held| is_stamped_from(held, entry, agent));
            is_unchanged &= same.is_some();
            entries.push(same.cloned().unwrap_or_else(|| {
                let mut entry = entry.clone();
                stamp_agent(&mut entry, agent);
                Arc::new(entry)
            }));
        }
        is_unchanged &= entries.len() == held.len();
        let same = before.filter(|_| is_unchanged);
        Memo {
            agent_session_id: agent_session_id.to_owned(),
            revision: same.map_or_else(|| self.next_revision(), |memo| memo.revision),
            entries: same.map_or_else(|| Arc::new(entries), |memo| Arc::clone(&memo.entries)),
            file,
        }
    }

    /// Above every revision before it, also those of a worker that this one replaced. A phone drops what has a lower
    /// one than it holds, so a count from 1 would never reach it.
    fn next_revision(&self) -> u64 {
        let now = u64::try_from(self.clock.now_ms()).unwrap_or_default();
        let mut last = lock(&self.last_revision);
        *last = now.max(*last + 1);
        *last
    }

    /// These limits are also what drops the memo of a terminal that ended.
    fn remember(&self, session_id: &str, memo: Memo) {
        let options = BoundedLruOptions {
            limit: STITCH_MEMO_LIMIT,
            byte_budget: STITCH_MEMO_BYTE_BUDGET,
            size_of: |memo: &Memo| {
                let size = memo.file.as_ref().map(|file| file.size);
                size.map_or(0, |size| self.cache.retained_source_bytes(size))
            },
            min_retained: 1,
        };
        touch_bounded(
            &mut lock(&self.memos),
            session_id.to_owned(),
            memo,
            &options,
        );
    }
}
