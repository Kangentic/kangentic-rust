//! Watches the files a sign-in writes, so that one made outside the app is noticed.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_launch::accounts::AnyError;

use crate::report::caught_of;

/// How long a file has to be quiet before the change counts.
pub const LOGIN_FILE_SETTLE: Duration = Duration::from_secs(2);
/// How often a file is looked at when the system does not tell of changes.
pub const LOGIN_FILE_POLL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedLoginFile {
    pub account_id: String,
    pub file_path: String,
}

/// Watches a file until it is dropped.
pub type Watching = Box<dyn Send + Sync>;

/// Watches one file: a `FileWatcher` with [`LOGIN_FILE_SETTLE`] and [`LOGIN_FILE_POLL`].
pub type WatchLoginFile =
    Box<dyn Fn(&str, Box<dyn Fn() + Send + Sync>) -> Result<Watching, AnyError> + Send + Sync>;

struct Watched {
    account_id: String,
    _watching: Watching,
}

/// `AccountLoginWatch`. The app has one.
pub struct AccountLoginWatch {
    /// Told the account whose file changed.
    on_change: Arc<dyn Fn(&str) + Send + Sync>,
    watch: WatchLoginFile,
    watched: Mutex<IndexMap<String, Watched>>,
}

impl fmt::Debug for AccountLoginWatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountLoginWatch")
            .field("files", &self.watched_files())
            .finish_non_exhaustive()
    }
}

impl AccountLoginWatch {
    #[must_use]
    pub fn new(on_change: Arc<dyn Fn(&str) + Send + Sync>, watch: WatchLoginFile) -> Self {
        Self {
            on_change,
            watch,
            watched: Mutex::default(),
        }
    }

    fn watched(&self) -> MutexGuard<'_, IndexMap<String, Watched>> {
        self.watched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Watches these files and no others. One that cannot be watched is left out, and tried again the next time.
    pub fn sync(&self, files: &[WatchedLoginFile]) {
        let wanted: IndexMap<&str, &str> = files
            .iter()
            .map(|file| (file.file_path.as_str(), file.account_id.as_str()))
            .collect();
        let unwanted: Vec<(String, Watched)> = self
            .watched()
            .extract_if(.., |file_path, watched| {
                wanted.get(file_path.as_str()) != Some(&watched.account_id.as_str())
            })
            .collect();
        // With no lock held, because closing can wait for a change that is being told.
        drop(unwanted);
        for (file_path, account_id) in wanted {
            if self.watched().contains_key(file_path) {
                continue;
            }
            let (on_change, changed) = (Arc::clone(&self.on_change), account_id.to_owned());
            match (self.watch)(file_path, Box::new(move || on_change(&changed))) {
                Ok(watching) => {
                    let watched = Watched {
                        account_id: account_id.to_owned(),
                        _watching: watching,
                    };
                    let _replaced = self.watched().insert(file_path.to_owned(), watched);
                }
                Err(error) => {
                    let caught = caught_of(&*error);
                    let name = caught.error().name.as_deref().unwrap_or("unknown");
                    tracing::warn!("[ACCOUNTS] Could not watch an account's login file: {name}");
                }
            }
        }
    }

    #[must_use]
    pub fn watched_files(&self) -> Vec<String> {
        self.watched().keys().cloned().collect()
    }

    pub fn dispose(&self) {
        let _closed = std::mem::take(&mut *self.watched());
    }
}
