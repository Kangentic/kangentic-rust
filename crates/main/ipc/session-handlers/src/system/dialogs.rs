//! The system's own dialogs for a folder or a file.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_ipc_helpers::picker_start_folder::resolve_picker_start_folder;
use kangentic_shared_types::{SelectFileOptions, SelectFolderOptions};

use crate::app::Failure;

/// `properties`: what can be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// `openFile`
    File,
    /// `openDirectory`
    Folder,
    /// `openDirectory` and `createDirectory`
    NewOrOldFolder,
}

/// The files a dialog shows: a name for them, and how their names end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

/// `dialog.showOpenDialog`'s options. What is `None` is the system's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenDialog {
    pub choice: Choice,
    pub title: Option<String>,
    pub button_label: Option<String>,
    /// Shown on macOS only.
    pub message: Option<String>,
    /// Where it opens.
    pub default_path: Option<String>,
    pub filter: Option<FileFilter>,
}

/// The dialogs, over the main window.
pub trait OpenDialogs {
    /// The paths that were chosen, and none when the dialog was cancelled.
    fn show(&self, dialog: OpenDialog) -> LocalBoxFuture<'static, Result<Vec<String>, Failure>>;
}

/// The messages that open a dialog.
#[derive(Clone)]
pub struct DialogMessages {
    pub dialogs: Rc<dyn OpenDialogs>,
    pub files: Arc<dyn Files>,
    pub platform: Platform,
    /// `app.getPath('home')`
    pub home: String,
    /// `lastPickedFolderParent`: the folder that held the last one chosen since the app started. It starts empty.
    pub last_parent: Rc<RefCell<Option<String>>>,
}

impl DialogMessages {
    /// `IPC.DIALOG_SELECT_FOLDER`. Without options it opens where the last folder was chosen.
    ///
    /// # Errors
    /// When the dialog does not open.
    pub async fn select_folder(
        &self,
        options: Option<SelectFolderOptions>,
    ) -> Result<Option<String>, Failure> {
        let (choice, options, known) = match options {
            Some(options) => (Choice::NewOrOldFolder, options, None),
            None => (
                Choice::Folder,
                SelectFolderOptions::default(),
                self.last_parent.borrow().clone(),
            ),
        };
        let start = options.default_path.or(known);
        let chosen = self.dialogs.show(OpenDialog {
            choice,
            title: options.title,
            button_label: options.button_label,
            message: options.message,
            default_path: Some(start.unwrap_or_else(|| self.home.clone())),
            filter: None,
        });
        let folder = chosen.await?.into_iter().next();
        if let Some(folder) = &folder {
            self.last_parent
                .replace(Some(self.platform.dirname(folder)));
        }
        Ok(folder)
    }

    /// `IPC.DIALOG_SELECT_FILE`
    ///
    /// # Errors
    /// When the dialog does not open.
    pub async fn select_file(
        &self,
        options: Option<SelectFileOptions>,
    ) -> Result<Option<String>, Failure> {
        let options = options.unwrap_or_default();
        let wanted = options.default_path.as_deref();
        let exists = |path: &str| self.files.exists(path);
        let start = resolve_picker_start_folder(self.platform, wanted, &self.home, exists);
        let chosen = self.dialogs.show(OpenDialog {
            choice: Choice::File,
            title: options.title,
            button_label: options.button_label,
            message: None,
            default_path: Some(start),
            filter: None,
        });
        Ok(chosen.await?.into_iter().next())
    }
}

impl fmt::Debug for DialogMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DialogMessages")
            .finish_non_exhaustive()
    }
}
