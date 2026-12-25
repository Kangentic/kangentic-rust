//! The backlog: `ipc/handlers/backlog.ts` without importing, and without what a promote or a demote does to an
//! agent, a worktree or a pull request.

use std::path::Path;

use kangentic_artifact_viewer::bridge::messages::{backlog as messages, backlog_attachments};
use kangentic_database::{SystemStamps, write_transaction};
use kangentic_db_repositories::{
    BacklogAttachmentRepository, BacklogRepository, ExternalOrigin, LocalAttachmentFiles, NewAttachment,
    RepositoryError,
};
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{BacklogAttachment, BacklogTask, Number, Task, TaskCreateInput};
use serde_json::json;

use super::columns::check_attachment_size;
use super::desk::{Desk, DeskError, OpenedProject, Result};
use super::tasks::count;

fn items(project: &OpenedProject) -> BacklogRepository<'_> {
    BacklogRepository::new(project.database(), &SystemStamps)
}

fn files(project: &OpenedProject) -> BacklogAttachmentRepository<'_> {
    BacklogAttachmentRepository::new(project.database(), &SystemStamps, &LocalAttachmentFiles)
}

/// `savePendingAttachments`, and the item as it is after it.
fn with_files(
    project: &OpenedProject,
    item: BacklogTask,
    pending: &[NewAttachment<'_>],
) -> Result<BacklogTask> {
    for file in pending {
        files(project).add(&project.about.path, &item.id, *file)?;
    }
    Ok(items(project).get_by_id(&item.id)?.unwrap_or(item))
}

pub fn list(desk: &Desk, _: messages::List) -> Result<Vec<BacklogTask>> {
    Ok(items(&desk.project(None)?).list()?)
}

pub fn create(desk: &Desk, messages::Create { mut input }: messages::Create) -> Result<BacklogTask> {
    let project = desk.project(None)?;
    let pending = input.pending_attachments.take().unwrap_or_default();
    // Nobody is signed in to a server of their own yet.
    let item = items(&project).create(input, &IssueLinkServers::default())?;
    let pending = pending.iter().map(|file| NewAttachment {
        filename: &file.filename,
        base64_data: &file.data,
        media_type: &file.media_type,
    });
    with_files(&project, item, &pending.collect::<Vec<_>>())
}

pub fn update(desk: &Desk, messages::Update { mut input }: messages::Update) -> Result<BacklogTask> {
    let project = desk.project(None)?;
    let pending = input.pending_attachments.take().unwrap_or_default();
    let item = items(&project).update(input)?;
    let pending = pending.iter().map(|file| NewAttachment {
        filename: &file.filename,
        base64_data: &file.data,
        media_type: &file.media_type,
    });
    with_files(&project, item, &pending.collect::<Vec<_>>())
}

pub fn delete(desk: &Desk, asked: messages::Delete) -> Result<()> {
    let project = desk.project(None)?;
    files(&project).delete_by_task_id(&asked.id)?;
    Ok(items(&project).delete(&asked.id)?)
}

pub fn bulk_delete(desk: &Desk, asked: messages::BulkDelete) -> Result<()> {
    let project = desk.project(None)?;
    for id in &asked.ids {
        files(&project).delete_by_task_id(id)?;
    }
    Ok(items(&project).bulk_delete(&asked.ids)?)
}

pub fn reorder(desk: &Desk, asked: messages::Reorder) -> Result<()> {
    let project = desk.project(None)?;
    Ok(items(&project).reorder(&asked.ids, asked.moved_id.as_deref())?)
}

pub fn rename_label(desk: &Desk, asked: messages::RenameLabel) -> Result<Number> {
    let project = desk.project(None)?;
    let (old, new) = (&asked.old_name, &asked.new_name);
    let renamed = items(&project).rename_label(old, new)? + project.tasks().rename_label(old, new)?;
    Ok(count(renamed))
}

pub fn delete_label(desk: &Desk, asked: messages::DeleteLabel) -> Result<Number> {
    let project = desk.project(None)?;
    let deleted = items(&project).delete_label(&asked.name)? + project.tasks().delete_label(&asked.name)?;
    Ok(count(deleted))
}

/// Gives the items and the tasks of each old level its new one, and the filters that name a level too. All or none.
pub fn remap_priorities(desk: &Desk, asked: messages::RemapPriorities) -> Result<Number> {
    let project = desk.project(None)?;
    let levels: Vec<(Number, Number)> = asked
        .mapping
        .into_iter()
        .map(|(old, new)| (Number::from(old as f64), new))
        .collect();
    let new_level = |level: Number| levels.iter().find(|(old, _)| *old == level).map(|(_, new)| *new);
    let remapped = write_transaction(project.database(), |_| {
        let remapped =
            items(&project).remap_priorities(new_level)? + project.tasks().remap_priorities(new_level)?;
        project.automations().remap_filter_priorities(new_level)?;
        project
            .columns()
            .remap_first_message_filter_priorities(new_level)?;
        Ok::<_, RepositoryError>(remapped)
    })?;
    Ok(count(remapped))
}

/// What to do about a file that could not be copied. One whose source is there stops the move, because the source
/// is deleted after it. One whose source is gone has nothing left to lose.
fn after_no_copy(file_path: &str, filename: &str, error: RepositoryError) -> Result<()> {
    if Path::new(file_path).exists() {
        return Err(error.into());
    }
    eprintln!("the file {filename} was gone and is not taken along: {error}");
    Ok(())
}

/// The base64 part of a `data:` address. The media type before it can hold a comma, and base64 holds none.
fn base64_of(data_url: &str) -> &str {
    data_url.rsplit_once(',').map_or("", |(_, data)| data)
}

/// Puts items on the board, each in a task of its own. One whose files cannot be copied stays in the backlog.
pub fn promote(desk: &Desk, messages::Promote { input }: messages::Promote) -> Result<Vec<Task>> {
    let project = desk.project(None)?;
    let column = &input.target_swimlane_id;
    if project.columns().get_by_id(column)?.is_none() {
        return Err(DeskError::Refusal(format!("Swimlane {column} not found")));
    }
    let (tasks, own_files) = (project.tasks(), project.attachments());
    let mut created = Vec::new();
    for id in &input.backlog_task_ids {
        let Some(item) = items(&project).get_by_id(id)? else {
            continue;
        };
        let plain = json!({ "title": item.title, "description": item.description, "swimlane_id": column });
        let task = tasks.create(TaskCreateInput {
            labels: Some(item.labels),
            priority: Some(item.priority),
            external_id: item.external_id,
            external_source: item.external_source,
            external_repository: item.external_repository.flatten(),
            external_url: item.external_url,
            issue_links: Some(items(&project).list_issue_links(id)?),
            ..serde_json::from_value(plain)?
        })?;
        for file in files(&project).list(id)? {
            let copied = files(&project).get_data_url(&file.id).and_then(|data_url| {
                let copy = NewAttachment {
                    filename: &file.filename,
                    base64_data: base64_of(&data_url),
                    media_type: &file.media_type,
                };
                own_files.add(&project.about.path, &task.id, copy)
            });
            if let Err(error) = copied
                && let Err(error) = after_no_copy(&file.file_path, &file.filename, error)
            {
                own_files.delete_by_task_id(&task.id)?;
                desk.delete_task(&project, &task.id)?;
                return Err(error);
            }
        }
        files(&project).delete_by_task_id(id)?;
        items(&project).delete(id)?;
        created.push(tasks.get_by_id(&task.id)?.unwrap_or(task));
    }
    Ok(created)
}

/// Takes a task off the board and puts it in the backlog. No task is in a workflow yet, which the original refuses.
pub fn demote(desk: &Desk, asked: &messages::Demote) -> Result<BacklogTask> {
    let project = desk.project(asked.project_id.as_deref())?;
    let input = asked.input.clone();
    let own_files = project.attachments();
    let id = &input.task_id;
    let Some(task) = project.tasks().get_by_id(id)? else {
        return Err(DeskError::Refusal(format!("Task {id} not found")));
    };
    let origin = ExternalOrigin {
        external_id: task.external_id,
        external_source: task.external_source,
        external_url: task.external_url,
        external_repository: task.external_repository.flatten(),
    };
    let item = items(&project).create_from_task(
        task.title,
        task.description,
        Some(input.priority.unwrap_or(task.priority)),
        Some(input.labels.unwrap_or(task.labels)),
        origin,
        Some(task.issue_links),
    )?;
    for file in own_files.list(id)? {
        let copied = own_files.get_data_url(&file.id).and_then(|data_url| {
            let copy = NewAttachment {
                filename: &file.filename,
                base64_data: base64_of(&data_url),
                media_type: &file.media_type,
            };
            files(&project).add(&project.about.path, &item.id, copy)
        });
        if let Err(error) = copied
            && let Err(error) = after_no_copy(&file.file_path, &file.filename, error)
        {
            files(&project).delete_by_task_id(&item.id)?;
            items(&project).delete(&item.id)?;
            return Err(error);
        }
    }
    own_files.delete_by_task_id(id)?;
    desk.delete_task(&project, id)?;
    Ok(items(&project).get_by_id(&item.id)?.unwrap_or(item))
}

pub fn list_attachments(desk: &Desk, asked: backlog_attachments::List) -> Result<Vec<BacklogAttachment>> {
    Ok(files(&desk.project(None)?).list(&asked.backlog_task_id)?)
}

pub fn add_attachment(
    desk: &Desk,
    backlog_attachments::Add { input }: backlog_attachments::Add,
) -> Result<BacklogAttachment> {
    let project = desk.project(None)?;
    check_attachment_size(&input.data)?;
    let file = NewAttachment {
        filename: &input.filename,
        base64_data: &input.data,
        media_type: &input.media_type,
    };
    Ok(files(&project).add(&project.about.path, &input.backlog_task_id, file)?)
}

pub fn remove_attachment(desk: &Desk, asked: backlog_attachments::Remove) -> Result<()> {
    Ok(files(&desk.project(None)?).remove(&asked.id)?)
}

pub fn attachment_data_url(desk: &Desk, asked: backlog_attachments::GetDataUrl) -> Result<String> {
    Ok(files(&desk.project(None)?).get_data_url(&asked.id)?)
}
