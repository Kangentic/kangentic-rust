//! Moving a task to the board of another project.

use kangentic_db_repositories::{NewAttachment, attachment_from_bytes};
use kangentic_shared_types::{TaskArtifact, TaskArtifactInput, TaskAttachment};
use serde_json::json;

use super::delete::delete_sessions;
use super::new_task;
use super::project_move::{AskedMove, PlannedMove, plan_project_move, pull_request_stays_note};
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::response::CommandResponse;

/// Makes the task anew in the other project, and then deletes it here.
///
/// `may_end_work` says that the owner agreed to what a started task loses.
///
/// # Errors
/// When a database fails. A move that cannot be done answers with `success: false` instead.
pub fn move_task_to_project(
    asked: AskedMove<'_>,
    may_end_work: bool,
    source: &CommandContext,
    target: &CommandContext,
) -> std::result::Result<CommandResponse, CommandError> {
    match move_to(asked, may_end_work, source, target) {
        Err(CommandError::Declined(message)) => Ok(CommandResponse::declined(message)),
        answer => answer,
    }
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
    asked: AskedMove<'_>,
    may_end_work: bool,
    source: &CommandContext,
    target: &CommandContext,
) -> Result<CommandResponse> {
    let PlannedMove {
        task,
        on_board,
        column,
        is_started,
    } = plan_project_move(asked, source, target)?;
    if is_started && !may_end_work {
        return decline(format!(
            "Task #{} was started meanwhile, so it was not moved. Make the same call again.",
            task.display_id
        ));
    }
    let (dismissed, attachments) = {
        let database = source.database()?;
        (
            source.tasks(&database).get_dismissed_artifacts(&task.id)?,
            source.attachments(&database).list(&task.id)?,
        )
    };
    let new = {
        let database = target.database()?;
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
        target.tasks(&database).create(input)?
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
    // Nothing of the old task goes before all of it is in the new one.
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
            "Moved \"{}\" (was #{}) to the {} column{} (now #{}, id: {}).{}",
            task.title,
            task.display_id,
            column.name,
            on_board.note(),
            new.display_id,
            new.id,
            pull_request_stays_note(&task)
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
