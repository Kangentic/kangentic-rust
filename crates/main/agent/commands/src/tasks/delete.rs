//! `delete_task` and `remove_attachment`

use kangentic_shared_types::Task;
use serde_json::json;

use super::{not_found, task_named};
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::sessions::background::start;
use crate::tasks::running_work_guard::{
    RunningWorkTeardown, needs_running_work_check, refuse_running_work,
};

pub(crate) async fn delete_task(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(task_id) = params.filled("taskId") else {
        return decline("taskId is required");
    };
    let task = {
        let database = context.database()?;
        task_named(&context.tasks(&database), task_id)?
    };
    if !needs_running_work_check(context, &task) {
        return delete(&task, context);
    }
    let teardown = RunningWorkTeardown::Delete;
    if let Some(refusal) = refuse_running_work(context, &task, &teardown, &context.project_id).await
    {
        return decline(refusal);
    }
    let current = {
        let database = context.database()?;
        context.tasks(&database).get_by_id(&task.id)?
    };
    match current {
        Some(current) => delete(&current, context),
        None => not_found(task_id),
    }
}

/// Deletes the sessions of the task. Their ids.
pub(super) fn delete_sessions(task_id: &str, context: &CommandContext) -> Result<Vec<String>> {
    let database = context.database()?;
    context.attachments(&database).delete_by_task_id(task_id)?;
    let sessions = context.sessions(&database);
    let ids = sessions.list_ids_for_task(task_id)?;
    sessions.delete_by_task_id(task_id)?;
    Ok(ids)
}

fn delete(task: &Task, context: &CommandContext) -> Result<CommandResponse> {
    let session_ids = delete_sessions(&task.id, context)?;
    let changes = &context.app.task_changes;
    changes.deleted(task, &session_ids);
    {
        let database = context.database()?;
        context
            .app
            .delete_row(&context.tasks(&database), &task.id)?;
    }
    start(changes.remove_artifacts(context.project_path(), &task.id));
    Ok(CommandResponse::told(
        format!("Deleted task \"{}\" (#{}).", task.title, task.display_id),
        json!({ "id": task.id, "displayId": task.display_id, "title": task.title }),
    ))
}

pub(crate) fn remove_attachment(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(id) = params.id("attachmentId") else {
        return decline("attachmentId is required");
    };
    let id = &*id;
    let database = context.database()?;
    let attachments = context.attachments(&database);
    if let Some(attachment) = attachments.get_by_id(id)? {
        attachments.remove(id)?;
        let task = context.tasks(&database).get_by_id(&attachment.task_id)?;
        drop(database);
        let from = match &task {
            Some(task) => {
                context.app.task_changes.updated(task);
                format!("\"{}\" (#{})", task.title, task.display_id)
            }
            None => attachment.task_id.clone(),
        };
        let filename = attachment.filename;
        return Ok(CommandResponse::told(
            format!("Removed attachment \"{filename}\" from task {from}."),
            json!({ "attachmentId": id, "taskId": attachment.task_id, "filename": filename }),
        ));
    }
    let attachments = context.backlog_attachments(&database);
    if let Some(attachment) = attachments.get_by_id(id)? {
        attachments.remove(id)?;
        drop(database);
        context.app.task_changes.backlog_changed();
        let (item_id, filename) = (attachment.backlog_task_id, attachment.filename);
        return Ok(CommandResponse::told(
            format!("Removed attachment \"{filename}\" from backlog item {item_id}."),
            json!({ "attachmentId": id, "backlogItemId": item_id, "filename": filename }),
        ));
    }
    decline(format!("Attachment \"{id}\" not found"))
}
