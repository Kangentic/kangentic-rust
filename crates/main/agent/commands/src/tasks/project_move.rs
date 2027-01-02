//! Whether a task may go to another project, and what the user has to agree to first.
//!
//! The move makes a new task there and deletes this one. So a task that was started loses its agent, its conversation and
//! its worktree.

use kangentic_agent_launch::running_work::{
    ApprovalDeed, DeedVerb, NamedInQuestion, ProjectInQuestion,
};
use kangentic_shared_types::{Swimlane, SwimlaneRole, Task};
use kangentic_workflows::list_of;
use serde_json::Value;

use super::running_work_guard::{RunningWorkTeardown, work_at_risk};
use super::task_named;
use crate::artifacts::local_artifacts_move_refusal;
use crate::board_resolver::{OnBoard, board_to_change};
use crate::columns::column_resolver::{ColumnChoice, has_role};
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};

/// A task that is to go to another project.
#[derive(Debug, Clone, Copy)]
pub struct AskedMove<'a> {
    /// Its number or its id.
    pub task_id: &'a str,
    /// The column it lands in. To Do without one.
    pub column: Option<&'a str>,
    /// The board of the other project, by name or id.
    pub board: Option<&'a str>,
}

/// Where a task would land.
pub(super) struct PlannedMove {
    pub(super) task: Task,
    pub(super) on_board: OnBoard,
    pub(super) column: Swimlane,
    /// It has an agent, a worktree or a conversation, which do not go with it.
    pub(super) is_started: bool,
}

/// Where the task would land. Declined when it may not go. Only reads.
pub(super) fn plan_project_move(
    asked: AskedMove<'_>,
    source: &CommandContext,
    target: &CommandContext,
) -> Result<PlannedMove> {
    let task_id = asked.task_id;
    if task_id.is_empty() {
        return decline("taskId is required");
    }
    let (task, own_column, has_sessions) = {
        let database = source.database()?;
        let task = task_named(&source.tasks(&database), task_id)?;
        let own_column = source.swimlanes(&database).get_by_id(&task.swimlane_id)?;
        let sessions = source.sessions(&database).list_ids_for_task(&task.id)?;
        (task, own_column, !sessions.is_empty())
    };
    let is_in = |role| {
        let column = own_column.as_ref();
        column.is_some_and(|column| has_role(column, role))
    };
    check_can_move(&task, is_in(SwimlaneRole::Done), source)?;
    let board = asked.board.map(Value::from);
    let on_board = board_to_change(board.as_ref(), target, "The task did not move.")?;
    let column = {
        let database = target.database()?;
        let choice = ColumnChoice {
            refuse_done: Some("a relocated task cannot land there"),
            ..ColumnChoice::default()
        };
        let board_id = &on_board.board.id;
        let found = target.column(&database, board_id, asked.column, choice)?;
        found.swimlane
    };
    let has_worktree = || {
        let path = filled(task.worktree_path.as_deref());
        path.is_some_and(|path| source.app.files.size(path).is_ok())
    };
    let is_started = filled(task.session_id.as_deref()).is_some()
        || source.app.running_work.is_live_or_starting(&task.id)
        || has_worktree()
        || (has_sessions && !is_in(SwimlaneRole::Todo));
    Ok(PlannedMove {
        task,
        on_board,
        column,
        is_started,
    })
}

fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn check_can_move(task: &Task, is_in_done: bool, source: &CommandContext) -> Result<()> {
    let number = task.display_id;
    // The new task has another id and another number, and the links of the workflow would lead nowhere.
    if source.app.workflows.holds(task, &source.project_id) {
        return decline(format!(
            "Task #{number} is in a workflow and cannot be moved to another project. Remove it from the workflow first (kangentic_remove_from_workflow)."
        ));
    }
    if is_in_done || filled(task.archived_at.as_deref()).is_some() {
        return decline(format!(
            "Task #{number} is Done and cannot be moved to another project. Move it to To Do first if it has more work."
        ));
    }
    // They lie in this project's folder, below the id of this task.
    let artifacts = task.local_artifacts.as_ref();
    if artifacts.is_some_and(|artifacts| !artifacts.is_empty()) {
        return decline(format!(
            "Task #{number} has local artifacts, which cannot move to another project. Keep the task here, or ask the owner to delete its artifacts first."
        ));
    }
    Ok(())
}

/// Said to the user before the move and to the agent after it. The link is a pull request of the old project's repository.
pub(super) fn pull_request_stays_note(task: &Task) -> String {
    match filled(task.pr_url.as_deref()) {
        Some(url) => format!(" Its link to {url} does not go with it."),
        None => String::new(),
    }
}

/// One of the two projects of a move.
#[derive(Clone, Copy)]
pub struct ProjectInMove<'a> {
    pub context: &'a CommandContext,
    pub shown: &'a ProjectInQuestion,
}

/// What the user has to say yes to before a started task goes. `None` for a task that loses nothing.
///
/// # Errors
/// [`CommandError::Declined`] when the task may not go at all. Any other when that, or its running work, cannot be read.
pub async fn describe_project_move(
    asked: AskedMove<'_>,
    source: ProjectInMove<'_>,
    target: ProjectInMove<'_>,
) -> std::result::Result<Option<ApprovalDeed>, CommandError> {
    let PlannedMove {
        task,
        on_board,
        column,
        is_started,
    } = plan_project_move(asked, source.context, target.context)?;
    // The folder is asked too, because the list in the row can be older.
    if let Some(refusal) = local_artifacts_move_refusal(&task.id, source.context).await? {
        return decline(refusal);
    }
    if !is_started {
        return Ok(None);
    }
    let number = task.display_id;
    if source.context.caller.task_id.as_ref() == Some(&task.id) {
        return decline(format!(
            "You are working on task #{number}, and the move would end your session. Ask the user to have a Command Terminal move it."
        ));
    }
    let project_id = &source.context.project_id;
    let running_work = &source.context.app.running_work;
    let work = running_work.read(&task, project_id).await?;
    let lost = work_at_risk(&work, &RunningWorkTeardown::Delete);
    let would_be_lost = if lost.is_empty() {
        String::new()
    } else {
        format!(" It has {}, which would be lost.", list_of(&lost))
    };
    let subject = format!("project-move:{project_id}:{}", task.id);
    // A yes counts for what was lost when it was given. With more work than that the user is asked again.
    let mut key = vec![
        subject.clone(),
        target.context.project_id.clone(),
        on_board.board.id.clone(),
        column.id,
    ];
    key.extend(lost);
    let mut also_named = [source.shown.names(), target.shown.names()].concat();
    let mut place = target.shown.in_words();
    if let Some(board) = on_board.name() {
        place = format!("the board \"{board}\" in {place}");
        also_named.push(NamedInQuestion::Board {
            name: board.to_owned(),
        });
    }
    Ok(Some(ApprovalDeed {
        verb: DeedVerb::Move,
        subject,
        key: key.join("\n"),
        done_to: NamedInQuestion::Task { display_id: number },
        also_named,
        question: format!(
            "This moves task #{number} \"{}\" from {} to {place}. It becomes a new task there. Its conversation and worktree do not go with it.{}{would_be_lost}\nDo you want to move it?",
            task.title,
            source.shown.in_words(),
            pull_request_stays_note(&task),
        ),
    }))
}
