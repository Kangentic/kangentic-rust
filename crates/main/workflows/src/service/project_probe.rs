//! What a project whose database is not open has to do with workflows: `workflow-project-probe.ts`.

use indexmap::IndexSet;

use crate::error::Result;
use crate::workflows::Workflows;

/// What the engine needs to know of a project before it opens it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectProbe {
    /// A workflow that runs or is paused lives in it.
    pub homes_active: bool,
    /// The workflows its tasks are in.
    pub member_of: IndexSet<String>,
}

const HAS_WORKFLOWS: &str =
    "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'workflows')";

impl Workflows {
    /// `probeWorkflowProject`
    pub(crate) fn probe_project(&self, project_id: &str) -> Result<ProjectProbe> {
        let mut probe = ProjectProbe::default();
        self.app.databases.peek(project_id, &mut |database| {
            if database.query_row(HAS_WORKFLOWS, [], |row| row.get::<_, bool>(0))? {
                probe = ProjectProbe {
                    homes_active: self.workflows_in(database).has_active()?,
                    member_of: self
                        .tasks_in(database)
                        .workflow_ids_on_board()?
                        .into_iter()
                        .collect(),
                };
            }
            Ok(())
        })?;
        Ok(probe)
    }
}
