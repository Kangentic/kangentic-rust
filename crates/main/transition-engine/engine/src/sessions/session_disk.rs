//! The disk, and what a session's hooks left on it.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;

use crate::sessions::session_paths::{SessionOutputPaths, session_output_paths};

#[derive(Clone)]
pub struct SessionDisk {
    pub files: Arc<dyn Files>,
    pub platform: Platform,
}

impl SessionDisk {
    /// The files of one session of a project.
    pub(crate) fn output_paths(&self, project_path: &str, record_id: &str) -> SessionOutputPaths {
        let folder = self
            .platform
            .join(&[project_path, ".kangentic", "sessions", record_id]);
        session_output_paths(self.platform, &folder)
    }

    /// Asks the disk on a thread that may wait for it.
    pub(crate) async fn ask<Answer: Send + 'static>(
        &self,
        question: impl FnOnce(&dyn Files) -> Answer + Send + 'static,
    ) -> Answer {
        let files = Arc::clone(&self.files);
        match tokio::task::spawn_blocking(move || question(&*files)).await {
            Ok(answer) => answer,
            Err(error) => match error.try_into_panic() {
                Ok(panic) => std::panic::resume_unwind(panic),
                // The app is closing, so nothing waits for this any more.
                Err(_) => std::future::pending().await,
            },
        }
    }

    /// `None` for a file that cannot be read.
    pub(crate) async fn read_text(&self, path: String) -> Option<String> {
        self.ask(move |files| files.read_text(&path).ok()).await
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::files::SystemFiles;

    use super::*;

    /// A read of the disk that panics reaches who asked, who would else wait for ever.
    #[test]
    #[should_panic(expected = "the disk gave up")]
    fn a_question_that_panics_is_heard_by_who_asked() {
        let disk = SessionDisk {
            files: Arc::new(SystemFiles),
            platform: Platform::current(),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(disk.ask::<()>(|_| panic!("the disk gave up")));
    }
}
