//! What the user reads when the global database cannot be read (`global-db-dialog.ts`).
//!
//! The usual causes are outside the app, such as a virus scan or a sync program that holds the file, so the
//! dialog names the file and the cause and offers to try again.

use std::error::Error;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_db_repositories::FailureLog;
use kangentic_i18n::t;

use super::{Databases, SoftDatabase, describe_failure};
use crate::config::{DataFolderFailure, DataFolderState, data_folder_failure_of};

const RETRY_BUTTON: usize = 0;
const QUIT_BUTTON: usize = 1;

/// A message with buttons (`Electron.MessageBoxOptions`). It is an error, and its buttons are plain ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageBox {
    pub title: &'static str,
    pub message: String,
    pub detail: String,
    pub buttons: Vec<String>,
    /// The button that Enter presses.
    pub default_button: usize,
    /// The button that Escape presses.
    pub cancel_button: usize,
}

/// The app's windows, as far as the dialog needs them.
pub trait DialogWindows: Send + Sync + 'static {
    type Window: Clone + Send + Sync;

    /// Every window, the hidden ones of the browser included.
    fn all(&self) -> Vec<Self::Window>;
    fn is_destroyed(&self, window: &Self::Window) -> bool;
    fn is_visible(&self, window: &Self::Window) -> bool;

    /// Shows the message without holding up the app, over `parent` when there is one. The answer is the pressed
    /// button.
    ///
    /// # Errors
    /// When it could not be shown.
    fn show_message_box(
        &self,
        parent: Option<&Self::Window>,
        message: MessageBox,
    ) -> impl Future<Output = Result<usize, Box<dyn Error + Send + Sync>>> + Send;

    /// Tells the window to load its list of projects again (`PROJECT_LIST_CHANGED`).
    fn send_project_list_changed(&self, window: &Self::Window);

    /// Quits the app.
    fn quit(&self);
}

/// The dialog, for the whole process.
pub struct GlobalDatabaseDialog<Windows> {
    databases: Arc<Databases>,
    log: Arc<SoftDatabase>,
    windows: Windows,
    /// The app's own tests have nobody to answer a dialog (`NODE_ENV=test`).
    suppressed: bool,
    notified: AtomicBool,
}

impl<Windows: DialogWindows> GlobalDatabaseDialog<Windows> {
    pub fn new(
        databases: Arc<Databases>,
        log: Arc<SoftDatabase>,
        windows: Windows,
        suppressed: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            databases,
            log,
            windows,
            suppressed,
            notified: AtomicBool::new(false),
        })
    }

    async fn asks_to_retry(
        &self,
        message: MessageBox,
        parent: Option<&Windows::Window>,
    ) -> Result<bool, Box<dyn Error + Send + Sync>> {
        let parent = parent.filter(|window| !self.windows.is_destroyed(window));
        let pressed = self.windows.show_message_box(parent, message).await?;
        Ok(pressed == RETRY_BUTTON)
    }

    fn message(&self, error: &(dyn Error + 'static)) -> MessageBox {
        let cause = describe_failure(error);
        let (message, detail) = match data_folder_failure_of(error) {
            Some(failure) => folder_text(failure, cause),
            None => (
                t!("Kangentic can't read its database"),
                vec![
                    self.databases
                        .paths()
                        .global_database()
                        .display()
                        .to_string(),
                    String::new(),
                    cause,
                    String::new(),
                    t!(
                        "This usually means another program is holding the file: an antivirus scan, a OneDrive or Dropbox sync, or a failing drive."
                    ),
                ],
            ),
        };
        MessageBox {
            title: "Kangentic",
            message,
            detail: detail.join("\n"),
            buttons: vec![t!("Retry", context: "Action"), t!("Quit")],
            default_button: RETRY_BUTTON,
            cancel_button: QUIT_BUTTON,
        }
    }

    /// Opens the database on a thread that may wait for the disk. `again` closes it first.
    async fn open(&self, again: bool) -> Result<(), Box<dyn Error + Send + Sync>> {
        let databases = Arc::clone(&self.databases);
        let open = move || {
            if again {
                databases.reset_global();
            }
            databases.global().map(drop)
        };
        Ok(tokio::task::spawn_blocking(open).await??)
    }

    /// Open the global database before the app starts anything that needs it, and ask until it opens or the user
    /// quits.
    ///
    /// # Errors
    /// The last failure, when the user chose to quit, or why the dialog could not be shown. The start must not go
    /// on then.
    ///
    /// Meanwhile a failed read shows no dialog of its own. A window can be there already and ask.
    pub async fn ensure_readable(&self) -> Result<(), Box<dyn Error + Send + Sync>> {
        self.notified.store(true, Ordering::Release);
        let mut is_retry = false;
        loop {
            let Err(error) = self.open(is_retry).await else {
                self.notified.store(false, Ordering::Release);
                return Ok(());
            };
            tracing::error!("[db] Global database is unreadable at startup: {error}");
            if self.suppressed {
                return Err(error);
            }
            if !self.asks_to_retry(self.message(&*error), None).await? {
                return Err(error);
            }
            is_retry = true;
        }
    }

    /// Tell the user of a read that failed while the app runs. Spawn the answer when there is one: it shows the
    /// dialog and does what the user picks.
    ///
    /// There is one dialog for as long as the database cannot be read. `parent` is the app's window. Without it a
    /// window the user can see is taken, never a hidden one of the browser, which would hide the dialog as well.
    pub fn notify_unavailable(
        self: &Arc<Self>,
        error: &(dyn Error + 'static),
        operation: &str,
        parent: Option<Windows::Window>,
    ) -> Option<impl Future<Output = ()> + Send + use<Windows>> {
        if self.notified.swap(true, Ordering::AcqRel) {
            return None;
        }
        tracing::error!(
            "[db] Global database unavailable ({operation}); notifying the user. {error}"
        );
        if self.suppressed {
            return None;
        }
        let dialog = Arc::clone(self);
        let message = self.message(error);
        Some(async move {
            if let Err(dialog_error) = dialog.ask_while_running(message, parent).await {
                dialog.log.report(&*dialog_error, "dialog_show");
                tracing::error!(
                    "[db] Failed to show the unreadable-database dialog: {dialog_error}"
                );
            }
        })
    }

    async fn ask_while_running(
        &self,
        message: MessageBox,
        parent: Option<Windows::Window>,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        let windows = &self.windows;
        let parent = parent
            .filter(|window| !windows.is_destroyed(window))
            .or_else(|| {
                windows
                    .all()
                    .into_iter()
                    .find(|window| !windows.is_destroyed(window) && windows.is_visible(window))
            });
        if !self.asks_to_retry(message, parent.as_ref()).await? {
            windows.quit();
            return Ok(());
        }
        if let Err(error) = self.open(true).await {
            tracing::error!("[db] Retry failed; the global database is still unreadable. {error}");
            return Ok(());
        }
        // A later failure may speak again.
        self.notified.store(false, Ordering::Release);
        // The window's list is from before the failure, and a project it still shows may not open.
        if let Some(parent) = parent.filter(|window| !windows.is_destroyed(window)) {
            windows.send_project_list_changed(&parent);
        }
        Ok(())
    }
}

/// A folder that could not be made has no database in it, so no program holds one.
fn folder_text(failure: &DataFolderFailure, cause: String) -> (String, Vec<String>) {
    let reason = match failure.state {
        DataFolderState::DriveMissing => Some(t!("The drive for this folder is not available.")),
        DataFolderState::DanglingLink => Some(t!(
            "A link in this path points to a folder that does not exist."
        )),
        DataFolderState::InvalidPath => {
            Some(t!("This path has characters Windows does not allow."))
        }
        DataFolderState::Other => None,
    };
    let mut detail = vec![failure.path.display().to_string(), String::new(), cause];
    if let Some(reason) = reason {
        detail.extend([String::new(), reason]);
    }
    (t!("Kangentic can't create its data folder"), detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DataFolderKind, DataFolderOrigin};

    /// The sentences are those of `global-db-dialog.ts`: what the user can do depends on what is wrong.
    #[test]
    fn a_data_folder_that_cannot_be_made_says_what_is_in_the_way() {
        for (state, reason) in [
            (
                DataFolderState::DriveMissing,
                Some("The drive for this folder is not available."),
            ),
            (
                DataFolderState::DanglingLink,
                Some("A link in this path points to a folder that does not exist."),
            ),
            (
                DataFolderState::InvalidPath,
                Some("This path has characters Windows does not allow."),
            ),
            (DataFolderState::Other, None),
        ] {
            let failure = DataFolderFailure {
                path: "/data".into(),
                kind: DataFolderKind::Config,
                origin: DataFolderOrigin::Home,
                state,
            };
            let (message, detail) = folder_text(&failure, "cause".to_owned());
            assert_eq!(message, "Kangentic can't create its data folder");
            let mut expected = vec!["/data", "", "cause"];
            if let Some(reason) = reason {
                expected.extend(["", reason]);
            }
            assert_eq!(detail, expected, "{state:?}");
        }
    }
}
