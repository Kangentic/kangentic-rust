//! `turn-end/move-message-outcome.ts`: what the run of a Move to column row says about its message.

use serde::{Deserialize, Serialize};

/// What came of the message a row sent along with a move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum MoveMessageOutcome {
    Delivered,
    Held,
    NotHeld { reason: String },
    Superseded,
    SentByRecovery,
    Failed { reason: String },
    PasteFailed { detail: String },
}

/// What the run says until the outcome is known.
#[must_use]
pub fn move_message_pending_detail(column_name: &str) -> String {
    format!("Moved to {column_name}; its message waits for the agent there.")
}

#[must_use]
pub fn move_message_outcome_detail(column_name: &str, outcome: &MoveMessageOutcome) -> String {
    let rest = match outcome {
        MoveMessageOutcome::Delivered => ", with a message the agent there received.",
        MoveMessageOutcome::Held => {
            "; its message could not be sent yet, so it is held for the task's agent."
        }
        MoveMessageOutcome::NotHeld { reason } => {
            &format!("; its message was not delivered and could not be held: {reason}")
        }
        MoveMessageOutcome::Superseded => {
            "; its message was not delivered, because the task moved on first."
        }
        MoveMessageOutcome::SentByRecovery => {
            "; workflow recovery sent its message in place of a nudge."
        }
        MoveMessageOutcome::Failed { reason } => {
            &format!("; its message was not delivered: {reason}")
        }
        MoveMessageOutcome::PasteFailed { detail } => &format!(". {detail}"),
    };
    format!("Moved to {column_name}{rest}")
}
