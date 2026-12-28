//! What workflows do when a project goes: `workflow-hidden-project.ts`, for one whose SSH host was removed, and
//! `workflow-project-delete.ts`.

use indexmap::IndexMap;
use kangentic_shared_types::WorkflowState;

use crate::error::Result;
use crate::service::{PauseOptions, first_eight};
use crate::workflows::Workflows;

/// A workflow of another project that had tasks on the deleted board.
struct Candidate {
    home_project_id: String,
    /// How many tasks it has left.
    survivors: usize,
}

impl Workflows {
    /// `pauseWorkflowsOfProject`: those that live in the project, and those with a task on its board.
    pub async fn pause_workflows_of_project(&self, project_id: &str) {
        let homes = match self.homes_of_workflows(project_id) {
            Ok(homes) => homes,
            Err(error) => {
                self.report(&error, "hidden_project_read");
                tracing::warn!(
                    "[WORKFLOW] Could not read the workflows of project {}, whose host is being removed: {error}",
                    first_eight(project_id)
                );
                return;
            }
        };
        for (workflow_id, home_project_id) in &homes {
            if let Err(error) = self
                .pause_for_removed_host(home_project_id, workflow_id)
                .await
            {
                self.report(&error, "hidden_project_pause");
                tracing::warn!(
                    "[WORKFLOW] Could not pause workflow {} for a removed host: {error}",
                    first_eight(workflow_id)
                );
            }
        }
    }

    /// The home project of each workflow on a board.
    fn homes_of_workflows(&self, project_id: &str) -> Result<IndexMap<String, String>> {
        let mut homes = IndexMap::new();
        let Some(database) = self.existing_database(project_id)? else {
            return Ok(homes);
        };
        for membership in self.tasks_in(&database).list_workflow_memberships()? {
            let home = membership.workflow_project_id;
            homes.insert(
                membership.workflow_id,
                home.unwrap_or_else(|| project_id.to_owned()),
            );
        }
        for workflow in self.workflows_in(&database).list_open()? {
            homes.insert(workflow.id, project_id.to_owned());
        }
        Ok(homes)
    }

    async fn pause_for_removed_host(&self, home_project_id: &str, workflow_id: &str) -> Result<()> {
        let workflow = self.stored_workflow(home_project_id, workflow_id)?;
        if workflow.is_some_and(|workflow| workflow.state == WorkflowState::Running) {
            let source = "its host being removed";
            self.pause_workflow(
                home_project_id,
                workflow_id,
                source,
                PauseOptions::default(),
            )
            .await?;
        }
        Ok(())
    }

    /// `detachProjectFromWorkflows`: a workflow that this leaves with no task is deleted.
    ///
    /// # Errors
    /// When the projects cannot be listed.
    pub fn detach_project(&self, deleted_project_id: &str) -> Result<()> {
        let short_id = first_eight(deleted_project_id);
        let mut candidates: IndexMap<String, Candidate> = IndexMap::new();
        if let Err(error) = self.release_board(deleted_project_id, &mut candidates) {
            self.report(&error, "project_delete_detach");
            tracing::error!(
                "[PROJECT_DELETE] Could not read the workflows of project {short_id}: {error}"
            );
        }
        let mut unread_boards: Vec<String> = Vec::new();
        for project in self.app.projects.list_including_hidden()? {
            if project.id == deleted_project_id {
                continue;
            }
            match self.detach_from_board(&project.id, deleted_project_id, &mut candidates) {
                Ok(true) => {}
                Ok(false) => unread_boards.push(project.name),
                Err(error) => {
                    self.report(&error, "project_delete_detach");
                    tracing::error!(
                        "[PROJECT_DELETE] Could not detach project {short_id} from the workflows on {}: {error}",
                        project.name
                    );
                    unread_boards.push(project.name);
                }
            }
        }
        if unread_boards.is_empty() {
            for (workflow_id, candidate) in &candidates {
                if candidate.survivors > 0 {
                    continue;
                }
                if let Err(error) = self.delete_emptied(&candidate.home_project_id, workflow_id) {
                    self.report(&error, "project_delete_workflows");
                    tracing::error!(
                        "[PROJECT_DELETE] Could not delete workflow {}, left with no tasks: {error}",
                        first_eight(workflow_id)
                    );
                }
            }
        } else if !candidates.is_empty() {
            tracing::warn!(
                "[PROJECT_DELETE] Left every workflow in place, since {} could not be read.",
                unread_boards.join(", ")
            );
        }
        self.wake_engine(None);
        Ok(())
    }

    /// Takes every task of the deleted board out of its workflow. `candidates` gets those of other projects.
    fn release_board(
        &self,
        deleted_project_id: &str,
        candidates: &mut IndexMap<String, Candidate>,
    ) -> Result<()> {
        let Some(database) = self.existing_database(deleted_project_id)? else {
            return Ok(());
        };
        let tasks = self.tasks_in(&database);
        for membership in tasks.list_workflow_memberships()? {
            let home = membership.workflow_project_id;
            if let Some(home_project_id) = home.filter(|home| home != deleted_project_id) {
                let candidate = Candidate {
                    home_project_id,
                    survivors: 0,
                };
                candidates.insert(membership.workflow_id, candidate);
            }
        }
        tasks.release_all_workflow_members()?;
        Ok(())
    }

    /// Removes every trace of the deleted project from one board. Answers no when the board has no database.
    fn detach_from_board(
        &self,
        project_id: &str,
        deleted_project_id: &str,
        candidates: &mut IndexMap<String, Candidate>,
    ) -> Result<bool> {
        let Some(database) = self.existing_database(project_id)? else {
            return Ok(false);
        };
        let tasks = self.tasks_in(&database);
        if tasks.release_members_of_home(deleted_project_id)? > 0 {
            self.announce_board_change(project_id);
        }
        let unlinked = self
            .links_in(&database)
            .delete_for_project(deleted_project_id)?;
        for workflow_id in &unlinked {
            self.workflows_in(&database).bump_revision(workflow_id)?;
            self.notify_changed(project_id, workflow_id);
        }
        for (workflow_id, candidate) in candidates {
            let members = tasks.list_by_workflow(workflow_id)?;
            let survivors = members.iter().filter(|task| {
                task.workflow_project_id.as_deref().unwrap_or(project_id)
                    == candidate.home_project_id
            });
            candidate.survivors += survivors.count();
        }
        Ok(true)
    }

    fn delete_emptied(&self, home_project_id: &str, workflow_id: &str) -> Result<()> {
        let workflow = self.stored_workflow(home_project_id, workflow_id)?;
        let has_started = workflow.is_some_and(|workflow| {
            workflow.state == WorkflowState::Running || workflow.state == WorkflowState::Paused
        });
        if has_started {
            self.delete_workflow(home_project_id, workflow_id)?;
        }
        Ok(())
    }
}
