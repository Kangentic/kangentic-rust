//! Why a person may not move a card its workflow moves, and the toast that says so.

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::workflows::{BoardStopFacts, is_stopped_on_board};
use kangentic_shared_types::{
    ActivityState, SessionStatus, Swimlane, SwimlaneRole, Task, WorkflowSummary,
};
use kangentic_ui_utils_board::board::board_workflow::{
    BoardWorkflow, MoveTarget, board_move_refusal, board_workflow_of,
};
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant};

use crate::open::{OpeningToast, OpeningToasts};

/// The session of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskSessionNow {
    pub status: SessionStatus,
    pub activity: Option<ActivityState>,
}

/// What the window's stores say of a workflow's tasks. Each is read at the click or the drop.
pub trait WorkflowStores {
    fn current_project_id(&self) -> Option<String>;
    /// The workflows of the open project that are not finished.
    fn summaries(&self) -> Rc<Vec<WorkflowSummary>>;
    /// The same of the other projects that a card's workflow is in, by project id.
    fn home_summaries(&self) -> Rc<IndexMap<String, Vec<WorkflowSummary>>>;
    fn session_of_task(&self, task_id: &str) -> Option<TaskSessionNow>;
    /// Whether the task's agent is starting.
    fn is_starting(&self, task_id: &str) -> bool;
    /// Opens the Workflows page on a workflow, and on one of its tasks. Back leads to where
    /// `currentWorkflowOrigin` says.
    fn open_workflow(&self, home_project_id: &str, workflow_id: &str, task_id: Option<&str>);
    /// Draws the workflow's links on the board, from this task.
    fn show_links(&self, task_id: &str, home_project_id: &str, workflow_id: &str);
}

fn is_in_workflow(task: &Task) -> bool {
    task.workflow_id.as_ref().is_some_and(|id| !id.is_empty())
}

/// The task's workflow, while it is loaded and not finished.
#[must_use]
pub fn board_workflow_now(task: &Task, stores: &dyn WorkflowStores) -> Option<BoardWorkflow> {
    if !is_in_workflow(task) {
        return None;
    }
    let (summaries, home_summaries) = (stores.summaries(), stores.home_summaries());
    board_workflow_of(
        &summaries,
        &home_summaries,
        task,
        stores.current_project_id().as_deref(),
    )
}

/// Whether the board has stopped the task, so a person may move it.
#[must_use]
pub fn task_stopped_now(
    task_id: &str,
    column_role: Option<SwimlaneRole>,
    stores: &dyn WorkflowStores,
) -> bool {
    let session = stores.session_of_task(task_id);
    is_stopped_on_board(BoardStopFacts {
        column_role,
        session_status: session.map(|session| session.status),
        activity: session.and_then(|session| session.activity),
        starting: stores.is_starting(task_id),
    })
}

fn move_target(swimlane: &Swimlane) -> MoveTarget<'_> {
    MoveTarget {
        id: &swimlane.id,
        role: swimlane.role.as_ref().and_then(|role| role.known()),
    }
}

/// Why a person may not move the card to that column. `None` allows it.
#[must_use]
pub fn refused_board_move(
    task: &Task,
    target_swimlane_id: &str,
    swimlanes: &[Swimlane],
    stores: &dyn WorkflowStores,
) -> Option<String> {
    if !is_in_workflow(task) || task.swimlane_id == target_swimlane_id {
        return None;
    }
    let find = |id: &str| swimlanes.iter().find(|lane| lane.id == id).map(move_target);
    let from_role = find(&task.swimlane_id).and_then(|lane| lane.role);
    let is_stopped = task_stopped_now(&task.id, from_role, stores);
    let workflow = board_workflow_now(task, stores);
    board_move_refusal(
        workflow.as_ref(),
        task,
        find(target_swimlane_id),
        is_stopped,
        from_role,
    )
}

/// Why a person may not restore the card from Done to that column.
#[must_use]
pub fn refused_restore(
    task: &Task,
    target: Option<&Swimlane>,
    stores: &dyn WorkflowStores,
) -> Option<String> {
    if !is_in_workflow(task) {
        return None;
    }
    let workflow = board_workflow_now(task, stores);
    let from_role = Some(SwimlaneRole::Done);
    board_move_refusal(
        workflow.as_ref(),
        task,
        target.map(move_target),
        false,
        from_role,
    )
}

/// Says why a move was refused, and draws the workflow's links. A click on the toast opens the workflow.
pub fn show_workflow_refusal(
    task: &Task,
    refusal: String,
    stores: &Rc<dyn WorkflowStores>,
    toasts: &dyn OpeningToasts,
) {
    let toast = TimedToastInput {
        title: t!("Workflow running"),
        message: Some(refusal),
        reported: None,
        variant: ToastVariant::Info,
    };
    let Some(place) = board_workflow_now(task, &**stores) else {
        toasts.add_toast(toast);
        return;
    };
    let (opener, opened, task_id) = (Rc::clone(stores), place.clone(), task.id.clone());
    toasts.add_opening_toast(OpeningToast {
        toast,
        is_persistent: false,
        on_open: Rc::new(move || {
            opener.open_workflow(&opened.home_project_id, &opened.workflow_id, Some(&task_id));
        }),
    });
    stores.show_links(&task.id, &place.home_project_id, &place.workflow_id);
}

/// Refuses a restore that the workflow does not allow, with its toast. True when it did.
#[must_use]
pub fn refuse_restore_if_locked(
    task: &Task,
    target: Option<&Swimlane>,
    stores: &Rc<dyn WorkflowStores>,
    toasts: &dyn OpeningToasts,
) -> bool {
    let refusal = refused_restore(task, target, &**stores).filter(|refusal| !refusal.is_empty());
    let is_refused = refusal.is_some();
    if let Some(refusal) = refusal {
        show_workflow_refusal(task, refusal, stores, toasts);
    }
    is_refused
}
