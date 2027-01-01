//! `task-edit-note-delivery.ts`: tells a task's agent that somebody edited the task.

use std::rc::Rc;

use kangentic_db_repositories::{SessionRepository, SwimlaneRepository};
use kangentic_shared_types::{SessionRecordStatus, SessionStatus, SwimlaneRole, Task};

use super::{HeldMessages, HoldOutcome, HoldTaskMessage};
use crate::app::{Failure, InjectionOutcome};
use crate::turn_end::turn_app::TaskAgentState;
use crate::turn_end::{BackgroundPaste, PasteSource, short};

impl HeldMessages {
    /// `readAgentState`: the state, and the session when the task has a live one. `role` is that of the task's
    /// column, when the caller knows it.
    fn read_agent_state(
        &self,
        project_id: &str,
        task: &Task,
        role: Option<Option<SwimlaneRole>>,
    ) -> Result<(TaskAgentState, Option<String>), Failure> {
        let sessions = self.sessions();
        if let Some(live) = sessions.find_live_by_task(&task.id) {
            let state = if live.status == SessionStatus::Queued {
                TaskAgentState::Queued
            } else if !sessions.is_writable(&live.id) || sessions.is_agent_starting(&live.id) {
                TaskAgentState::Starting
            } else {
                TaskAgentState::Running
            };
            return Ok((state, Some(live.id)));
        }
        if task.archived_at.is_some() {
            return Ok((TaskAgentState::None, None));
        }
        let connection = self.parts.databases.get(project_id)?;
        let stamps = &*self.parts.stamps;
        let role = match role {
            Some(role) => role,
            None => {
                let column =
                    SwimlaneRepository::new(&connection, stamps).get_by_id(&task.swimlane_id)?;
                column
                    .and_then(|column| column.role)
                    .and_then(|role| role.known())
            }
        };
        if !self.rules().agent_can_run(task, role) {
            return Ok((TaskAgentState::None, None));
        }
        let latest = SessionRepository::new(&connection, stamps).get_latest_for_task(&task.id)?;
        let is_queued = latest
            .as_ref()
            .is_some_and(|latest| latest.status == SessionRecordStatus::Queued);
        let state = if is_queued {
            TaskAgentState::Queued
        } else if self.rules().can_resume(latest.as_ref()) {
            TaskAgentState::Suspended
        } else {
            TaskAgentState::None
        };
        Ok((state, None))
    }

    /// `taskAgentState`
    ///
    /// # Errors
    /// When the project's database refuses.
    pub fn agent_state(
        &self,
        project_id: &str,
        task: &Task,
        role: Option<Option<SwimlaneRole>>,
    ) -> Result<TaskAgentState, Failure> {
        Ok(self.read_agent_state(project_id, task, role)?.0)
    }

    /// `deliverTaskEditNote`. The note goes to a running agent, and waits for any other.
    ///
    /// # Errors
    /// When the project's database refuses.
    pub fn deliver_edit_note(
        self: &Rc<Self>,
        project_id: &str,
        task: &Task,
        note: &str,
    ) -> Result<TaskAgentState, Failure> {
        let (state, live_session_id) = self.read_agent_state(project_id, task, None)?;
        if state == TaskAgentState::None {
            return Ok(state);
        }
        let number = task.display_id;
        let input = HoldTaskMessage {
            project_id: project_id.to_owned(),
            task_id: task.id.clone(),
            message: note.to_owned(),
            ..HoldTaskMessage::default()
        };
        let hold = move |held: &Rc<Self>| -> Result<(), Failure> {
            if let HoldOutcome::Refused { error } = held.hold(&input, None)? {
                tracing::warn!(
                    "[held-messages] An edit note for task #{number} was not held: {error}"
                );
            }
            Ok(())
        };
        let Some(session_id) = live_session_id.filter(|_| state == TaskAgentState::Running) else {
            hold(self)?;
            return Ok(state);
        };
        let (held, task_id) = (self.clone(), task.id.clone());
        self.parts.messages.paste_in_background(BackgroundPaste {
            task_id: task.id.clone(),
            session_id,
            message: note.to_owned(),
            on_outcome: Box::new(move |report| {
                if report.outcome == InjectionOutcome::Confirmed || report.may_have_reached_agent {
                    return;
                }
                if let Err(error) = hold(&held) {
                    tracing::error!(
                        "[agent-message] Outcome handler threw for task {}: {error}",
                        short(&task_id)
                    );
                }
            }),
            accept_held: false,
            into_running_turn: false,
            source: PasteSource::Automation,
            on_entered: None,
        });
        Ok(state)
    }
}
