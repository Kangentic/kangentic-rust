//! The columns, their automations and the files of tasks: the first half of `ipc/handlers/board.ts`.

use kangentic_artifact_viewer::bridge::messages::{attachments, automations, swimlanes};
use kangentic_db_repositories::{NewAttachment, SwimlanePlacement, TASK_RUNS_LISTED};
use kangentic_shared_types::{AutomationRun, ColumnAutomation, Swimlane, TaskAttachment};

use super::desk::{Desk, DeskError, OpenedProject, Result};

const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;

/// The open project, for a change of its columns (`refuseUnlessOpen`).
fn open_for_change(desk: &Desk, expected: Option<&str>) -> Result<OpenedProject> {
    if expected.is_some_and(|expected| !expected.is_empty() && !desk.is_current(expected)) {
        return Err(DeskError::refusal(
            "Another project was opened before this column change was saved",
        ));
    }
    desk.project(None)
}

/// None for a project nobody knows, whose lists are empty.
fn listed(desk: &Desk, asked: Option<&str>) -> Result<Option<OpenedProject>> {
    let asked = asked.filter(|asked| !asked.is_empty());
    match desk.project(asked) {
        Err(DeskError::NoProject) if asked.is_some() => Ok(None),
        project => project.map(Some),
    }
}

pub fn list(desk: &Desk, asked: swimlanes::List) -> Result<Vec<Swimlane>> {
    match listed(desk, asked.project_id.as_deref())? {
        Some(project) => Ok(project.columns().list()?),
        None => Ok(Vec::new()),
    }
}

pub fn create(desk: &Desk, asked: swimlanes::Create) -> Result<Swimlane> {
    let project = open_for_change(desk, asked.project_id.as_deref())?;
    let made = project
        .columns()
        .create(asked.input, SwimlanePlacement::default())?;
    desk.board_files.write_back();
    Ok(made)
}

pub fn update(desk: &Desk, asked: swimlanes::Update) -> Result<Swimlane> {
    let project = open_for_change(desk, asked.project_id.as_deref())?;
    let changed = project.columns().update(asked.input)?;
    desk.board_files.write_back();
    Ok(changed)
}

pub fn delete(desk: &Desk, asked: swimlanes::Delete) -> Result<()> {
    let project = open_for_change(desk, asked.project_id.as_deref())?;
    let columns = project.columns();
    let deleted = columns.get_by_id(&asked.id)?;
    columns.delete(&asked.id)?;
    let files = &desk.board_files;
    files.remove_local_column(&project.about.id, project.path(), &asked.id);
    if let Some(deleted) = deleted {
        // Before the write-back, which carries the profiles over from the file as it stands.
        files.prune_deleted_column(&deleted.id, &deleted.name, None);
    }
    files.write_back();
    Ok(())
}

pub fn reorder(desk: &Desk, asked: swimlanes::Reorder) -> Result<()> {
    let project = open_for_change(desk, asked.project_id.as_deref())?;
    project.columns().reorder(&asked.ids)?;
    desk.board_files.write_back();
    Ok(())
}

pub fn list_automations(desk: &Desk, asked: automations::List) -> Result<Vec<ColumnAutomation>> {
    // The original takes an empty id for the open project in the list of columns, and not here.
    if asked.project_id.as_deref() == Some("") {
        return Err(DeskError::NoProject);
    }
    match listed(desk, asked.project_id.as_deref())? {
        Some(project) => Ok(project.automations().list_all()?),
        None => Ok(Vec::new()),
    }
}

pub fn replace_automations(
    desk: &Desk,
    asked: automations::ReplaceForColumn,
) -> Result<Vec<ColumnAutomation>> {
    let project = desk.project(asked.project_id.as_deref())?;
    let saved = project
        .automations()
        .replace_for_column(&asked.swimlane_id, &asked.rows)?;
    if desk.is_current(&project.about.id) {
        desk.board_files.write_back();
    } else if let Some(reason) = desk
        .board_files
        .write_back_for_project(&project.about.id, project.path())
    {
        eprintln!("[BOARD_CONFIG] the automations were not written to the board's file: {reason}");
    }
    Ok(saved)
}

pub fn automation_runs(desk: &Desk, asked: automations::RunsForTask) -> Result<Vec<AutomationRun>> {
    let project = desk.project(asked.project_id.as_deref())?;
    Ok(project
        .automation_runs()
        .list_for_task(&asked.task_id, TASK_RUNS_LISTED)?)
}

pub fn list_attachments(desk: &Desk, asked: attachments::List) -> Result<Vec<TaskAttachment>> {
    Ok(desk.project(None)?.attachments().list(&asked.task_id)?)
}

/// `Buffer.byteLength(text, 'base64')`, which counts from the length alone.
fn base64_bytes(text: &str) -> usize {
    let padding = text
        .bytes()
        .rev()
        .take(2)
        .take_while(|byte| *byte == b'=')
        .count();
    text.encode_utf16().count().saturating_sub(padding) * 3 / 4
}

/// Refuses a file of more than 10 MB, given as base64.
pub fn check_attachment_size(data: &str) -> Result<()> {
    let size = base64_bytes(data);
    if size <= MAX_ATTACHMENT_BYTES {
        return Ok(());
    }
    let tenths = (f64::from(u32::try_from(size).unwrap_or(u32::MAX)) / 1024.0 / 1024.0 * 10.0).round();
    let megabytes = tenths / 10.0;
    Err(DeskError::Refusal(format!(
        "Attachment exceeds 10MB limit ({megabytes:.1}MB)"
    )))
}

pub fn add_attachment(desk: &Desk, asked: attachments::Add) -> Result<TaskAttachment> {
    let project = match desk.project(None) {
        Err(DeskError::NoProject) => return Err(DeskError::refusal("No project open")),
        project => project?,
    };
    let input = asked.input;
    check_attachment_size(&input.data)?;
    let file = NewAttachment {
        filename: &input.filename,
        base64_data: &input.data,
        media_type: &input.media_type,
    };
    Ok(project
        .attachments()
        .add(&project.about.path, &input.task_id, file)?)
}

pub fn remove_attachment(desk: &Desk, asked: attachments::Remove) -> Result<()> {
    Ok(desk.project(None)?.attachments().remove(&asked.id)?)
}

pub fn attachment_data_url(desk: &Desk, asked: attachments::GetDataUrl) -> Result<String> {
    Ok(desk.project(None)?.attachments().get_data_url(&asked.id)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_bytes_of_base64_as_node_does() {
        for (text, bytes) in [("", 0), ("YQ==", 1), ("YWI=", 2), ("YWJj", 3), ("YWJjZA", 4)] {
            assert_eq!(base64_bytes(text), bytes, "{text}");
        }
    }
}
