//! Who may move a task of a workflow now: `workflow-lock-check.ts`.

use kangentic_pty_lifecycle::turn_settled;
use kangentic_shared_content::board::task_move_origin::is_move_by_a_person;
use kangentic_shared_domain::workflows::{
    WorkflowMoveCheck, WorkflowMoveOrigin, refusals, workflow_move_refusal,
};
use kangentic_shared_types::{
    SessionStatus, Swimlane, SwimlaneRole, Task, Workflow, WorkflowState,
};

use crate::error::Result;
use crate::service::board_remap::board_move_wait_refusal;
use crate::service::first_eight;
use crate::service::home::{given, is_archived};
use crate::turn::step_condition::role_of;
use crate::workflows::Workflows;

const UNKNOWN_WORKFLOW: &str = "its workflow";

/// A task that somebody wants to move.
#[derive(Debug, Clone, Copy)]
pub struct WorkflowMove<'a> {
    pub project_id: &'a str,
    pub task: &'a Task,
    pub to_swimlane_id: &'a str,
    pub origin: WorkflowMoveOrigin,
    /// The task's own agent asks.
    pub mover_is_task_agent: bool,
}

/// An archived task counts as done, wherever its card is.
fn role_of_place(task: &Task, column: Option<&Swimlane>) -> Option<SwimlaneRole> {
    if is_archived(task) {
        return Some(SwimlaneRole::Done);
    }
    column.and_then(role_of)
}

fn refusal(
    asked: WorkflowMove<'_>,
    workflow: &Workflow,
    from: Option<&Swimlane>,
    to: Option<&Swimlane>,
    task_stopped: bool,
) -> Option<String> {
    let check = WorkflowMoveCheck {
        display_id: asked.task.display_id,
        workflow_title: &workflow.title,
        workflow_state: workflow.state.clone(),
        origin: asked.origin,
        from_swimlane_id: &asked.task.swimlane_id,
        from_role: role_of_place(asked.task, from),
        to_swimlane_id: asked.to_swimlane_id,
        to_role: to.and_then(role_of),
        mover_is_task_agent: asked.mover_is_task_agent,
        task_stopped,
    };
    workflow_move_refusal(&check, is_move_by_a_person).map(|refusal| refusal.english())
}

fn by_a_person(origin: WorkflowMoveOrigin) -> bool {
    is_move_by_a_person(origin.into())
}

impl Workflows {
    /// `checkWorkflowMove`: why the task may not move now. A workflow that cannot be read stops no move.
    ///
    /// # Errors
    /// When the board cannot be read.
    pub fn check_move(&self, asked: WorkflowMove<'_>) -> Result<Option<String>> {
        let WorkflowMove {
            project_id, task, ..
        } = asked;
        let workflow = match self.workflow_of_task(task, project_id) {
            Ok(Some(workflow)) => workflow,
            Ok(None) => return Ok(None),
            Err(error) => {
                self.report(&error, "lock_read");
                tracing::warn!(
                    "[WORKFLOW-LOCK] Could not read workflow {} for task {}, so the move is allowed: {error}",
                    task.workflow_id.as_deref().unwrap_or_default(),
                    first_eight(&task.id)
                );
                return Ok(None);
            }
        };
        let database = self.database(project_id)?;
        let columns = self.columns_in(&database).list_all()?;
        let column = |id: &str| columns.iter().find(|column| column.id == id);
        let from = column(&task.swimlane_id);
        let task_stopped = by_a_person(asked.origin)
            && workflow.state == WorkflowState::Running
            && from.is_some_and(|from| self.is_task_stopped(task, from));
        let to = column(asked.to_swimlane_id);
        let refused = refusal(asked, &workflow, from, to, task_stopped);
        if refused.is_some() || workflow.state == WorkflowState::Done {
            return Ok(refused);
        }
        Ok(board_move_wait_refusal(
            task,
            &columns,
            asked.to_swimlane_id,
        ))
    }

    /// `isReopenMove`: a person takes the task out of Done to work on it again.
    #[must_use]
    pub fn is_reopen_move(
        &self,
        project_id: &str,
        task: &Task,
        to_swimlane_id: &str,
        origin: WorkflowMoveOrigin,
    ) -> bool {
        if given(task.workflow_id.as_ref()).is_none() || !by_a_person(origin) {
            return false;
        }
        let read = || -> Result<bool> {
            let database = self.database(project_id)?;
            let columns = self.columns_in(&database);
            let from = columns.get_by_id(&task.swimlane_id)?;
            let to = columns.get_by_id(to_swimlane_id)?;
            Ok(
                role_of_place(task, from.as_ref()) == Some(SwimlaneRole::Done)
                    && to.is_some_and(|to| role_of(&to).is_none()),
            )
        };
        // The original says no when the board cannot be read, and reports nothing.
        read().unwrap_or(false)
    }

    /// `checkWorkflowMoveForAgent`: the same question for an agent's tool, before it moves anything.
    #[must_use]
    pub fn check_move_for_agent(
        &self,
        project_id: &str,
        task: &Task,
        to_swimlane_id: &str,
        mover_is_task_agent: bool,
    ) -> Option<String> {
        let read = || -> Result<Option<String>> {
            let Some(workflow) = self.workflow_of_task(task, project_id)? else {
                return Ok(None);
            };
            let database = self.database(project_id)?;
            let columns = self.columns_in(&database);
            let to = columns.get_by_id(to_swimlane_id)?;
            let from = columns.get_by_id(&task.swimlane_id)?;
            let asked = WorkflowMove {
                project_id,
                task,
                to_swimlane_id,
                origin: WorkflowMoveOrigin::Agent,
                mover_is_task_agent,
            };
            let refused = refusal(asked, &workflow, from.as_ref(), to.as_ref(), false);
            if refused.is_some() || workflow.state == WorkflowState::Done {
                return Ok(refused);
            }
            let columns = columns.list_all()?;
            Ok(board_move_wait_refusal(task, &columns, to_swimlane_id))
        };
        // The move itself asks again, and says what failed.
        read().unwrap_or_default()
    }

    /// `workflowTitleOf`
    #[must_use]
    pub fn workflow_title_of(&self, task: &Task, project_id: &str) -> String {
        let title = match self.workflow_of_task(task, project_id) {
            Ok(workflow) => workflow.map(|workflow| workflow.title),
            Err(error) => {
                self.report(&error, "lock_title_read");
                None
            }
        };
        title.unwrap_or_else(|| UNKNOWN_WORKFLOW.to_owned())
    }

    /// `taskHoldRefusal`: why the automations of a workflow's task cannot be paused.
    #[must_use]
    pub fn task_hold_refusal(&self, task: &Task, project_id: &str) -> Option<String> {
        let title = match self.workflow_of_task(task, project_id) {
            Ok(workflow) => {
                let workflow = workflow?;
                let state = workflow.state.known();
                if !matches!(state, Some(WorkflowState::Running | WorkflowState::Paused)) {
                    return None;
                }
                workflow.title
            }
            Err(error) => {
                self.report(&error, "hold_refusal_read");
                UNKNOWN_WORKFLOW.to_owned()
            }
        };
        let label = format!("#{}", task.display_id);
        Some(refusals::no_task_hold(&label, &title).english())
    }

    /// `readTaskForWorkflowPrecheck`
    #[must_use]
    pub fn read_task_for_precheck(&self, project_id: &str, task_id: &str) -> Option<Task> {
        let database = self.database(project_id).ok()?;
        self.tasks_in(&database).get_by_id(task_id).ok()?
    }

    /// `isWorkflowTaskStopped`: nothing works on the task, and nothing is about to.
    #[must_use]
    pub fn is_task_stopped(&self, task: &Task, column: &Swimlane) -> bool {
        if role_of(column).is_some() || self.is_anything_pending(&task.id) {
            return false;
        }
        let sessions = &self.app.sessions;
        let Some(session) = sessions.find_live_by_task(&task.id) else {
            return !sessions.has_live_or_starting(&task.id);
        };
        session.status != SessionStatus::Queued
            && self.is_turn_settled(&session.id, false)
            && !sessions.is_blocked_for_automated_keys(&session.id)
    }

    fn is_anything_pending(&self, task_id: &str) -> bool {
        let deliveries = &self.app.deliveries;
        deliveries.has_turn_end_group(task_id)
            || deliveries.has_move_follow_up(task_id)
            || deliveries.has_pending_message(task_id)
            || deliveries.has_pending_submit(task_id)
            || deliveries.is_starting(task_id)
    }

    pub(crate) fn is_turn_settled(&self, session_id: &str, accept_held: bool) -> bool {
        turn_settled::is_turn_settled(&*self.app.sessions, session_id, accept_held)
    }
}
