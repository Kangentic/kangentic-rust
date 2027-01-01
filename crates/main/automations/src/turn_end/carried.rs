//! `turn-end/carried-owner-turn.ts`: a turn that a restart of the app cut off goes on in the next session, with
//! what the user asked for in it.

use std::fmt;
use std::rc::Rc;

use jiff::tz::TimeZone;
use kangentic_activity_tracking::local_time::{iso_text, parse_date};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_db_repositories::{CarriedOwnerTurn, SessionRepository, StoredTurnPosition};
use kangentic_shared_content::automations::final_line_match::UserMessageRead;
use kangentic_shared_types::Number;

use super::{AGENT_REPLY_TIMEOUT_MS, TurnOfSession, TurnReader, short};
use crate::app::{Failure, Reports};
use crate::runner::errors::database_not_open;

const SOURCE: &str = "carried_owner_turn";

/// `TurnAnchorPayload` of the session manager: where the turn of a session began. Neither is there when it has
/// none.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnAnchored {
    pub session_id: String,
    pub task_id: String,
    pub project_id: String,
    pub anchor: Option<TranscriptAnchor>,
    /// In milliseconds since 1970.
    pub turn_started_at: Option<f64>,
}

/// `storedTurnPositionOf`
///
/// # Errors
/// When the start is no time.
fn stored_position_of(
    anchor: Option<&TranscriptAnchor>,
    turn_started_at: Option<f64>,
) -> Result<Option<StoredTurnPosition>, Failure> {
    let (Some(anchor), Some(turn_started_at)) = (anchor, turn_started_at) else {
        return Ok(None);
    };
    #[expect(clippy::cast_precision_loss, reason = "the size of a file")]
    let byte_offset = Number::new(anchor.byte_offset as f64);
    Ok(Some(StoredTurnPosition {
        agent_session_id: anchor.agent_session_id.clone(),
        byte_offset,
        started_at: iso_text(turn_started_at)?,
        opens_conversation: anchor.opens_conversation,
    }))
}

fn anchor_of(position: &StoredTurnPosition) -> TranscriptAnchor {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number that is not below zero, which reading it back made sure of"
    )]
    let byte_offset = position.byte_offset.get() as u64;
    TranscriptAnchor {
        agent_session_id: position.agent_session_id.clone(),
        byte_offset,
        opens_conversation: position.opens_conversation,
    }
}

/// `readsCarriedTurn`: whether the user's messages of the turn before the restart count for this one. They do when
/// the user wrote nothing in this one, the task was in the column already, and it is the same conversation.
#[must_use]
pub fn reads_carried_turn(
    own_read: &UserMessageRead,
    carried: &CarriedOwnerTurn,
    visit_started_at: Option<&str>,
    record_agent_session_id: Option<&str>,
) -> bool {
    let UserMessageRead::Readable { messages, .. } = own_read else {
        return false;
    };
    let zone = TimeZone::system();
    let is_before_visit = visit_started_at.is_some_and(|visit| {
        parse_date(&carried.position.started_at, &zone) < parse_date(visit, &zone)
    });
    messages.is_empty()
        && !is_before_visit
        && record_agent_session_id == Some(carried.position.agent_session_id.as_str())
}

/// Writes down where turns begin, and reads through those that a restart cut off.
pub struct CarriedTurns {
    pub reader: Rc<TurnReader>,
    pub reports: Rc<dyn Reports>,
}

impl CarriedTurns {
    fn report(&self, error: &Failure) {
        self.reports.report(SOURCE, &**error, &[], &[]);
    }

    /// `recordOpenTurn`: a turn began, or is over.
    pub fn record_open_turn(&self, turn: &TurnAnchored) {
        let write = || -> Result<(), Failure> {
            let Some(connection) = self.reader.databases.open(&turn.project_id) else {
                return Ok(());
            };
            let sessions = SessionRepository::new(&connection, &*self.reader.stamps);
            let position = stored_position_of(turn.anchor.as_ref(), turn.turn_started_at)?;
            Ok(sessions.set_open_turn(&turn.session_id, position.as_ref())?)
        };
        if let Err(error) = write() {
            self.report(&error);
        }
    }

    /// `carryInterruptedTurn`: the next session goes on with the turn of the last one.
    pub fn carry(
        &self,
        sessions: &SessionRepository<'_>,
        from_record_id: &str,
        to_record_id: &str,
    ) {
        match sessions.carry_open_turn(from_record_id, to_record_id) {
            Ok(None) => {}
            Ok(Some(carried)) => tracing::info!(
                "[SESSION_RECOVERY] Carried the turn a restart cut off from {} to {} (it spans {} earlier record(s)).",
                short(from_record_id),
                short(to_record_id),
                carried.record_ids.len()
            ),
            Err(error) => self.report(&error.into()),
        }
    }

    /// `takeCarriedOwnerTurn`: the turn the session goes on with. It is given once.
    #[must_use]
    pub fn take(
        &self,
        sessions: &SessionRepository<'_>,
        session_id: &str,
    ) -> Option<CarriedOwnerTurn> {
        sessions
            .take_carried_owner_turn(session_id)
            .unwrap_or_else(|error| {
                self.report(&error.into());
                None
            })
    }

    fn conversation_of(&self, turn: &TurnOfSession) -> Result<Option<String>, Failure> {
        let Some(connection) = self.reader.databases.open(&turn.project_id) else {
            return Err(database_not_open());
        };
        let sessions = SessionRepository::new(&connection, &*self.reader.stamps);
        let record = sessions.find_by_any_id(&turn.session_id)?;
        Ok(record.and_then(|record| record.agent_session_id))
    }

    /// `readUserMessagesWithCarriedTurn`: what the user wrote in this turn, or in the one it goes on with.
    pub async fn user_messages(
        &self,
        turn: &TurnOfSession,
        carried: Option<&CarriedOwnerTurn>,
        visit_started_at: Option<&str>,
    ) -> UserMessageRead {
        let own_read = self
            .reader
            .user_messages(turn, AGENT_REPLY_TIMEOUT_MS, &[])
            .await;
        let Some(carried) = carried else {
            return own_read;
        };
        let conversation = match self.conversation_of(turn) {
            Ok(conversation) => conversation,
            Err(error) => {
                self.report(&error);
                return own_read;
            }
        };
        let short_id = short(&turn.session_id);
        if !reads_carried_turn(
            &own_read,
            carried,
            visit_started_at,
            conversation.as_deref(),
        ) {
            tracing::info!(
                "[turn-end] Dropped the turn a restart cut off for session {short_id}: this turn decides on its own."
            );
            return own_read;
        }
        let whole_turn = TurnOfSession {
            transcript_anchor: Some(anchor_of(&carried.position)),
            ..turn.clone()
        };
        let read = self
            .reader
            .user_messages(&whole_turn, AGENT_REPLY_TIMEOUT_MS, &carried.record_ids)
            .await;
        tracing::info!(
            "[turn-end] Read session {short_id}'s messages from the turn a restart cut off."
        );
        match read {
            UserMessageRead::Readable {
                messages,
                interrupted_after,
                ..
            } => UserMessageRead::Readable {
                messages,
                carried_across_restart: true,
                interrupted_after,
            },
            UserMessageRead::Unreadable => UserMessageRead::Unreadable,
        }
    }
}

impl fmt::Debug for CarriedTurns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CarriedTurns")
            .finish_non_exhaustive()
    }
}
