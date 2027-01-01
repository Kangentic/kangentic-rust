//! The files a tool is given to attach: `attachment-input.ts`. An agent names them by their path where it works, so
//! those of a project on a host are fetched first. A phone sends them along.

use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_db_repositories::{
    AttachmentFiles, FileToAttach, MAX_ATTACHMENT_BYTES, NewAttachment, RepositoryError,
    attachment_from_bytes, attachment_too_large_message, read_file_as_attachment,
};
use kangentic_remote_hosts::files::host_transfer::{
    HOST_NOT_AVAILABLE, HostFileRead, read_host_bytes,
};
use kangentic_remote_link::node_error::file_error;
use serde_json::Value;

use crate::app::App;
use crate::context::CommandContext;
use crate::error::Result;
use crate::js::{rewritten, to_text};

/// What one command holds of a host's files at most, in megabytes.
const MAX_HELD_HOST_MEGABYTES: usize = 200;

/// A file that came with a command.
#[derive(Debug, Clone)]
pub struct StagedAttachment {
    /// What an answer calls it.
    pub file_path: String,
    pub file: FileToAttach,
}

#[derive(Debug, Clone)]
struct Request {
    file_path: String,
    /// Why there is no such path, when what was given is no text.
    refusal: Option<String>,
    /// The name it gets. Its own when there is none.
    filename: Option<String>,
}

/// Where the bytes of a file are.
#[derive(Debug)]
enum Source {
    /// On this computer's disk, which is read as the file is added.
    Disk {
        filename: Option<String>,
    },
    Read(FileToAttach),
    /// Nowhere, and why.
    Refused(String),
}

#[derive(Debug)]
pub(crate) struct AttachmentFailure {
    file_path: String,
    reason: String,
}

/// `PreparedAttachments`
#[derive(Debug, Default)]
pub(crate) struct PreparedAttachments {
    ready: Vec<(String, Source)>,
    failures: Vec<AttachmentFailure>,
}

fn requests_of(attachments: Option<&Value>) -> Vec<Request> {
    let entries = attachments.and_then(Value::as_array).into_iter().flatten();
    let requests = entries.filter(|entry| !entry.is_null()).map(|entry| {
        let file_path = entry.get("filePath");
        Request {
            file_path: to_text(file_path),
            refusal: path_refusal(file_path),
            filename: entry
                .get("filename")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }
    });
    requests.collect()
}

/// What Node says of a path that is no text. `None` for a text.
fn path_refusal(path: Option<&Value>) -> Option<String> {
    let received = match path {
        Some(Value::String(_)) => return None,
        None => "undefined".to_owned(),
        Some(Value::Null) => "null".to_owned(),
        Some(value @ Value::Number(_)) => format!("type number ({})", rewritten(value)),
        Some(Value::Bool(value)) => format!("type boolean ({value})"),
        Some(Value::Array(_)) => "an instance of Array".to_owned(),
        Some(Value::Object(_)) => "an instance of Object".to_owned(),
    };
    Some(format!(
        "The \"path\" argument must be of type string or an instance of Buffer or URL. Received {received}"
    ))
}

/// The files a call names, and those that came with it. `None` when it has neither.
pub(crate) async fn attachments_of_call(
    attachments: Option<&Value>,
    context: &CommandContext,
) -> Option<PreparedAttachments> {
    let requests = requests_of(attachments);
    let staged = &context.caller.staged_attachments;
    if requests.is_empty() && staged.is_empty() {
        return None;
    }
    let mut prepared = if context.app.paths.host_id.is_some() {
        fetch_from_host(requests, context).await
    } else {
        let on_disk = requests.into_iter().map(|request| {
            let source = match request.refusal {
                Some(reason) => Source::Refused(reason),
                None => Source::Disk {
                    filename: request.filename,
                },
            };
            (request.file_path, source)
        });
        PreparedAttachments {
            ready: on_disk.collect(),
            failures: Vec::new(),
        }
    };
    let staged = staged.iter().cloned();
    prepared
        .ready
        .extend(staged.map(|staged| (staged.file_path, Source::Read(staged.file))));
    Some(prepared)
}

/// Counts one more file to what a call holds, or says why the call does not take it.
fn hold(held: &mut usize, more: usize) -> Result<(), String> {
    if *held + more > MAX_HELD_HOST_MEGABYTES * 1024 * 1024 {
        return Err(format!(
            "one call attaches at most {MAX_HELD_HOST_MEGABYTES}MB from a host"
        ));
    }
    *held += more;
    Ok(())
}

/// `fetchHostAttachments`
async fn fetch_from_host(requests: Vec<Request>, context: &CommandContext) -> PreparedAttachments {
    let mut prepared = PreparedAttachments::default();
    if requests.is_empty() {
        return prepared;
    }
    let access = context.app.remote.host_access();
    let mut held = 0;
    for request in requests {
        let (file_path, filename) = (request.file_path, request.filename);
        let read = match (&access, request.refusal) {
            (None, _) => Err(HOST_NOT_AVAILABLE.to_owned()),
            // The original asks the host for it. No host is asked for what is no path here.
            (Some(_), Some(reason)) => Err(reason),
            (Some(access), None) => {
                let host_path = context.app.paths.to_agent(&file_path);
                match read_host_bytes(&**access, &host_path, MAX_ATTACHMENT_BYTES, None).await {
                    Err(error) => Err(error.message().to_owned()),
                    Ok(HostFileRead::TooLarge(size)) => Err(attachment_too_large_message(size)),
                    Ok(HostFileRead::Missing) => Err("no such file on the host".to_owned()),
                    Ok(HostFileRead::Bytes(bytes)) => hold(&mut held, bytes.len()).map(|()| bytes),
                }
            }
        };
        match read {
            Ok(bytes) => {
                let file = attachment_from_bytes(&bytes, &file_path, filename.as_deref());
                prepared.ready.push((file_path, Source::Read(file)));
            }
            Err(reason) => prepared
                .failures
                .push(AttachmentFailure { file_path, reason }),
        }
    }
    prepared
}

/// `requestedAttachmentCount`
pub(crate) fn requested_count(prepared: Option<&PreparedAttachments>) -> usize {
    prepared.map_or(0, |prepared| prepared.ready.len() + prepared.failures.len())
}

/// Why a file on this computer was not read, in Node's words.
fn read_failure(
    files: &dyn AttachmentFiles,
    disk: &dyn Files,
    path: &str,
    error: &RepositoryError,
) -> String {
    let RepositoryError::File(error) = error else {
        return error.to_string();
    };
    // Windows refuses to open a folder as it does a file that is not the user's, so the disk is asked.
    if disk
        .stat(path)
        .is_ok_and(|stat| stat.kind == EntryKind::Directory)
    {
        return "EISDIR: illegal operation on a directory, read".to_owned();
    }
    let call = if files.size(path).is_err() {
        "stat"
    } else {
        "open"
    };
    file_error(error, call, Some(path)).to_string()
}

/// How many files were added, and why the others were not.
#[derive(Debug, Default)]
pub(crate) struct AddedAttachments {
    pub(crate) added: usize,
    /// `attachmentFailureNote`: goes at the end of an answer. Empty when every file was added.
    pub(crate) note: String,
}

/// `addPreparedAttachments`
pub(crate) fn add_attachments(
    prepared: &PreparedAttachments,
    app: &App,
    command: &str,
    mut add: impl FnMut(NewAttachment<'_>) -> Result<()>,
) -> AddedAttachments {
    let (files, disk) = (&*app.files, &*app.artifacts.disk);
    let mut failures: Vec<(&str, String)> = prepared
        .failures
        .iter()
        .map(|failure| (failure.file_path.as_str(), failure.reason.clone()))
        .collect();
    let mut added = 0;
    for (file_path, source) in &prepared.ready {
        let from_disk;
        let file = match source {
            Source::Read(file) => Ok(file),
            Source::Refused(reason) => Err(reason.clone()),
            Source::Disk { filename } => {
                from_disk = read_file_as_attachment(files, file_path, filename.as_deref());
                from_disk
                    .as_ref()
                    .map_err(|error| read_failure(files, disk, file_path, error))
            }
        };
        let done = file.and_then(|file| {
            let file = NewAttachment {
                filename: &file.filename,
                base64_data: &file.base64_data,
                media_type: file.media_type,
            };
            add(file).map_err(|error| error.to_string())
        });
        match done {
            Ok(()) => added += 1,
            Err(reason) => failures.push((file_path, reason)),
        }
    }
    for (file_path, reason) in &failures {
        tracing::error!("[{command}] Failed to attach file \"{file_path}\": {reason}");
    }
    AddedAttachments {
        added,
        note: failure_note(&failures),
    }
}

fn failure_note(failures: &[(&str, String)]) -> String {
    let files = match failures.len() {
        0 => return String::new(),
        1 => "One file was".to_owned(),
        files => format!("{files} files were"),
    };
    let lines: Vec<String> = failures
        .iter()
        .map(|(file_path, reason)| format!("{file_path}: {reason}"))
        .collect();
    format!(" {files} not attached. {}", lines.join("; "))
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::files::SystemFiles;
    use kangentic_db_repositories::{LocalAttachmentFiles, read_file_as_attachment};
    use serde_json::{Value, json};

    use super::{MAX_ATTACHMENT_BYTES, hold, read_failure, requests_of};

    /// The sizes alone, because files this large would take the memory that the limit is there to save.
    #[test]
    fn the_files_of_one_call_count_together() {
        let largest = usize::try_from(MAX_ATTACHMENT_BYTES).unwrap();
        let refused = || Err("one call attaches at most 200MB from a host".to_owned());
        let mut held = 0;
        for _ in 0..3 {
            assert_eq!(hold(&mut held, largest), Ok(()));
        }
        // One that is refused takes no room, so a smaller one after it still goes.
        assert_eq!(hold(&mut held, largest + 1), refused());
        assert_eq!(hold(&mut held, largest), Ok(()));
        assert_eq!(held, 200 * 1024 * 1024);
        assert_eq!(hold(&mut held, 1), refused());
        assert_eq!(hold(&mut held, 0), Ok(()));
    }

    #[test]
    fn a_folder_on_a_real_disk_is_named_as_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_str().unwrap();
        let error = read_file_as_attachment(&LocalAttachmentFiles, path, None).unwrap_err();
        assert_eq!(
            read_failure(&LocalAttachmentFiles, &SystemFiles, path, &error),
            "EISDIR: illegal operation on a directory, read"
        );
    }

    /// The words are those of Node 24 for `fs.statSync`. A recording cannot have them: its disk is made up.
    #[test]
    fn a_path_that_is_no_text_is_refused_as_node_does() {
        let given = json!([{}, { "filePath": null }, { "filePath": 5.0 }, { "filePath": true }, { "filePath": ["a"] }, { "filePath": {} }, null, { "filePath": "a" }]);
        let requests = requests_of(Some(&given)).into_iter();
        let requests: Vec<Value> = requests
            .map(|request| json!([request.file_path, request.refusal]))
            .collect();
        let refused = |path: &str, received: &str| {
            let reason = format!(
                "The \"path\" argument must be of type string or an instance of Buffer or URL. Received {received}"
            );
            json!([path, reason])
        };
        let expected = [
            refused("undefined", "undefined"),
            refused("null", "null"),
            refused("5", "type number (5)"),
            refused("true", "type boolean (true)"),
            refused("a", "an instance of Array"),
            refused("[object Object]", "an instance of Object"),
            json!(["a", null]),
        ];
        assert_eq!(requests, expected);
    }
}
