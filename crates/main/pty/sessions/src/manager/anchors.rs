//! Where in its transcript each turn began, and what a task's earlier runs add up to.

use kangentic_activity_tracking::TurnStartCause;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_shared_types::{Number, OpeningPromptDelivery, Session};
use kangentic_usage_stats::ToolCallTotals;
use serde::{Deserialize, Serialize};

use super::SessionManager;
use crate::events::{ManagerEvent, TurnAnchor};

/// `TranscriptPositionSample`: how far the transcript was read when the session went idle.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct IdlePosition {
    anchor: Option<TranscriptAnchor>,
    /// More of it is still to be read.
    settling: bool,
}

impl IdlePosition {
    /// `isFixedIdleCopy(copy)`
    const fn is_fixed(&self) -> bool {
        self.anchor.is_some() && !self.settling
    }
}

/// `TurnTranscriptAnchor`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct OpenTurn {
    started_at: Number,
    pub(super) anchor: Option<TranscriptAnchor>,
    /// A read was under way when the turn began, and what it finds belongs before the turn.
    follows_read_in_flight: bool,
}

/// Where the turns of one session began, for the app that goes on with it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct CarriedAnchors {
    idle_position: Option<IdlePosition>,
    open_turn: Option<OpenTurn>,
    work_turn_start: Option<Number>,
}

impl SessionManager {
    pub(super) fn carried_anchors(&self, session_id: &str) -> CarriedAnchors {
        let open_turn = self.open_turns.borrow().get(session_id).cloned();
        CarriedAnchors {
            idle_position: self.idle_positions.borrow().get(session_id).cloned(),
            // The read that was under way ends with this app.
            open_turn: open_turn.map(|turn| OpenTurn {
                follows_read_in_flight: false,
                ..turn
            }),
            work_turn_start: self.work_turn_starts.borrow().get(session_id).copied(),
        }
    }

    pub(super) fn take_over_anchors(&self, session_id: &str, carried: CarriedAnchors) {
        let id = || session_id.to_owned();
        self.idle_positions
            .borrow_mut()
            .extend(carried.idle_position.map(|position| (id(), position)));
        self.open_turns
            .borrow_mut()
            .extend(carried.open_turn.map(|turn| (id(), turn)));
        self.work_turn_starts
            .borrow_mut()
            .extend(carried.work_turn_start.map(|started_at| (id(), started_at)));
    }

    pub(super) fn sample_transcript_position(&self, session_id: &str) -> IdlePosition {
        let positions = self.positions.borrow().clone();
        positions.map_or_else(IdlePosition::default, |positions| IdlePosition {
            anchor: positions.transcript_position(session_id),
            settling: positions.has_pending_read(session_id),
        })
    }

    fn is_trail_read_in_flight(&self, session_id: &str) -> bool {
        let positions = self.positions.borrow().clone();
        positions.is_some_and(|positions| positions.has_read_in_flight(session_id))
    }

    /// `transcriptReadLanded(sessionId)`
    pub fn transcript_read_landed(&self, session_id: &str) {
        let copy = self.idle_positions.borrow().get(session_id).cloned();
        if let Some(copy) = copy.filter(|copy| !copy.is_fixed()) {
            let sample = self.sample_transcript_position(session_id);
            let position = IdlePosition {
                anchor: sample.anchor.or(copy.anchor),
                settling: sample.settling,
            };
            self.idle_positions
                .borrow_mut()
                .insert(session_id.to_owned(), position);
        }
        let turn = self.open_turns.borrow().get(session_id).cloned();
        let Some(turn) = turn.filter(|turn| turn.follows_read_in_flight) else {
            return;
        };
        let anchor = self
            .sample_transcript_position(session_id)
            .anchor
            .or_else(|| turn.anchor.clone());
        let place = |anchor: &Option<TranscriptAnchor>| {
            let anchor = anchor.as_ref();
            anchor.map(|anchor| (anchor.agent_session_id.clone(), anchor.byte_offset))
        };
        let has_moved = place(&anchor) != place(&turn.anchor);
        if let Some(open) = self.open_turns.borrow_mut().get_mut(session_id) {
            open.follows_read_in_flight = false;
            open.anchor.clone_from(&anchor);
        }
        if has_moved {
            self.announce_turn_anchor(session_id, anchor, Some(turn.started_at));
        }
    }

    /// `transcriptReadDropped(sessionId)`
    pub fn transcript_read_dropped(&self, session_id: &str) {
        if let Some(turn) = self.open_turns.borrow_mut().get_mut(session_id) {
            turn.follows_read_in_flight = false;
        }
    }

    pub(super) fn note_turn_started(
        &self,
        session_id: &str,
        started_at: Number,
        cause: TurnStartCause,
    ) {
        if cause != TurnStartCause::PlanApproval {
            self.work_turn_starts
                .borrow_mut()
                .insert(session_id.to_owned(), started_at);
        }
        let (anchor, may_still_move) = match cause {
            TurnStartCause::Seed => (self.seed_turn_anchor(session_id), false),
            TurnStartCause::Idle => {
                let copy = self.idle_positions.borrow_mut().remove(session_id);
                let may_still_move = !copy.as_ref().is_some_and(IdlePosition::is_fixed);
                let anchor = copy
                    .and_then(|copy| copy.anchor)
                    .or_else(|| self.sample_transcript_position(session_id).anchor);
                (anchor, may_still_move)
            }
            TurnStartCause::PlanApproval => {
                (self.sample_transcript_position(session_id).anchor, true)
            }
        };
        let turn = OpenTurn {
            started_at,
            anchor: anchor.clone(),
            follows_read_in_flight: may_still_move && self.is_trail_read_in_flight(session_id),
        };
        self.open_turns
            .borrow_mut()
            .insert(session_id.to_owned(), turn);
        self.announce_turn_anchor(session_id, anchor, Some(started_at));
    }

    /// An agent that starts with its prompt opens a conversation this app named.
    fn seed_turn_anchor(&self, session_id: &str) -> Option<TranscriptAnchor> {
        let session = self.registry.get(session_id)?;
        let starts_with_prompt = matches!(
            session.opening_prompt,
            Some(OpeningPromptDelivery::CommandLine | OpeningPromptDelivery::Typed)
        );
        if !session.minted_agent_session_id || !starts_with_prompt {
            return None;
        }
        let agent_session_id = session.agent_session_id.borrow().clone();
        Some(TranscriptAnchor {
            agent_session_id: agent_session_id.filter(|id| !id.is_empty())?,
            byte_offset: 0,
            opens_conversation: true,
        })
    }

    /// `reannounceOpenTurn(sessionId)`
    pub fn reannounce_open_turn(&self, session_id: &str) {
        let turn = self.open_turns.borrow().get(session_id).cloned();
        if let Some(turn) = turn.filter(|turn| turn.anchor.is_some()) {
            self.announce_turn_anchor(session_id, turn.anchor, Some(turn.started_at));
        }
    }

    fn announce_turn_anchor(
        &self,
        session_id: &str,
        anchor: Option<TranscriptAnchor>,
        started_at: Option<Number>,
    ) {
        let session = self.registry.get(session_id);
        let session = session.filter(|session| !session.transient && !session.task_id.is_empty());
        if let Some(session) = session {
            let turn_started_at = started_at.filter(|_| anchor.is_some());
            self.emit(&ManagerEvent::TurnAnchor(Box::new(TurnAnchor {
                session_id: session_id.to_owned(),
                task_id: session.task_id.clone(),
                project_id: session.project_id.clone(),
                anchor,
                turn_started_at,
            })));
        }
    }

    /// The anchor of a turn that is over.
    pub(super) fn take_turn_anchor(
        &self,
        session_id: &str,
        started_at: Option<Number>,
    ) -> Option<TranscriptAnchor> {
        let turn = self.open_turns.borrow_mut().remove(session_id)?;
        self.announce_turn_anchor(session_id, None, None);
        turn.anchor.filter(|_| Some(turn.started_at) == started_at)
    }

    pub(super) fn peek_turn_anchor(
        &self,
        session_id: &str,
        started_at: Option<Number>,
    ) -> Option<TranscriptAnchor> {
        let turns = self.open_turns.borrow();
        let turn = turns.get(session_id)?;
        turn.anchor
            .clone()
            .filter(|_| Some(turn.started_at) == started_at)
    }

    pub(super) fn forget_anchors(&self, session_id: &str) {
        self.idle_positions.borrow_mut().remove(session_id);
        self.open_turns.borrow_mut().remove(session_id);
        self.work_turn_starts.borrow_mut().remove(session_id);
    }

    pub(super) fn refresh_earlier_totals(
        &self,
        session_id: &str,
    ) -> Option<(Session, ToolCallTotals)> {
        let runs = self.earlier_runs.borrow().clone()?;
        let session = self.registry.get(session_id)?;
        if session.transient {
            return None;
        }
        let session = session.to_session();
        match runs.read_tool_totals(&session) {
            Ok(totals) => {
                self.telemetry
                    .set_earlier_tool_call_count(session_id, totals.tool_call_count);
                Some((session, totals))
            }
            Err(error) => {
                self.report(&error, "earlier_run_totals");
                None
            }
        }
    }

    pub(super) fn load_earlier_runs_of(&self, session_id: &str) {
        let refreshed = self.refresh_earlier_totals(session_id);
        let runs = self.earlier_runs.borrow().clone();
        if let (Some((session, _)), Some(runs)) = (refreshed, runs) {
            runs.fill_missing_result_tokens(&session);
        }
    }
}
