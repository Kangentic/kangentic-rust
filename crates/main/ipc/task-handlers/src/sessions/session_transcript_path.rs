//! `session-transcript-path.ts`: keeps where an agent writes its conversation.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use kangentic_db_repositories::{RepositoryError, SessionRepository};

use crate::app::{AppState, Failure, ProjectRepos, Reports, SessionManager};

/// The source of its reports.
pub const SESSION_TRANSCRIPT_PATH: &str = "session_transcript_path";

pub struct TranscriptPaths {
    app: Rc<dyn AppState>,
    sessions: Rc<dyn SessionManager>,
    repos: ProjectRepos,
    reports: Rc<dyn Reports>,
    /// The path last written for each session, because an agent tells it many times.
    written: RefCell<HashMap<String, String>>,
}

impl TranscriptPaths {
    #[must_use]
    pub fn new(
        app: Rc<dyn AppState>,
        sessions: Rc<dyn SessionManager>,
        repos: ProjectRepos,
        reports: Rc<dyn Reports>,
    ) -> Self {
        Self {
            app,
            sessions,
            repos,
            reports,
            written: RefCell::default(),
        }
    }

    /// `persistTranscriptPath`: the path that came with what the session has used.
    pub fn persist(&self, session_id: &str, transcript_path: Option<&str>) {
        let Some(path) = transcript_path.filter(|path| !path.is_empty()) else {
            return;
        };
        if self.written.borrow().get(session_id).map(String::as_str) == Some(path) {
            return;
        }
        let is_written = self.write(session_id, "status_line", |sessions| {
            sessions.set_transcript_path(session_id, path)
        });
        if is_written {
            let mut written = self.written.borrow_mut();
            written.insert(session_id.to_owned(), path.to_owned());
        }
    }

    /// `persistHookTranscriptPath`: the path that the agent told as it started, for a row that has none.
    pub fn persist_from_hook(&self, session_id: &str, transcript_path: &str) {
        if !transcript_path.is_empty() {
            self.write(session_id, "session_start_hook", |sessions| {
                sessions.fill_transcript_path(session_id, transcript_path)
            });
        }
    }

    /// `forgetTranscriptPath`
    pub fn forget(&self, session_id: &str) {
        self.written.borrow_mut().remove(session_id);
    }

    /// Whether it was written. A failure is reported.
    fn write(
        &self,
        session_id: &str,
        stage: &'static str,
        write: impl FnOnce(&SessionRepository<'_>) -> Result<bool, RepositoryError>,
    ) -> bool {
        self.try_write(session_id, write).unwrap_or_else(|error| {
            let tags = [("stage", stage)];
            self.reports
                .report(SESSION_TRANSCRIPT_PATH, &*error, &tags, &[]);
            false
        })
    }

    fn try_write(
        &self,
        session_id: &str,
        write: impl FnOnce(&SessionRepository<'_>) -> Result<bool, RepositoryError>,
    ) -> Result<bool, Failure> {
        if self.app.is_shutting_down() {
            return Ok(false);
        }
        let has_no_row = self.sessions.get(session_id).is_some_and(|session| {
            session.transient == Some(true)
                || session
                    .workflow_id
                    .flatten()
                    .is_some_and(|id| !id.is_empty())
        });
        if has_no_row {
            return Ok(false);
        }
        let project_id = self.sessions.project_id_of(session_id);
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return Ok(false);
        };
        let Some(database) = self.repos.databases.open(&project_id) else {
            return Ok(false);
        };
        Ok(write(&SessionRepository::new(
            &database,
            &*self.repos.stamps,
        ))?)
    }
}

impl fmt::Debug for TranscriptPaths {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TranscriptPaths")
            .finish_non_exhaustive()
    }
}
