//! `attachment-open.ts`: opens an attachment in the program the system has for it.

use std::io;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_db_repositories::attachment_disk_name;

use kangentic_ipc_task_lifecycle::files::open_path::PathOpener;

/// `OpenableAttachment`
#[derive(Debug, Clone, Copy)]
pub struct OpenableAttachment<'a> {
    pub id: &'a str,
    pub filename: &'a str,
    pub file_path: &'a str,
}

/// Where attachments are opened from.
#[derive(Clone, Copy)]
pub struct AttachmentPlace<'a> {
    pub files: &'a dyn Files,
    pub platform: Platform,
    /// `os.tmpdir()`
    pub temp_folder: &'a str,
}

/// `openAttachmentFile`: an empty text when it opened, and otherwise why it did not. The file is shown in its
/// folder then.
pub async fn open_attachment_file(
    opener: &PathOpener,
    place: AttachmentPlace<'_>,
    attachment: OpenableAttachment<'_>,
    timeout: Option<Duration>,
) -> io::Result<String> {
    let target = resolve_open_target(place, attachment)?;
    let shell = opener.shell.clone();
    let late_target = target.clone();
    let on_late_outcome = Box::new(move |late_error: String| {
        if !late_error.is_empty() {
            shell.show_item_in_folder(&late_target);
        }
    });
    let error = opener.open(&target, timeout, Some(on_late_outcome)).await;
    if !error.is_empty() {
        opener.shell.show_item_in_folder(&target);
    }
    Ok(error)
}

/// On Windows a program locks the file it shows, so it gets a copy.
fn resolve_open_target(
    place: AttachmentPlace<'_>,
    attachment: OpenableAttachment<'_>,
) -> io::Result<String> {
    let AttachmentPlace {
        files,
        platform,
        temp_folder,
    } = place;
    let stored = attachment.file_path;
    if !platform.is_windows() {
        return Ok(stored.to_owned());
    }
    let folder = platform.join(&[temp_folder, "kangentic-attachments"]);
    files.create_directories(&folder)?;
    let copy = platform.join(&[
        &folder,
        &attachment_disk_name(attachment.id, attachment.filename),
    ]);
    let size = |path: &str| files.stat(path).map(|stat| stat.size).ok();
    let is_current = size(&copy).is_some_and(|copied| size(stored) == Some(copied));
    if is_current || files.copy(stored, &copy).is_ok() {
        Ok(copy)
    } else {
        Ok(stored.to_owned())
    }
}
