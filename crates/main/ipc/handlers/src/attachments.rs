//! What the messages about attachments share, for a task's and for those of the backlog.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_ipc_helpers::attachment_open::{
    AttachmentPlace, OpenableAttachment, open_attachment_file,
};
use kangentic_ipc_helpers::open_path::PathOpener;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js;

use crate::app::Failure;

const MOST_BYTES: usize = 10 * 1024 * 1024;

/// `openAttachmentFile`
pub trait AttachmentOpener {
    /// Gives an empty text when it opened, and otherwise why it did not.
    fn open(
        &self,
        attachment: OpenableAttachment<'_>,
    ) -> LocalBoxFuture<'static, Result<String, Failure>>;
}

/// Opens an attachment with the system's own program for it.
#[derive(Clone)]
pub struct SystemAttachmentOpener {
    pub opener: PathOpener,
    pub files: Arc<dyn Files>,
    pub platform: Platform,
    /// `os.tmpdir()`
    pub temp_folder: Rc<str>,
}

impl AttachmentOpener for SystemAttachmentOpener {
    fn open(
        &self,
        attachment: OpenableAttachment<'_>,
    ) -> LocalBoxFuture<'static, Result<String, Failure>> {
        let this = self.clone();
        let [id, filename, file_path] =
            [attachment.id, attachment.filename, attachment.file_path].map(str::to_owned);
        Box::pin(async move {
            let place = AttachmentPlace {
                files: &*this.files,
                platform: this.platform,
                temp_folder: &this.temp_folder,
            };
            let attachment = OpenableAttachment {
                id: &id,
                filename: &filename,
                file_path: &file_path,
            };
            Ok(open_attachment_file(&this.opener, place, attachment, None).await?)
        })
    }
}

impl fmt::Debug for SystemAttachmentOpener {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SystemAttachmentOpener")
            .finish_non_exhaustive()
    }
}

/// `Buffer.byteLength(text, 'base64')`, which counts and never looks at what the text is.
fn base64_length(text: &str) -> usize {
    let mut length = text.encode_utf16().count();
    if let Some(rest) = text.strip_suffix('=') {
        length -= 1;
        if length > 1 && rest.ends_with('=') {
            length -= 1;
        }
    }
    (length * 3) >> 2
}

/// Refuses a file of more than 10 MB.
pub(crate) fn refuse_too_large(base64_data: &str) -> Result<(), RefusalError> {
    let size = base64_length(base64_data);
    if size <= MOST_BYTES {
        return Ok(());
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a text in memory is far below 2^53 bytes"
    )]
    let megabytes = size as f64 / 1024.0 / 1024.0;
    Err(RefusalError::new(format!(
        "Attachment exceeds 10MB limit ({}MB)",
        js::to_fixed(megabytes, 1)
    )))
}
