//! The tasks of a board: `task-crud.ts`, `task-archive.ts` and the first step of `task-move.ts`, without what
//! starts or ends an agent, a worktree or a workflow.

use std::time::{Duration, Instant};

use kangentic_agent_launch::issue_links::{canonical_issue_links, issue_link_removals};
use kangentic_artifact_viewer::bridge::messages::tasks as messages;
use kangentic_database::write_transaction;
use kangentic_db_repositories::NewAttachment;
use kangentic_shared_content::board::restore_lane_order::restored_lane_order;
use kangentic_shared_content::board::task_description_limit::task_description_refusal;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    BoardArchivedPreview, Number, OrUnknown, Task, TaskArtifactChanges, TaskArtifactInput,
    TaskArtifactSource, TaskBulkDeleteFailure, TaskBulkDeleteProgress, TaskBulkDeleteResult, TaskCreateInput,
    TaskIssueLink, TaskIssueLinkChanges, TaskMoveInput, TaskMoveProvenance, TaskMoveRecordOrigin,
    TaskUnarchiveInput, TaskUpdateInput,
};
use serde_json::{Value, json};

use super::desk::{Desk, DeskError, OpenedProject, Result};
use crate::messages::is_done;

/// The least time between two reports of a bulk delete, but for the first and the last.
const PROGRESS_THROTTLE: Duration = Duration::from_millis(100);

/// `assertDescriptionFits`.
fn fits(description: Option<&str>, before: Option<&str>) -> Result<()> {
    match description.and_then(|description| task_description_refusal(description, before)) {
        Some(refusal) => Err(DeskError::Refusal(refusal)),
        None => Ok(()),
    }
}

/// `chosenArtifactInputs`: only the link and the name are the user's to say.
fn chosen(given: Vec<TaskArtifactInput>) -> Vec<TaskArtifactInput> {
    let chosen = given.into_iter().map(|given| TaskArtifactInput {
        name_from: None,
        account_id: None,
        ..given
    });
    chosen.collect()
}

pub fn count(items: usize) -> Number {
    Number::new(f64::from(u32::try_from(items).unwrap_or(u32::MAX)))
}

pub fn list(desk: &Desk, asked: messages::List) -> Result<Vec<Task>> {
    Ok(desk.project(None)?.tasks().list(asked.swimlane_id.as_deref())?)
}

pub fn list_archived(desk: &Desk, _: messages::ListArchived) -> Result<Vec<Task>> {
    Ok(desk.project(None)?.tasks().list_archived()?)
}

pub fn list_archived_preview(
    desk: &Desk,
    asked: messages::ListArchivedPreview,
) -> Result<BoardArchivedPreview> {
    Ok(desk.project(None)?.tasks().list_archived_preview(asked.limit)?)
}

pub fn create(desk: &Desk, messages::Create { input, project_id }: messages::Create) -> Result<Task> {
    let project = desk.project(project_id.as_deref())?;
    let TaskCreateInput {
        artifacts,
        pending_attachments,
        ..
    } = input.clone();
    let input = TaskCreateInput {
        artifacts: artifacts.map(chosen),
        pending_attachments: None,
        artifact_source: None,
        ..input
    };
    fits(Some(&input.description), None)?;
    let tasks = project.tasks();
    let task = tasks.create(input)?;
    for file in pending_attachments.iter().flatten() {
        let file = NewAttachment {
            filename: &file.filename,
            base64_data: &file.data,
            media_type: &file.media_type,
        };
        project.attachments().add(&project.about.path, &task.id, file)?;
    }
    Ok(tasks.get_by_id(&task.id)?.unwrap_or(task))
}

pub fn update(desk: &Desk, messages::Update { input, project_id }: messages::Update) -> Result<Task> {
    let project = desk.project(project_id.as_deref())?;
    let tasks = project.tasks();
    let existing = tasks.get_by_id(&input.id)?;
    let before = existing.as_ref().map(|task| task.description.as_str());
    fits(input.description.as_deref(), before)?;
    let artifact_changes = input.artifact_changes.clone().map(|changes| TaskArtifactChanges {
        add: changes.add.map(chosen),
        source: Some(OrUnknown::Known(TaskArtifactSource::User)),
        ..changes
    });
    // Nobody is signed in to a server of their own yet, so the default has them all.
    let servers = IssueLinkServers::default();
    let canonical = |links: Vec<TaskIssueLink>| {
        let links: Vec<Value> = links.iter().map(|link| json!(link)).collect();
        canonical_issue_links(&links, &servers)
    };
    let issue_link_changes = input
        .issue_link_changes
        .clone()
        .map(|changes| TaskIssueLinkChanges {
            add: changes.add.map(canonical),
            remove: changes.remove.map(|remove| issue_link_removals(&json!(remove))),
        });
    Ok(tasks.update(TaskUpdateInput {
        artifact_changes,
        issue_link_changes,
        ..input
    })?)
}

/// `deleteTaskWithCleanup`, for a task with no session and no worktree.
pub fn delete(desk: &Desk, messages::Delete { id, project_id }: messages::Delete) -> Result<()> {
    let project = desk.project(project_id.as_deref())?;
    if project.tasks().get_by_id(&id)?.is_some() {
        project.attachments().delete_by_task_id(&id)?;
    }
    desk.delete_task(&project, &id)
}

pub fn bulk_delete(desk: &Desk, asked: &messages::BulkDelete) -> Result<TaskBulkDeleteResult> {
    let project = desk.project(asked.project_id.as_deref())?;
    let mut failures: Vec<TaskBulkDeleteFailure> = Vec::new();
    if asked.ids.is_empty() {
        return Ok(TaskBulkDeleteResult {
            deleted: Number::ZERO,
            failures,
        });
    }
    let tell = |completed: usize, failures: &[TaskBulkDeleteFailure]| {
        desk.pushes.send(&messages::OnBulkDeleteProgress {
            progress: TaskBulkDeleteProgress {
                completed: count(completed),
                total: count(asked.ids.len()),
                failures: failures.to_vec(),
            },
        });
        Instant::now()
    };
    let mut told_at = tell(0, &failures);
    for (index, id) in asked.ids.iter().enumerate() {
        let gone = project.attachments().delete_by_task_id(id);
        let gone = gone.map_err(DeskError::from);
        if let Err(error) = gone.and_then(|()| desk.delete_task(&project, id)) {
            failures.push(TaskBulkDeleteFailure {
                id: id.clone(),
                error: error.to_string(),
            });
        }
        if told_at.elapsed() >= PROGRESS_THROTTLE {
            told_at = tell(index + 1, &failures);
        }
    }
    tell(asked.ids.len(), &failures);
    Ok(TaskBulkDeleteResult {
        deleted: count(asked.ids.len() - failures.len()),
        failures,
    })
}

/// The first step of `handleTaskMove`: the move, and the archive that a move to Done is.
pub fn move_to(desk: &Desk, messages::Move { input, project_id }: messages::Move) -> Result<()> {
    let project = desk.project(project_id.as_deref())?;
    let TaskMoveInput {
        task_id,
        target_swimlane_id,
        ..
    } = &input;
    let tasks = project.tasks();
    let before = tasks.get_by_id(task_id)?;
    let target = project.columns().get_by_id(target_swimlane_id)?;
    let to_done = target.as_ref().is_some_and(is_done);
    let by_a_person = TaskMoveProvenance {
        origin: OrUnknown::Known(TaskMoveRecordOrigin::Renderer),
        reason: None,
        owner_requested: None,
    };
    write_transaction(project.database(), |_| {
        tasks.move_to(&input, &by_a_person)?;
        let Some(before) = before else { return Ok(()) };
        if to_done && &before.swimlane_id != target_swimlane_id {
            tasks.archive(task_id)
        } else if before.archived_at.is_some() && !to_done {
            tasks.clear_archived(task_id)
        } else {
            Ok(())
        }
    })?;
    Ok(())
}

fn bring_back(project: &OpenedProject, id: &str, column: &str, position: Option<Number>) -> Result<()> {
    let tasks = project.tasks();
    let there = tasks.list(Some(column))?;
    let there: Vec<String> = there.into_iter().map(|task| task.id).collect();
    tasks.unarchive(id, column, count(there.len()))?;
    Ok(tasks.reorder_within_swimlane(column, &restored_lane_order(&there, id, position))?)
}

pub fn unarchive(
    desk: &Desk,
    messages::Unarchive { input, project_id }: messages::Unarchive,
) -> Result<Task> {
    let project = desk.project(project_id.as_deref())?;
    let TaskUnarchiveInput {
        id,
        target_swimlane_id,
        position,
    } = input;
    bring_back(&project, &id, &target_swimlane_id, position)?;
    let back = project.tasks().get_by_id(&id)?;
    back.ok_or_else(|| DeskError::Refusal(format!("Task {id} not found")))
}

pub fn bulk_unarchive(desk: &Desk, asked: messages::BulkUnarchive) -> Result<()> {
    let project = desk.project(asked.project_id.as_deref())?;
    for id in &asked.ids {
        bring_back(&project, id, &asked.target_swimlane_id, None)?;
    }
    Ok(())
}

pub fn set_detail_view_state(desk: &Desk, asked: messages::SetDetailViewState) -> Result<()> {
    let project = match desk.project(asked.project_id.as_deref()) {
        Err(DeskError::NoProject) => return Ok(()),
        project => project?,
    };
    let state = asked.state.as_ref().map(serde_json::to_string).transpose()?;
    Ok(project
        .tasks()
        .set_detail_view_state(&asked.task_id, state.as_deref())?)
}
