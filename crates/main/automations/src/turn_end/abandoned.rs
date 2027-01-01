//! `turn-end/abandoned-turns.ts`: finished turns that nobody judged, because newer work began first.

use std::cell::RefCell;
use std::collections::HashMap;

use kangentic_workflows::turn::turn_app::EndedTaskTurn;

/// A finished turn that waits for the work after it to end.
#[derive(Debug, Clone, PartialEq)]
pub struct AbandonedTurn {
    pub turn: EndedTaskTurn,
    pub column_id: String,
    /// Its background work held it before it ended, and that was told.
    pub was_held: bool,
    /// The two counts of the session when the turn ended.
    pub user_work_mark: u64,
    pub turn_end_mark: u64,
}

/// By session.
#[derive(Debug, Default)]
pub struct AbandonedTurns {
    user_work: RefCell<HashMap<String, u64>>,
    turn_ends: RefCell<HashMap<String, u64>>,
    turns: RefCell<HashMap<String, AbandonedTurn>>,
}

fn count(counts: &RefCell<HashMap<String, u64>>, session_id: &str) {
    *counts
        .borrow_mut()
        .entry(session_id.to_owned())
        .or_default() += 1;
}

fn mark(counts: &RefCell<HashMap<String, u64>>, session_id: &str) -> u64 {
    counts.borrow().get(session_id).copied().unwrap_or_default()
}

impl AbandonedTurns {
    /// `noteUserWork`: the user gave the session something to do, or stopped it.
    pub fn note_user_work(&self, session_id: &str) {
        count(&self.user_work, session_id);
    }

    /// `userWorkMark`
    #[must_use]
    pub fn user_work_mark(&self, session_id: &str) -> u64 {
        mark(&self.user_work, session_id)
    }

    /// `noteTurnEnded`. A newer end takes the place of an earlier one.
    pub fn note_turn_ended(&self, session_id: &str) {
        count(&self.turn_ends, session_id);
        self.turns.borrow_mut().remove(session_id);
    }

    /// `turnEndMark`
    #[must_use]
    pub fn turn_end_mark(&self, session_id: &str) -> u64 {
        mark(&self.turn_ends, session_id)
    }

    /// `noteAbandonedTurn`. It is not kept when another turn ended since.
    pub fn note(&self, abandoned: AbandonedTurn) {
        let session_id = &abandoned.turn.session_id;
        if self.turn_end_mark(session_id) == abandoned.turn_end_mark {
            self.turns
                .borrow_mut()
                .insert(session_id.clone(), abandoned);
        }
    }

    /// `hasAbandonedTurn`
    #[must_use]
    pub fn has(&self, session_id: &str) -> bool {
        self.turns.borrow().contains_key(session_id)
    }

    /// `takeAbandonedTurn`
    #[must_use]
    pub fn take(&self, session_id: &str) -> Option<AbandonedTurn> {
        self.turns.borrow_mut().remove(session_id)
    }

    /// `forgetAbandonedTurnsForTask`
    pub fn forget_task(&self, task_id: &str) {
        let mut turns = self.turns.borrow_mut();
        turns.retain(|_, abandoned| abandoned.turn.task_id != task_id);
    }

    /// `forgetAbandonedTurnSession`
    pub fn forget_session(&self, session_id: &str) {
        self.turns.borrow_mut().remove(session_id);
        self.user_work.borrow_mut().remove(session_id);
        self.turn_ends.borrow_mut().remove(session_id);
    }
}
