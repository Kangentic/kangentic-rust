//! `turn-end/owner-turn.ts` and `turn-end/owners-call.ts`: whether the user asked for what an agent does.

use std::fmt;
use std::pin::pin;
use std::rc::Rc;

use futures_util::future::{Either, select};
use kangentic_activity_tracking::Timers;
use kangentic_shared_content::automations::final_line_match::UserMessageRead;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_workflows::agent::agent_app::Background;

use super::{TurnOfSession, TurnReader};
use crate::runner::started::{Started, sleep};
use crate::turn_end::turn_app::AgentSessions;

/// `OWNER_TURN_READ_TIMEOUT_MS`: how long the answer may take. After it, the turn counts as the agent's own.
pub const OWNER_TURN_READ_TIMEOUT_MS: f64 = 2_000.0;

/// Tells the user's turns from those the app or the agent started.
///
/// The original reports an error it catches here. Nothing that is asked here can fail.
pub struct OwnerTurns {
    pub sessions: Rc<dyn AgentSessions>,
    pub reader: Rc<TurnReader>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
}

impl OwnerTurns {
    /// `turnStartedByOwner`: whether the user wrote something in the turn the session is in.
    pub async fn started_by_owner(&self, session_id: &str) -> bool {
        let Some(session) = self.sessions.get(session_id) else {
            return false;
        };
        let Some(anchor) = self.sessions.current_turn_anchor(session_id) else {
            return false;
        };
        if self.reader.databases.open(&session.project_id).is_none() {
            return false;
        }
        let turn = TurnOfSession {
            project_id: session.project_id,
            session_id: session_id.to_owned(),
            agent_session_id: None,
            transcript_anchor: Some(anchor),
        };
        let reader = self.reader.clone();
        let read = Started::new(&*self.background, async move {
            reader
                .user_messages(&turn, OWNER_TURN_READ_TIMEOUT_MS, &[])
                .await
        });
        let deadline = pin!(sleep(&self.timers, OWNER_TURN_READ_TIMEOUT_MS));
        // When both are there at once, the original has the deadline first.
        match select(deadline, read).await {
            Either::Right((UserMessageRead::Readable { messages, .. }, _)) => !messages.is_empty(),
            _ => false,
        }
    }

    /// `isOwnersCall`: whether the user asked for a call of one of the app's tools. A call with no session, or
    /// from a Command Terminal, is the user's.
    pub async fn is_owners_call(&self, caller_session_id: Option<&str>) -> bool {
        let Some(caller) = caller_session_id.filter(|id| !id.is_empty()) else {
            return true;
        };
        let session = self.sessions.get(caller);
        session.is_some_and(|session| is_command_terminal_session(&session))
            || self.started_by_owner(caller).await
    }
}

impl fmt::Debug for OwnerTurns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("OwnerTurns").finish_non_exhaustive()
    }
}
