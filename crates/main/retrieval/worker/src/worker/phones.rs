//! What the paired phones are sent of a conversation (`transcript.window`, `transcript.mobileSync` and
//! `transcript.mobileRelease` of `transcript-methods.ts`). How a phone gets it is the mobile bridge's.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use kangentic_agent_core::transcripts::{ResolvedTaskTranscript, StitchedEntries};
use kangentic_agent_launch::conversation::last_assistant_preview;
use kangentic_shared_types::Number;
use serde_json::{Value, json};

use super::requests::{MobileSyncMode, MobileSynced};
use crate::error::WorkerError;

/// The mobile bridge's side (`transcript-sync.ts`). The JSON is what goes to the phone.
pub trait PhoneTranscripts: Send + Sync {
    /// `sliceTranscriptWindow`: the last entries before `before_index`.
    fn window(
        &self,
        conversation: &ResolvedTaskTranscript,
        before_index: Option<Number>,
        limit: Option<Number>,
    ) -> Value;

    /// `new TranscriptSync()`
    fn new_sync(&self) -> Box<dyn PhoneSync>;
}

/// What one phone has of a conversation (`TranscriptSync`).
pub trait PhoneSync {
    /// The phone reads the conversation itself, so it is only noted. Nothing happens once one was noted, here or by
    /// [`diff`](Self::diff).
    fn seed(&mut self, conversation: &ResolvedTaskTranscript);

    /// What changed since the last call. Nothing when the revision is the same.
    fn diff(&mut self, conversation: &ResolvedTaskTranscript) -> Vec<Value>;
}

#[derive(Default)]
struct Known {
    syncs: HashMap<String, Box<dyn PhoneSync>>,
    reads_in_flight: HashMap<String, usize>,
    /// The phone went away while a read ran, so that read keeps nothing.
    released_mid_read: HashSet<String>,
}

impl Known {
    /// Counts a read out, and says whether its phone went away meanwhile.
    fn end_read(&mut self, sync_id: &str) -> bool {
        let remaining = self.reads_in_flight.get(sync_id).copied().unwrap_or(1) - 1;
        let released = self.released_mid_read.contains(sync_id);
        if remaining > 0 {
            self.reads_in_flight.insert(sync_id.to_owned(), remaining);
        } else {
            self.reads_in_flight.remove(sync_id);
            self.released_mid_read.remove(sync_id);
        }
        released
    }
}

/// Counts a read of a phone's conversation out, however it ends.
struct ReadInFlight<'a> {
    known: &'a RefCell<Known>,
    sync_id: &'a str,
    ended: bool,
}

impl<'a> ReadInFlight<'a> {
    fn begin(known: &'a RefCell<Known>, sync_id: &'a str) -> Self {
        *known
            .borrow_mut()
            .reads_in_flight
            .entry(sync_id.to_owned())
            .or_default() += 1;
        Self {
            known,
            sync_id,
            ended: false,
        }
    }

    /// Whether the phone went away meanwhile.
    fn end(mut self) -> bool {
        self.ended = true;
        self.known.borrow_mut().end_read(self.sync_id)
    }
}

impl Drop for ReadInFlight<'_> {
    fn drop(&mut self) {
        if !self.ended {
            self.known.borrow_mut().end_read(self.sync_id);
        }
    }
}

/// The phones that follow a conversation.
pub(super) struct Phones {
    transcripts: Arc<dyn PhoneTranscripts>,
    known: RefCell<Known>,
}

impl Phones {
    pub(super) fn new(transcripts: Arc<dyn PhoneTranscripts>) -> Self {
        Self {
            transcripts,
            known: RefCell::default(),
        }
    }

    pub(super) fn window(
        &self,
        conversation: Option<&ResolvedTaskTranscript>,
        before_index: Option<Number>,
        limit: Option<Number>,
    ) -> Value {
        conversation.map_or_else(
            || json!({ "revision": 0, "totalEntries": 0, "startIndex": 0, "entries": [] }),
            |conversation| self.transcripts.window(conversation, before_index, limit),
        )
    }

    pub(super) async fn sync(
        &self,
        sync_id: &str,
        mode: MobileSyncMode,
        read: impl Future<Output = Result<Option<ResolvedTaskTranscript>, WorkerError>>,
    ) -> Result<MobileSynced, WorkerError> {
        let in_flight = ReadInFlight::begin(&self.known, sync_id);
        let read = read.await;
        let released = in_flight.end();
        let mut known = self.known.borrow_mut();
        let Some(conversation) = read?.filter(|_| !released) else {
            return Ok(MobileSynced::default());
        };
        let preview = last_preview(&conversation.entries);
        let is_known = known.syncs.contains_key(sync_id);
        let sync = known
            .syncs
            .entry(sync_id.to_owned())
            .or_insert_with(|| self.transcripts.new_sync());
        let payloads = if mode == MobileSyncMode::Diff && is_known {
            sync.diff(&conversation)
        } else {
            sync.seed(&conversation);
            // The worker started again since, so it cannot say what changed.
            let reset = json!({
                "mode": "reset",
                "revision": conversation.revision,
                "totalEntries": conversation.entries.len(),
            });
            Vec::from_iter((mode == MobileSyncMode::Diff).then_some(reset))
        };
        Ok(MobileSynced { payloads, preview })
    }

    pub(super) fn release(&self, sync_id: &str) {
        let mut known = self.known.borrow_mut();
        known.syncs.remove(sync_id);
        if known.reads_in_flight.contains_key(sync_id) {
            known.released_mid_read.insert(sync_id.to_owned());
        }
    }
}

/// `lastAssistantPreview(entries)`
fn last_preview(entries: &StitchedEntries) -> Option<String> {
    let mut newest_first = entries.iter().rev();
    newest_first.find_map(|entry| last_assistant_preview(std::slice::from_ref(&**entry)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read that fails drops its place. Counted on, the phone that comes back would look gone for ever.
    #[test]
    fn a_read_that_is_dropped_is_counted_out() {
        let known = RefCell::new(Known::default());
        let read = ReadInFlight::begin(&known, "phone");
        known
            .borrow_mut()
            .released_mid_read
            .insert("phone".to_owned());
        drop(read);
        assert!(known.borrow().reads_in_flight.is_empty());
        assert!(known.borrow().released_mid_read.is_empty());
    }
}
