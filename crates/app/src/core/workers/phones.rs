//! What the search worker sends a paired phone of a conversation. The phone link's crate decides what that is.

use kangentic_agent_core::transcripts::ResolvedTaskTranscript;
use kangentic_mobile_bridge::handlers::transcript_sync::{TranscriptSync, slice_transcript_window};
use kangentic_retrieval_worker::worker::phones::{PhoneSync, PhoneTranscripts};
use kangentic_shared_types::Number;
use serde_json::{Value, json};

/// See the module.
pub struct ForPhones;

/// The link sends whole numbers only.
fn whole(number: Option<Number>) -> Option<u64> {
    number.and_then(|number| json!(number).as_u64())
}

impl PhoneTranscripts for ForPhones {
    fn window(
        &self,
        conversation: &ResolvedTaskTranscript,
        before_index: Option<Number>,
        limit: Option<Number>,
    ) -> Value {
        let page = slice_transcript_window(conversation.into(), whole(before_index), whole(limit));
        json!({
            "revision": page.revision,
            "totalEntries": page.total_entries,
            "startIndex": page.start_index,
            "entries": page.entries,
        })
    }

    fn new_sync(&self) -> Box<dyn PhoneSync> {
        Box::new(Sent(TranscriptSync::default()))
    }
}

struct Sent(TranscriptSync);

impl PhoneSync for Sent {
    fn seed(&mut self, conversation: &ResolvedTaskTranscript) {
        self.0.seed(conversation.into());
    }

    fn diff(&mut self, conversation: &ResolvedTaskTranscript) -> Vec<Value> {
        let parts = self.0.diff(conversation.into());
        parts.iter().map(|part| json!(part)).collect()
    }
}
