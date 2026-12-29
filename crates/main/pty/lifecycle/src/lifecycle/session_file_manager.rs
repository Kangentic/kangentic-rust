//! What happens to a session's files when it is paused, when its terminal exits and when it is removed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::files::Files;

use crate::readers::parent_folder;
use crate::readers::session_history_reader::SessionHistoryReader;
use crate::readers::status_file_reader::StatusFileReader;

/// Reads one kind of file of a session. [`StatusFileReader`] and [`SessionHistoryReader`] are the two.
pub trait SessionReaders {
    /// Stops to read the agent's history file.
    fn detach_history(&self, session_id: &str);
    /// Stops to read the status and events files, and deletes them.
    fn detach_status(&self, session_id: &str);
    /// Stops to read the status and events files, and leaves them.
    fn detach_status_without_cleanup(&self, session_id: &str);
}

/// The app's two readers.
pub struct Readers {
    pub history: Rc<SessionHistoryReader>,
    pub status: Rc<StatusFileReader>,
}

impl SessionReaders for Readers {
    fn detach_history(&self, session_id: &str) {
        self.history.detach(session_id);
    }

    fn detach_status(&self, session_id: &str) {
        self.status.detach(session_id);
    }

    fn detach_status_without_cleanup(&self, session_id: &str) {
        self.status.detach_without_cleanup(session_id);
    }
}

/// The folder of a session's files, for as long as they may be deleted with it.
type SessionFolder = Option<String>;

pub struct SessionFileManager {
    readers: Rc<dyn SessionReaders>,
    files: Arc<dyn Files>,
    folders: RefCell<HashMap<String, SessionFolder>>,
}

impl SessionFileManager {
    #[must_use]
    pub fn new(readers: Rc<dyn SessionReaders>, files: Arc<dyn Files>) -> Self {
        Self {
            readers,
            files,
            folders: RefCell::default(),
        }
    }

    /// Notes a session at its start. Its folder is the one its status file is in.
    pub fn register(&self, session_id: &str, status_output_path: Option<&str>) {
        let folder = status_output_path
            .filter(|path| !path.is_empty())
            .map(|path| parent_folder(path).to_owned());
        self.folders
            .borrow_mut()
            .insert(session_id.to_owned(), folder);
    }

    /// The session is paused: its files stay for the resume, also when the session is removed later.
    pub fn detach_preserving_files(&self, session_id: &str) {
        self.readers.detach_history(session_id);
        self.readers.detach_status_without_cleanup(session_id);
        if let Some(folder) = self.folders.borrow_mut().get_mut(session_id) {
            *folder = None;
        }
    }

    /// The terminal exited. The history is still read, because an agent can write to it after its exit.
    pub fn detach_on_pty_exit(&self, session_id: &str) {
        self.readers.detach_status_without_cleanup(session_id);
    }

    /// The session is removed, and its files with it.
    pub fn detach_and_delete(&self, session_id: &str) {
        self.readers.detach_history(session_id);
        self.readers.detach_status(session_id);
        let folder = self.folders.borrow_mut().remove(session_id).flatten();
        let Some(folder) = folder else { return };
        // Whatever is gone already is fine.
        let _ = self.files.remove_file(&format!("{folder}/settings.json"));
        if !folder.is_empty() {
            // A folder that is in use stays, with a few small files in it.
            let _ = self.files.remove_tree(&folder);
        }
    }

    /// Forgets the session, and leaves its files.
    pub fn remove_session(&self, session_id: &str) {
        self.folders.borrow_mut().remove(session_id);
    }
}

#[cfg(test)]
mod tests;
