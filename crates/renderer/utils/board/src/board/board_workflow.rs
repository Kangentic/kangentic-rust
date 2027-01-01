//! A workflow's task as its board card reads it, and why a person may not move it.
//!
//! It reads the summaries of the board's workflows and never a whole workflow, so a card costs one lookup.

use indexmap::IndexMap;
use kangentic_shared_content::board::task_move_origin::is_move_by_a_person;
use kangentic_shared_domain::workflows::{
    WorkflowMoveCheck, WorkflowMoveOrigin, refusals, waiting_label, workflow_move_refusal,
};
use kangentic_shared_types::{
    Number, OrUnknown, SwimlaneRole, Task, Workflow, WorkflowBoardTask, WorkflowState,
    WorkflowSummary,
};
use serde::Serialize;

/// What a card shows of its workflow.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardWorkflow {
    pub workflow_id: String,
    pub home_project_id: String,
    pub title: String,
    pub color_slot: Number,
    pub state: OrUnknown<WorkflowState>,
    /// The tasks it waits for that are not done (`#413`).
    pub waiting_for: Vec<String>,
    /// Whether it has a link, either way.
    pub has_links: bool,
    /// Why its running workflow stalled on it, while it does.
    pub stall_reason: Option<String>,
}

/// Where a card's workflow facts are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardWorkflowSource<'a> {
    pub workflow: &'a Workflow,
    /// The task's own row in the summary.
    pub facts: Option<&'a WorkflowBoardTask>,
    pub home_project_id: &'a str,
}

/// The workflow of a card. `None` while it is not loaded, and once it is finished, since a finished one leaves
/// every list.
///
/// `summaries` are those of the board's project, and `home_summaries` those of the other projects, by project
/// id.
#[must_use]
pub fn board_workflow_source<'a>(
    summaries: &'a [WorkflowSummary],
    home_summaries: &'a IndexMap<String, Vec<WorkflowSummary>>,
    task: &'a Task,
    board_project_id: Option<&'a str>,
) -> Option<BoardWorkflowSource<'a>> {
    let not_empty = |id: &&str| !id.is_empty();
    let workflow_id = task.workflow_id.as_deref().filter(not_empty)?;
    let home_project_id = task.workflow_project_id.as_deref().or(board_project_id);
    let home_project_id = home_project_id.filter(not_empty)?;
    let list = if Some(home_project_id) == board_project_id {
        summaries
    } else {
        home_summaries.get(home_project_id)?
    };
    let summary = list
        .iter()
        .find(|summary| summary.workflow.id == workflow_id)?;
    Some(BoardWorkflowSource {
        workflow: &summary.workflow,
        facts: summary.board_tasks.get(&task.id),
        home_project_id,
    })
}

#[must_use]
pub fn to_board_workflow(source: &BoardWorkflowSource<'_>) -> BoardWorkflow {
    let BoardWorkflowSource {
        workflow, facts, ..
    } = source;
    BoardWorkflow {
        workflow_id: workflow.id.clone(),
        home_project_id: source.home_project_id.to_owned(),
        title: workflow.title.clone(),
        color_slot: workflow.color_slot,
        state: workflow.state.clone(),
        waiting_for: facts
            .map(|facts| facts.waiting_for.clone())
            .unwrap_or_default(),
        has_links: facts.is_some_and(|facts| facts.has_links),
        stall_reason: facts.and_then(|facts| facts.stall_reason.clone()),
    }
}

/// A card's workflow, read at a click or a drop.
#[must_use]
pub fn board_workflow_of(
    summaries: &[WorkflowSummary],
    home_summaries: &IndexMap<String, Vec<WorkflowSummary>>,
    task: &Task,
    board_project_id: Option<&str>,
) -> Option<BoardWorkflow> {
    let source = board_workflow_source(summaries, home_summaries, task, board_project_id)?;
    Some(to_board_workflow(&source))
}

/// Whether only its workflow moves this card: the workflow runs, and the card is neither stopped nor in Done.
#[must_use]
pub fn is_locked_on_board(
    workflow: &BoardWorkflow,
    stopped: bool,
    column_role: Option<SwimlaneRole>,
) -> bool {
    workflow.state == WorkflowState::Running && !stopped && column_role != Some(SwimlaneRole::Done)
}

/// The column a card would go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveTarget<'a> {
    pub id: &'a str,
    pub role: Option<SwimlaneRole>,
}

/// Why a person may not move this card to that column, in the user's language. `None` allows it.
#[must_use]
pub fn board_move_refusal(
    workflow: Option<&BoardWorkflow>,
    task: &Task,
    target: Option<MoveTarget<'_>>,
    stopped: bool,
    from_role: Option<SwimlaneRole>,
) -> Option<String> {
    let (workflow, target) = (workflow?, target?);
    let check = WorkflowMoveCheck {
        display_id: task.display_id,
        workflow_title: &workflow.title,
        workflow_state: workflow.state.clone(),
        origin: WorkflowMoveOrigin::Renderer,
        from_swimlane_id: &task.swimlane_id,
        from_role,
        to_swimlane_id: target.id,
        to_role: target.role,
        mover_is_task_agent: false,
        task_stopped: stopped,
    };
    workflow_move_refusal(&check, is_move_by_a_person).map(|refusal| refusal.show())
}

/// Whether an error of the main process is one of the lock's refusals for this task. The main process writes
/// errors in English, whatever language the user reads.
#[must_use]
pub fn is_workflow_lock_message(
    message: &str,
    display_id: Number,
    workflow: Option<&BoardWorkflow>,
) -> bool {
    let Some(workflow) = workflow else {
        return false;
    };
    let label = format!("#{display_id}");
    [
        refusals::pause_to_move(),
        refusals::locked(&label, &workflow.title),
        refusals::to_do_needs_remove(&label, &workflow.title),
        refusals::paused_for_agents(&label, &workflow.title),
    ]
    .iter()
    .any(|refusal| refusal.english() == message)
}

/// Stands in for a title while a refusal's own words are read. No title holds it.
const TITLE_SLOT: char = '\0';

/// A refusal of a person's own move, in the user's language, or `None` for any other error. It reads the
/// workflow's title out of the English sentence, so a window with no board can show it too.
#[must_use]
pub fn translated_workflow_refusal(message: &str, display_id: Number) -> Option<String> {
    if message == refusals::pause_to_move().english() {
        return Some(refusals::pause_to_move().show());
    }
    let label = format!("#{display_id}");
    let sentence = refusals::remove_first(&label, &TITLE_SLOT.to_string()).english();
    let (before_title, after_title) = sentence.split_once(TITLE_SLOT)?;
    if !message.starts_with(before_title) || !message.ends_with(after_title) {
        return None;
    }
    // The two ends can overlap when there is no title between them. `slice` gives empty for that.
    let workflow_title = message
        .get(before_title.len()..message.len() - after_title.len())
        .unwrap_or_default();
    Some(refusals::remove_first(&label, workflow_title).show())
}

/// Why Backlog and Archive are not offered. Each takes the task out of its workflow, which only Remove does.
#[must_use]
pub fn send_away_refusal(
    workflow: Option<&BoardWorkflow>,
    display_id: Number,
    stopped: bool,
) -> Option<String> {
    let workflow = workflow?;
    let label = format!("#{display_id}");
    let refusal = if workflow.state == WorkflowState::Running && !stopped {
        refusals::locked(&label, &workflow.title)
    } else {
        refusals::remove_first(&label, &workflow.title)
    };
    Some(refusal.show())
}

/// What a workflow task's footer says while it waits in To Do with no session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardWaiting {
    pub label: String,
    pub paused: bool,
}

#[must_use]
pub fn board_waiting(workflow: Option<&BoardWorkflow>) -> Option<BoardWaiting> {
    let workflow = workflow
        .filter(|of| of.state != WorkflowState::Draft && of.state != WorkflowState::Done)?;
    let waiting = waiting_label(
        &workflow.waiting_for,
        workflow.state == WorkflowState::Paused,
    );
    Some(BoardWaiting {
        label: waiting.label.show(),
        paused: waiting.paused,
    })
}
