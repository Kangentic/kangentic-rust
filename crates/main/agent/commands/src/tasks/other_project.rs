//! Moving a task to the board of another project.

use kangentic_db_repositories::{NewAttachment, attachment_from_bytes};
use kangentic_shared_types::{SwimlaneRole, Task, TaskArtifact, TaskArtifactInput, TaskAttachment};
use serde_json::json;

use super::delete::delete_sessions;
use super::{new_task, task_named};
use crate::columns::column_resolver::{ColumnChoice, has_role, resolve_column};
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::response::CommandResponse;

/// `handleMoveTaskToProject`: makes the task anew in the other project, and deletes it here. Only a task in To Do
/// that nothing has started on can go.
///
/// # Errors
/// When a database fails. A move that cannot be done answers with `success: false` instead.
pub fn move_task_to_project(
    task_id: &str,
    column: Option<&str>,
    source: &CommandContext,
    target: &CommandContext,
) -> std::result::Result<CommandResponse, CommandError> {
    match move_to(task_id, column, source, target) {
        Err(CommandError::Declined(message)) => Ok(CommandResponse::declined(message)),
        answer => answer,
    }
}

fn check_can_move(task: &Task, source: &CommandContext) -> Result<()> {
    let number = task.display_id;
    if source.app.workflows.holds(task, &source.project_id) {
        return decline(format!(
            "Task #{number} is in a workflow and cannot be moved to another project. Remove it from the workflow first (kangentic_remove_from_workflow)."
        ));
    }
    let column = {
        let database = source.database()?;
        source.swimlanes(&database).get_by_id(&task.swimlane_id)?
    };
    if !column
        .as_ref()
        .is_some_and(|column| has_role(column, SwimlaneRole::Todo))
    {
        let name = column.map_or_else(|| "an unknown column".to_owned(), |column| column.name);
        return decline(format!(
            "Only tasks in a To Do column can be moved to another project. Task #{number} is in \"{name}\". Move it to To Do first."
        ));
    }
    if task.session_id.as_ref().is_some_and(|id| !id.is_empty()) {
        return decline(format!(
            "Task #{number} has an active session and cannot be moved to another project."
        ));
    }
    let worktree = task.worktree_path.as_ref().filter(|path| !path.is_empty());
    if worktree.is_some_and(|path| source.app.files.size(path).is_ok()) {
        return decline(format!(
            "Task #{number} still has a worktree on disk and cannot be moved to another project."
        ));
    }
    if task
        .local_artifacts
        .as_ref()
        .is_some_and(|artifacts| !artifacts.is_empty())
    {
        return decline(format!(
            "Task #{number} has local artifacts, which cannot move to another project. Keep the task here, or ask the owner to delete its artifacts first."
        ));
    }
    Ok(())
}

fn copy_of(artifact: &TaskArtifact) -> TaskArtifactInput {
    TaskArtifactInput {
        url: artifact.url.clone(),
        name: Some(artifact.name.clone()),
        name_from: artifact.name_from.clone(),
        account_id: artifact.account_id.clone().filter(|id| !id.is_empty()),
    }
}

/// Copies the files to the new task. The names of those that failed.
fn copy_attachments(
    attachments: &[TaskAttachment],
    task_id: &str,
    source: &CommandContext,
    target: &CommandContext,
) -> Result<Vec<String>> {
    let database = target.database()?;
    let copies = target.attachments(&database);
    let mut failed = Vec::new();
    for attachment in attachments {
        let read = source.app.files.read(&attachment.file_path);
        let copied = read.map_err(|error| error.to_string()).and_then(|bytes| {
            let file = attachment_from_bytes(&bytes, &attachment.filename, None);
            let file = NewAttachment {
                filename: &attachment.filename,
                base64_data: &file.base64_data,
                media_type: &attachment.media_type,
            };
            let added = copies.add(target.project_path(), task_id, file);
            added.map_err(|error| error.to_string())
        });
        if let Err(error) = copied {
            let filename = &attachment.filename;
            tracing::error!(
                "[move_task_to_project] Failed to copy attachment \"{filename}\": {error}"
            );
            failed.push(filename.clone());
        }
    }
    if !failed.is_empty() {
        copies.delete_by_task_id(task_id)?;
        target.app.delete_row(&target.tasks(&database), task_id)?;
    }
    Ok(failed)
}

fn move_to(
    task_id: &str,
    column: Option<&str>,
    source: &CommandContext,
    target: &CommandContext,
) -> Result<CommandResponse> {
    if task_id.is_empty() {
        return decline("taskId is required");
    }
    let task = {
        let database = source.database()?;
        task_named(&source.tasks(&database), task_id)?
    };
    check_can_move(&task, source)?;
    let (dismissed, attachments) = {
        let database = source.database()?;
        (
            source.tasks(&database).get_dismissed_artifacts(&task.id)?,
            source.attachments(&database).list(&task.id)?,
        )
    };
    let (new, column) = {
        let database = target.database()?;
        let choice = ColumnChoice {
            refuse_done: Some("a relocated task cannot land there"),
            ..ColumnChoice::default()
        };
        let column = resolve_column(&target.swimlanes(&database), column, choice)?.swimlane;
        let mut input = new_task(
            task.title.clone(),
            task.description.clone(),
            column.id.clone(),
        );
        input.labels = Some(task.labels.clone());
        input.priority = Some(task.priority);
        if !task.artifacts.is_empty() {
            input.artifacts = Some(task.artifacts.iter().map(copy_of).collect());
        }
        input.dismissed_artifacts = Some(dismissed);
        input.issue_links = Some(task.issue_links.clone());
        input.created_at = Some(task.created_at.clone());
        input.automations_disabled = Some(task.automations_disabled);
        (target.tasks(&database).create(input)?, column)
    };
    let failed = copy_attachments(&attachments, &new.id, source, target)?;
    if !failed.is_empty() {
        return decline(format!(
            "Failed to copy {} attachment(s) ({}) to the target project. Move aborted; task #{} stays in the source project.",
            failed.len(),
            failed.join(", "),
            task.display_id
        ));
    }
    let session_ids = delete_sessions(&task.id, source)?;
    source.app.task_changes.deleted(&task, &session_ids);
    {
        let database = source.database()?;
        source.app.delete_row(&source.tasks(&database), &task.id)?;
    }
    target
        .app
        .task_changes
        .created(&new, &column.name, &column.id);
    Ok(CommandResponse::told(
        format!(
            "Moved \"{}\" (was #{}) to the {} column (now #{}, id: {}).",
            task.title, task.display_id, column.name, new.display_id, new.id
        ),
        json!({
            "sourceTaskId": task.id,
            "sourceDisplayId": task.display_id,
            "newTaskId": new.id,
            "newDisplayId": new.display_id,
            "title": new.title,
            "column": column.name,
        }),
    ))
}
