//! What happens when an agent ends its turn: `src/main/automations/turn-end/`.

mod abandoned;
mod agent_messages;
mod carried;
mod column_stop;
mod moves;
mod owner;
mod pass;
mod passes;
mod reader;
mod recap;
mod runner;
mod runner_app;
mod typed_messages;
mod workflow;

use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_shared_domain::js;

pub use abandoned::{AbandonedTurn, AbandonedTurns};
pub use agent_messages::{
    AgentMessages, BackgroundMessage, BackgroundPaste, MessageParts, OPENING_BOOT_SCREEN_WAIT_MS,
    OPENING_INPUT_WAIT_MS, OpeningFailure, OpeningPrompt, PasteSource, WaitedMessage, needs_paste,
};
pub use carried::{CarriedTurns, TurnAnchored, reads_carried_turn};
pub use column_stop::{ColumnStopJudgment, NEEDS_A_PERSON_CHECK_ID, NEEDS_A_PERSON_CONDITION, StoppedTurn};
pub use moves::{MessageToSession, MoveFromRow, MoveParts, MovesFromRows};
pub use owner::{OWNER_TURN_READ_TIMEOUT_MS, OwnerTurns};
pub use pass::{AGENT_NOT_IDLE_REASON, CARRIED_IN_TURN_REASON, NEEDS_OWNER_HOLD_REASON};
pub use passes::{MoveFollowUp, OnMoveMessage, Tracked, TurnEndPasses, is_handed_to_recovery};
pub use reader::{AGENT_REPLY_TIMEOUT_MS, TurnOfSession, TurnReader, UnreadableReply};
pub use recap::{RecapKind, RecapTurns};
pub use runner::{ResumedTurn, TurnEndParts, TurnEndRunner};
pub use runner_app::{ColumnEngine, EngineCheck, EngineRun, EngineSubject, TurnEndHost, TurnSessions};
pub use typed_messages::{OwnersMessages, TextObserver, TypedMessages};
pub use workflow::{
    HeldRowMove, RecoveryTarget, ReleasedMove, StepOutcome, StepPlace, TurnEndWorkflow, TurnStep,
    WorkflowStepResult,
};

/// A turn of a task's agent that is over: `TurnEndedPayload` of the session manager.
#[derive(Debug, Clone, PartialEq)]
pub struct EndedTurn {
    pub session_id: String,
    pub task_id: String,
    pub project_id: String,
    pub agent_session_id: Option<String>,
    pub isolated_swimlane_id: Option<String>,
    /// In milliseconds since 1970.
    pub turn_started_at: Option<f64>,
    /// Goes up with each turn, so a newer one shows.
    pub work_serial: f64,
    pub transcript_anchor: Option<TranscriptAnchor>,
}

/// The start of an id, for the log.
pub(crate) fn short(id: &str) -> &str {
    js::first_units(id, 8)
}
