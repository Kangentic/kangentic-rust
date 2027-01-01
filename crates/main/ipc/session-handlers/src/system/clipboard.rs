//! The clipboard: pictures that are pasted into a terminal, and text that is copied.

use std::fmt;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_ipc_task_lifecycle::files::clipboard_image::{
    Clipboard, PastedImages, read_clipboard_image,
};
use serde_json::Value;

use crate::app::Failure;

/// `clipboard.writeText`
pub trait ClipboardText {
    fn write_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// The messages about the clipboard.
#[derive(Clone)]
pub struct ClipboardMessages {
    pub clipboard: Rc<dyn Clipboard>,
    pub text: Rc<dyn ClipboardText>,
    pub pasted: Rc<PastedImages>,
    pub timers: Rc<Timers>,
}

impl ClipboardMessages {
    /// `IPC.CLIPBOARD_READ_IMAGE`: the picture on the clipboard as a file, by its path. `None` when there is none.
    pub async fn read_image(&self) -> Option<String> {
        let picture = read_clipboard_image(&*self.clipboard).await?;
        self.pasted.write(picture, self.timers.now_ms())
    }

    /// `IPC.CLIPBOARD_SAVE_IMAGE`: a picture that the page has, as a file. `None` when it is no picture. A page may
    /// send something else than bytes, which is `None` here.
    #[must_use]
    pub fn save_image(&self, bytes: Option<&[u8]>) -> Option<String> {
        let bytes = bytes.filter(|bytes| !bytes.is_empty())?;
        let picture = self.clipboard.decode(bytes);
        if picture.is_empty() {
            return None;
        }
        self.pasted.write(picture, self.timers.now_ms())
    }

    /// `IPC.CLIPBOARD_READ_SAVED_IMAGE`: a picture that was pasted, as an address a page can show. No other file is
    /// read.
    #[must_use]
    pub fn read_saved_image(&self, path: &Value) -> Option<String> {
        let bytes = self.pasted.read(path.as_str()?)?;
        Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
    }

    /// `IPC.CLIPBOARD_WRITE_TEXT`. What is no text, or an empty one, leaves the clipboard as it is.
    ///
    /// # Errors
    /// When the clipboard does not take it.
    pub async fn write_text(&self, text: &Value) -> Result<(), Failure> {
        match text.as_str().filter(|text| !text.is_empty()) {
            Some(text) => self.text.write_text(text).await,
            None => Ok(()),
        }
    }
}

impl fmt::Debug for ClipboardMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClipboardMessages")
            .finish_non_exhaustive()
    }
}
