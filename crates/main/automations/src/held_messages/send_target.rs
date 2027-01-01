//! `send-target.ts`: whether a message for a task goes into its terminal or waits.

use kangentic_shared_types::ChangesCommentResultOutcome;

use crate::turn_end::turn_app::AgentSessions;

pub const AGENT_STARTING_REFUSAL: &str = "The agent is still starting. Try again in a moment.";

/// `TaskSendTarget`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskSendTarget {
    Paste {
        session_id: String,
    },
    Hold {
        session_id: Option<String>,
        /// What the sender is told. An agent that starts gets it soon, so that counts as sent.
        outcome: ChangesCommentResultOutcome,
    },
}

/// `taskSendTarget`
#[must_use]
pub fn task_send_target(sessions: &dyn AgentSessions, task_id: &str) -> TaskSendTarget {
    let session_id = sessions
        .find_live_by_task(task_id)
        .map(|session| session.id);
    match session_id {
        Some(session_id) if sessions.is_writable(&session_id) => {
            if sessions.is_agent_starting(&session_id) {
                TaskSendTarget::Hold {
                    session_id: Some(session_id),
                    outcome: ChangesCommentResultOutcome::Sent,
                }
            } else {
                TaskSendTarget::Paste { session_id }
            }
        }
        session_id => TaskSendTarget::Hold {
            session_id,
            outcome: ChangesCommentResultOutcome::Held,
        },
    }
}
