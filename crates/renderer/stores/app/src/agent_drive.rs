//! Which Browser panes an agent works in now: `agent-drive-store.ts`.

use indexmap::IndexMap;

use crate::Shared;
use crate::handle::state;

state! {
    /// The panes agents drive, by the id of their session.
    AgentDriveState,
    /// The parts of [`AgentDriveState`].
    AgentDriveField {
        driving_session_ids: Shared<Vec<String>> = DrivingSessionIds "drivingSessionIds",
        /// What the agent does there, in its words. A reason stays when the agent is done, so the label that
        /// fades out keeps its text.
        drive_reasons: Shared<IndexMap<String, String>> = DriveReasons "driveReasons",
        /// How often the person took over.
        user_interrupts: Shared<IndexMap<String, u32>> = UserInterrupts "userInterrupts",
    }
}

impl AgentDriveState {
    /// Marks a pane as driven or not. `reason` is `None` when the caller says nothing about it, which leaves
    /// the last one, and `Some(None)` when there is none.
    pub fn set_agent_driving(
        &mut self,
        session_id: &str,
        driving: bool,
        reason: Option<Option<&str>>,
    ) {
        if driving != self.is_driving(Some(session_id)) {
            self.driving_session_ids.change(|ids| {
                if driving {
                    ids.push(session_id.to_owned());
                } else {
                    ids.retain(|id| id != session_id);
                }
            });
        }
        let Some(reason) = reason.filter(|_| driving) else {
            return;
        };
        let reason = reason.filter(|text| !text.is_empty());
        if self.reason(Some(session_id)) == reason {
            return;
        }
        self.drive_reasons.change(|reasons| {
            if let Some(text) = reason {
                reasons.insert(session_id.to_owned(), text.to_owned());
            } else {
                reasons.shift_remove(session_id);
            }
        });
    }

    pub fn note_user_interrupt(&mut self, session_id: &str) {
        self.user_interrupts
            .change(|interrupts| *interrupts.entry(session_id.to_owned()).or_default() += 1);
    }

    /// `useAgentDriveReason`
    #[must_use]
    pub fn reason(&self, session_id: Option<&str>) -> Option<&str> {
        self.drive_reasons.get(session_id?).map(String::as_str)
    }

    /// `useIsAgentDrivingSession`
    #[must_use]
    pub fn is_driving(&self, session_id: Option<&str>) -> bool {
        session_id
            .is_some_and(|session_id| self.driving_session_ids.iter().any(|id| id == session_id))
    }
}
