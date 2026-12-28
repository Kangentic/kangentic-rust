//! Whether an agent's turn is over.

use kangentic_shared_types::ActivityState;

/// What the session manager knows about a session's turn.
pub trait SessionTurns {
    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    /// The turn ended, and only background work the agent left holds the session active.
    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool;
}

/// Whether the session's turn is over. `accept_held` also takes one that only background work holds open.
#[must_use]
pub fn is_turn_settled(turns: &dyn SessionTurns, session_id: &str, accept_held: bool) -> bool {
    turns.activity(session_id) == Some(ActivityState::Idle)
        || (accept_held && turns.is_turn_held_by_background_work(session_id))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde_json::json;

    use super::*;

    struct Turn {
        activity: Option<ActivityState>,
        held: bool,
        asked: Cell<u32>,
    }

    impl SessionTurns for Turn {
        fn activity(&self, _session_id: &str) -> Option<ActivityState> {
            self.activity
        }

        fn is_turn_held_by_background_work(&self, _session_id: &str) -> bool {
            self.asked.set(self.asked.get() + 1);
            self.held
        }
    }

    #[test]
    fn matches_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "turn-settled") {
            let turn = Turn {
                activity: case.argument(0),
                held: case.argument(1),
                asked: Cell::default(),
            };
            let answer = is_turn_settled(&turn, "s1", case.argument(2));
            case.assert_returns(&json!({ "answer": answer, "asked": turn.asked.get() }));
        }
    }
}
