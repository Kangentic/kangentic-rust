//! What the automations of the app remember of a session's turns, as a start tells them.

use std::fmt;
use std::rc::Rc;

use kangentic_automations::turn_end::{CarriedTurns, RecapKind, RecapTurns, TypedMessages};
use kangentic_db_repositories::SessionRepository;

use super::outside::StartupTurns;

/// The records of the automations that a start writes to.
pub struct TurnRecords {
    pub typed: Rc<TypedMessages>,
    pub recaps: Rc<RecapTurns>,
    pub carried: Rc<CarriedTurns>,
}

impl fmt::Debug for TurnRecords {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TurnRecords")
            .finish_non_exhaustive()
    }
}

impl StartupTurns for TurnRecords {
    fn note_typed(&self, project_id: &str, session_id: &str, text: &str) {
        self.typed.record_in_project(project_id, session_id, text);
    }

    fn mark_recap(&self, session_id: &str) {
        self.recaps.mark(session_id, RecapKind::Expired);
    }

    fn carry_interrupted_turn(
        &self,
        sessions: &SessionRepository<'_>,
        from_record_id: &str,
        to_record_id: &str,
    ) {
        self.carried.carry(sessions, from_record_id, to_record_id);
    }
}
