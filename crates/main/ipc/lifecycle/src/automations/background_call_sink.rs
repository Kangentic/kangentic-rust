//! `background-call-sink.ts`: where the app's own runs of an agent are written down.

use std::fmt;
use std::rc::Rc;

use kangentic_automations::app::CallRecords;
use kangentic_db_repositories::RecordBackgroundCallInput;

use crate::app::{Failure, HANDLER_STEP, Reports};
use crate::projects::project_repos::ProjectRepos;

/// `backgroundCallSink`
pub struct BackgroundCallSink {
    pub repos: ProjectRepos,
    pub reports: Rc<dyn Reports>,
}

impl CallRecords for BackgroundCallSink {
    fn record(&self, project_id: &str, call: &RecordBackgroundCallInput) -> Result<(), Failure> {
        let exists = match self.repos.projects.get(project_id) {
            Ok(project) => project.is_some(),
            Err(error) => {
                let tags = [
                    ("area", "projects"),
                    ("step", "background_call_project_read"),
                ];
                self.reports.report(HANDLER_STEP, &error, &tags, &[]);
                false
            }
        };
        if exists {
            self.repos
                .of(Some(project_id))?
                .background_calls()
                .record(call)?;
        }
        Ok(())
    }
}

impl fmt::Debug for BackgroundCallSink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BackgroundCallSink")
            .finish_non_exhaustive()
    }
}
