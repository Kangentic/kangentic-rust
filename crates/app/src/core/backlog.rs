//! The backlog: the plain reads and writes of `ipc/handlers/backlog.ts`. Promoting, demoting and importing come
//! with the tasks that port them.

use kangentic_artifact_viewer::bridge::messages::backlog as messages;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    BacklogAttachmentRepository, BacklogRepository, LocalAttachmentFiles, NewAttachment,
};
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{BacklogTask, Number};

use super::desk::{Desk, OpenedProject, Result};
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

pub fn create(desk: &Desk, messages::Create { input }: messages::Create) -> Result<BacklogTask> {
    let project = desk.project(None)?;
    let pending = input.pending_attachments.clone().unwrap_or_default();
    // Nobody is signed in to a server of their own yet.
    let item = items(&project).create(input, &IssueLinkServers::default())?;
    let pending = pending.iter().map(|file| NewAttachment {
        filename: &file.filename,
        base64_data: &file.data,
        media_type: &file.media_type,
    });
    with_files(&project, item, &pending.collect::<Vec<_>>())
}

pub fn update(desk: &Desk, messages::Update { input }: messages::Update) -> Result<BacklogTask> {
    let project = desk.project(None)?;
    let pending = input.pending_attachments.clone().unwrap_or_default();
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
