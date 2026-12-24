//! What a story puts around the manager: the parts of the app it asks.

use kangentic_activity_tracking::usage_stats::ToolCallTotals;
use kangentic_agent_launch::conversation::{TranscriptAnchor, TranscriptPositionSource};
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_shared_types::Session;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::manager::{EarlierRuns, MobileTerminals};
use crate::queue::{GatedInput, QueueGate};
use crate::testing::StoryLog;

/// Holds back the tasks it names.
pub struct PlayedGate(pub Vec<String>);

impl PlayedGate {
    fn waits(&self, input: &GatedInput<'_>) -> bool {
        self.0.iter().any(|task_id| task_id == input.task_id)
    }
}

impl QueueGate for PlayedGate {
    fn must_wait(&self, input: &GatedInput<'_>, _: &[GatedInput<'_>]) -> Result<bool, Caught> {
        Ok(self.waits(input))
    }

    fn pick(&self, queued: &[GatedInput<'_>]) -> Result<Option<usize>, Caught> {
        Ok(queued.iter().position(|input| !self.waits(input)))
    }

    fn count_blocked(&self, queued: &[GatedInput<'_>]) -> Result<usize, Caught> {
        Ok(queued.iter().filter(|input| self.waits(input)).count())
    }
}

pub struct PlayedPhone {
    pub held: Vec<String>,
    pub streaming: Vec<String>,
}

impl MobileTerminals for PlayedPhone {
    fn is_size_held(&self, session_id: &str) -> bool {
        self.held.iter().any(|id| id == session_id)
    }

    fn has_stream_subscriber(&self, session_id: &str) -> bool {
        self.streaming.iter().any(|id| id == session_id)
    }
}

/// Every session's conversation was read this far.
#[derive(Deserialize)]
pub struct PlayedTrail {
    anchor: Option<PlayedAnchor>,
    pending: bool,
    reading: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayedAnchor {
    agent_session_id: String,
    byte_offset: u64,
}

impl TranscriptPositionSource for PlayedTrail {
    fn transcript_position(&self, _: &str) -> Option<TranscriptAnchor> {
        let anchor = self.anchor.as_ref()?;
        Some(TranscriptAnchor {
            agent_session_id: anchor.agent_session_id.clone(),
            byte_offset: anchor.byte_offset,
            opens_conversation: false,
        })
    }

    fn has_pending_read(&self, _: &str) -> bool {
        self.pending
    }

    fn has_read_in_flight(&self, _: &str) -> bool {
        self.reading
    }
}

/// `None` when the records cannot be read.
pub struct PlayedRuns {
    pub log: StoryLog,
    pub totals: Value,
}

impl EarlierRuns for PlayedRuns {
    fn read_tool_totals(&self, session: &Session) -> Result<ToolCallTotals, Caught> {
        self.log.note(json!(["earlier", session.id]));
        if self.totals.is_null() {
            return Err(Caught::named("Error", "no rows"));
        }
        Ok(serde_json::from_value(self.totals.clone()).unwrap())
    }

    fn fill_missing_result_tokens(&self, session: &Session) {
        self.log.note(json!(["fills", session.id]));
    }
}
