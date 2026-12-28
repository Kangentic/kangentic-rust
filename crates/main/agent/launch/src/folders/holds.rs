//! Which sessions still need a file that every session in a folder shares.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kangentic_agent_common::Platform;

/// The folder, written so that two ways to write one compare equal. A Mac's disk may tell upper from lower case,
/// so only Windows ignores it.
#[must_use]
pub fn shared_folder_key(folder: &str, platform: Platform) -> String {
    let resolved = platform.resolve(&[folder]);
    if platform.is_windows() {
        resolved.to_lowercase()
    } else {
        resolved
    }
}

#[derive(Debug)]
struct FolderHold {
    /// As the adapter wrote it.
    folder: String,
    key: String,
}

/// The holds of one agent on its shared files. An adapter writes the file when a session starts, and takes its
/// part out again when the last session of the folder ends.
///
/// A hold is by terminal session, never by task: the old session of a task may still be ending while the
/// next one runs.
#[derive(Debug)]
pub struct SharedFolderHolds {
    platform: Platform,
    by_session: Mutex<HashMap<String, FolderHold>>,
}

impl SharedFolderHolds {
    #[must_use]
    pub fn new(platform: Platform) -> Self {
        Self {
            platform,
            by_session: Mutex::default(),
        }
    }

    /// Notes that a session needs the file. Without an id there is nothing to note.
    pub fn retain(&self, session_id: Option<&str>, folder: &str) {
        let Some(session_id) = given(session_id) else {
            return;
        };
        let hold = FolderHold {
            folder: folder.to_owned(),
            key: shared_folder_key(folder, self.platform),
        };
        self.sessions().insert(session_id.to_owned(), hold);
    }

    /// Ends the hold of a session, and gives the folder to clean when no other session holds it: the one the
    /// session held, or `folder` when it held none. Without an id, as when a project is deleted, every hold
    /// on `folder` ends.
    pub fn release(&self, session_id: Option<&str>, folder: &str) -> Option<String> {
        let mut sessions = self.sessions();
        let Some(session_id) = given(session_id) else {
            let key = shared_folder_key(folder, self.platform);
            sessions.retain(|_, hold| hold.key != key);
            return Some(folder.to_owned());
        };
        let held = sessions.remove(session_id);
        let target = held.map_or_else(|| folder.to_owned(), |hold| hold.folder);
        let key = shared_folder_key(&target, self.platform);
        (!sessions.values().any(|hold| hold.key == key)).then_some(target)
    }

    #[must_use]
    pub fn holds(&self, session_id: &str) -> bool {
        self.sessions().contains_key(session_id)
    }

    #[must_use]
    pub fn is_held(&self, folder: &str) -> bool {
        let key = shared_folder_key(folder, self.platform);
        self.sessions().values().any(|hold| hold.key == key)
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<String, FolderHold>> {
        self.by_session
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn given(session_id: Option<&str>) -> Option<&str> {
    session_id.filter(|id| !id.is_empty())
}
