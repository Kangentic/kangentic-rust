//! What one agent left for the next one on a task.

use kangentic_db_repositories::HandoffRepository;
use kangentic_shared_types::HandoffRecord;

use super::filled;
use crate::app::{Failure, ProjectRepos};

/// The message about handoffs.
#[derive(Debug, Clone)]
pub struct HandoffMessages {
    pub repos: ProjectRepos,
}

impl HandoffMessages {
    /// `IPC.HANDOFF_LIST`: those of a task of the open project.
    ///
    /// # Errors
    /// When the database cannot be read.
    pub fn list(&self, task_id: &str) -> Result<Vec<HandoffRecord>, Failure> {
        let Some(project_id) = filled(self.repos.open.id()) else {
            return Ok(Vec::new());
        };
        let database = self.repos.databases.get(&project_id)?;
        let handoffs = HandoffRepository::new(&database, &*self.repos.stamps);
        Ok(handoffs.list_by_task_id(task_id)?)
    }
}
