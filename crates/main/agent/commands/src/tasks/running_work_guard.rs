//! Keeps an agent from ending another agent's work: `running-work-guard.ts`.

use std::fmt::Display;

use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval};
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{Swimlane, SwimlaneRole, Task};
use kangentic_workflows::list_of;

use crate::app::{TaskRunningWork, TaskWorktreeRead};
use crate::columns::column_resolver::has_role;
use crate::context::CommandContext;
use crate::error::Result;

/// What would end the work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunningWorkTeardown {
    Delete,
    Todo { column_name: String },
    Done { column_name: String },
}

/// `teardownOfColumn`. `None` for a column that ends no work, and for a move from one board's To Do to another's.
pub(crate) fn teardown_of_column(
    column: &Swimlane,
    from_column: Option<&Swimlane>,
) -> Option<RunningWorkTeardown> {
    let column_name = column.name.clone();
    if has_role(column, SwimlaneRole::Todo) {
        let is_from_to_do = from_column.is_some_and(|from| has_role(from, SwimlaneRole::Todo));
        (!is_from_to_do).then_some(RunningWorkTeardown::Todo { column_name })
    } else if has_role(column, SwimlaneRole::Done) {
        Some(RunningWorkTeardown::Done { column_name })
    } else {
        None
    }
}

/// `needsRunningWorkCheck`: an agent may end its own task's work, and nobody else's.
pub(crate) fn needs_running_work_check(context: &CommandContext, task: &Task) -> bool {
    context.caller.is_agent && context.caller.task_id.as_ref() != Some(&task.id)
}

/// `1 commit`, `2 commits`
pub(crate) fn counted<Count: Display + PartialEq + From<u8>>(count: Count, noun: &str) -> String {
    let ending = if count == Count::from(1) { "" } else { "s" };
    format!("{count} {noun}{ending}")
}

/// What would be lost, each in words: `2 uncommitted files`.
pub(super) fn work_at_risk(work: &TaskRunningWork, teardown: &RunningWorkTeardown) -> Vec<String> {
    const UNREADABLE: &str = "a worktree that could not be read";
    let mut items = Vec::new();
    if work.live_agent {
        items.push("a live agent".to_owned());
    }
    match &work.worktree {
        None => {}
        Some(TaskWorktreeRead::Unreadable) => items.push(UNREADABLE.to_owned()),
        Some(TaskWorktreeRead::Read {
            branch,
            base_branch,
            commits_not_on_base,
            uncommitted_files,
        }) => {
            // A task that is done keeps its branch.
            if !matches!(teardown, RunningWorkTeardown::Done { .. }) {
                match *commits_not_on_base {
                    None => items.push(UNREADABLE.to_owned()),
                    Some(0) => {}
                    Some(commits) => {
                        let place = match branch.as_ref().filter(|branch| !branch.is_empty()) {
                            Some(branch) => format!("on {branch}"),
                            None => "in its worktree".to_owned(),
                        };
                        items.push(format!(
                            "{} {place} not on {base_branch}",
                            counted(commits, "commit")
                        ));
                    }
                }
            }
            if *uncommitted_files > 0 {
                items.push(counted(*uncommitted_files, "uncommitted file"));
            }
        }
    }
    items
}

fn refusal_for(task: &Task, items: &[String], teardown: &RunningWorkTeardown) -> String {
    let (doing, action) = match teardown {
        RunningWorkTeardown::Delete => ("Deleting it".to_owned(), "delete it".to_owned()),
        RunningWorkTeardown::Todo { column_name } | RunningWorkTeardown::Done { column_name } => (
            format!("Moving it to {column_name}"),
            format!("move it to {column_name}"),
        ),
    };
    format!(
        "Refused: #{} \"{}\" has running work: {}. {doing} would end that work, so nothing was changed. Ask the user what to do. Only they can {action}, from the board. Do not retry this or work around it.",
        task.display_id,
        task.title,
        list_of(items)
    )
}

/// `runningWorkRefusal`
pub(crate) fn running_work_refusal(
    task: &Task,
    work: &TaskRunningWork,
    teardown: &RunningWorkTeardown,
) -> Option<String> {
    let items = work_at_risk(work, teardown);
    (!items.is_empty()).then(|| refusal_for(task, &items, teardown))
}

/// `refuseRunningWork`: why the task may not be reset, moved to Done or deleted. `None` when it may.
pub(crate) async fn refuse_running_work(
    context: &CommandContext,
    task: &Task,
    teardown: &RunningWorkTeardown,
    project_id: &str,
) -> Option<String> {
    match context.app.running_work.read(task, project_id).await {
        Ok(work) => running_work_refusal(task, &work, teardown),
        Err(error) => {
            let id = first_units(&task.id, 8);
            tracing::warn!(
                "[RUNNING-WORK] Could not read task {id}, so it counts as running: {error}"
            );
            let items = ["its running work, which could not be read".to_owned()];
            Some(refusal_for(task, &items, teardown))
        }
    }
}

/// `approveRunningWork`: the same, except that the owner can say yes to a reset.
pub(crate) async fn approve_running_work(
    context: &CommandContext,
    task: &Task,
    teardown: &RunningWorkTeardown,
    project_id: &str,
) -> Result<Option<String>> {
    let Some(refusal) = refuse_running_work(context, task, teardown, project_id).await else {
        return Ok(None);
    };
    if !matches!(teardown, RunningWorkTeardown::Todo { .. }) {
        return Ok(Some(refusal));
    }
    let asked = ApprovalTask {
        task_id: task.id.clone(),
        display_id: task.display_id,
        project_id: project_id.to_owned(),
    };
    refuse_unapproved_reset(context, &[asked], refusal).await
}

/// `refuseUnapprovedReset`. `None` when the owner said yes.
pub(crate) async fn refuse_unapproved_reset(
    context: &CommandContext,
    tasks: &[ApprovalTask],
    refusal: String,
) -> Result<Option<String>> {
    let Some(session_id) = context
        .caller
        .session_id
        .as_ref()
        .filter(|id| !id.is_empty())
    else {
        return Ok(Some(refusal));
    };
    let approval = context.app.running_work.approval(session_id, tasks).await;
    Ok(match approval? {
        OwnerApproval::Approved => None,
        OwnerApproval::Refused => Some(refusal),
        OwnerApproval::Unapproved { reply } => Some(reply),
    })
}
