//! The tasks of a workflow, on every board: `workflow-tasks.ts`.

use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{Project, Task, Workflow, WorkflowDraftTask, WorkflowState};

use crate::error::Result;
use crate::service::lanes::board_id_of;
use crate::workflows::Workflows;

/// A task with the project it is on.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowTask {
    pub project_id: String,
    pub task: Task,
}

/// A task in a project whose SSH host was removed.
#[derive(Debug, Clone, PartialEq)]
pub struct HiddenWorkflowTask {
    pub project_id: String,
    /// The project's name.
    pub project_name: String,
    pub task: Task,
}

/// `readWorkflowTasks`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkflowTasksRead {
    pub tasks: Vec<WorkflowTask>,
    /// The boards that may have more: one that could not be read, or is hidden and has tasks.
    pub unread_project_ids: HashSet<String>,
    pub hidden_tasks: Vec<HiddenWorkflowTask>,
}

/// What became of the task at one end of a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkEndState {
    Present,
    Gone,
    /// It cannot be read now.
    Held,
}

/// `hiddenBoardsOf`: each board once.
#[must_use]
pub fn hidden_boards_of(hidden_tasks: &[HiddenWorkflowTask]) -> Vec<String> {
    let boards: IndexSet<&String> = hidden_tasks
        .iter()
        .map(|entry| &entry.project_name)
        .collect();
    boards.into_iter().cloned().collect()
}

impl Workflows {
    /// `workflowTasks`
    pub(crate) fn workflow_tasks(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<Vec<WorkflowTask>> {
        Ok(self
            .read_workflow_tasks(home_project_id, workflow_id)?
            .tasks)
    }

    /// `readWorkflowTasks`
    ///
    /// # Errors
    /// When something other than one board's database failed.
    pub fn read_workflow_tasks(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<WorkflowTasksRead> {
        let mut read = WorkflowTasksRead::default();
        for project in self.app.projects.list()? {
            for task in self.tasks_on(&project, home_project_id, workflow_id, &mut read)? {
                read.tasks.push(WorkflowTask {
                    project_id: project.id.clone(),
                    task,
                });
            }
        }
        for project in self.app.projects.list_hidden()? {
            for task in self.tasks_on(&project, home_project_id, workflow_id, &mut read)? {
                read.unread_project_ids.insert(project.id.clone());
                read.hidden_tasks.push(HiddenWorkflowTask {
                    project_id: project.id.clone(),
                    project_name: project.name.clone(),
                    task,
                });
            }
        }
        Ok(read)
    }

    /// The workflow's tasks on one board. A board whose database fails counts as unread.
    fn tasks_on(
        &self,
        project: &Project,
        home_project_id: &str,
        workflow_id: &str,
        read: &mut WorkflowTasksRead,
    ) -> Result<Vec<Task>> {
        let list = || -> Result<Vec<Task>> {
            let Some(database) = self.existing_database(&project.id)? else {
                return Ok(Vec::new());
            };
            let mut tasks = self.tasks_in(&database).list_by_workflow(workflow_id)?;
            tasks.retain(|task| {
                task.workflow_project_id.as_deref().unwrap_or(&project.id) == home_project_id
            });
            Ok(tasks)
        };
        list().or_else(|error| {
            if !error.is_sqlite() {
                return Err(error);
            }
            self.report(&error, "tasks_read");
            read.unread_project_ids.insert(project.id.clone());
            Ok(Vec::new())
        })
    }

    /// `workflowBoardProjectIds`: the other boards its agent may read.
    pub(crate) fn board_project_ids(
        &self,
        home_project_id: &str,
        workflow: &Workflow,
    ) -> Result<Vec<String>> {
        let planned = workflow.draft.iter().flat_map(|draft| &draft.tasks);
        let mut project_ids: IndexSet<String> = planned
            .filter_map(|planned| planned.project_id.clone())
            .filter(|project_id| !project_id.is_empty())
            .collect();
        let tasks = self.workflow_tasks(home_project_id, &workflow.id)?;
        project_ids.extend(tasks.into_iter().map(|task| task.project_id));
        project_ids.extend(workflow.agent_read_project_ids.iter().cloned());
        project_ids.shift_remove(home_project_id);
        Ok(project_ids.into_iter().collect())
    }

    /// `draftsPlannedOnBoard`: the titles of the workflows that have not started and plan a task on this board,
    /// whichever project they belong to. Nothing on the board shows such a task.
    ///
    /// # Errors
    /// When the projects cannot be listed, or something other than one project's database failed. A plan that is missed
    /// because its database failed is not lost: its start refuses, and names what is gone.
    pub fn drafts_planned_on_board(&self, project_id: &str, board_id: &str) -> Result<Vec<String>> {
        let is_on_board = |planned: &WorkflowDraftTask| {
            let columns = self.columns_of_planned(project_id, planned.into());
            board_id_of(&columns) == Some(board_id)
        };
        let mut titles = Vec::new();
        for project in self.app.projects.list()? {
            match self.drafts_planning(&project.id, project_id, is_on_board) {
                Ok(drafts) => titles.extend(drafts.into_iter().map(|open| open.title)),
                Err(error) if error.is_sqlite() => self.report(&error, "drafts_read"),
                Err(error) => return Err(error),
            }
        }
        Ok(titles)
    }

    /// The titles of the unfinished workflows that break when this project goes, each once: its own, the ones its
    /// tasks are in, and the ones that plan a task in it, whichever project they belong to. One that is hidden with
    /// its SSH host counts too.
    ///
    /// # Errors
    /// When a project cannot be read. An agent may not delete this one then.
    pub fn unfinished_workflows_using(&self, project_id: &str) -> Result<Vec<String>> {
        let mut titles: IndexMap<String, String> = IndexMap::new();
        let mut note = |workflow: Workflow| titles.insert(workflow.id, workflow.title);
        if let Some(database) = self.existing_database(project_id)? {
            for workflow in self.workflows_in(&database).list_open()? {
                note(workflow);
            }
            let memberships = self.tasks_in(&database).list_workflow_memberships()?;
            // A workflow is often in this same project, and each look takes the database itself.
            drop(database);
            for membership in memberships {
                let home = membership.workflow_project_id.as_deref();
                let home = home.unwrap_or(project_id);
                let workflow = self.stored_workflow(home, &membership.workflow_id)?;
                if let Some(workflow) = workflow.filter(|open| open.state != WorkflowState::Done) {
                    note(workflow);
                }
            }
        }
        for project in self.app.projects.list_including_hidden()? {
            for workflow in self.drafts_planning(&project.id, project_id, |_| true)? {
                note(workflow);
            }
        }
        Ok(titles.into_values().collect())
    }

    /// The unfinished workflows of one project that plan a matching task in another, or in itself.
    fn drafts_planning(
        &self,
        home_project_id: &str,
        project_id: &str,
        matches: impl Fn(&WorkflowDraftTask) -> bool,
    ) -> Result<Vec<Workflow>> {
        let Some(database) = self.existing_database(home_project_id)? else {
            return Ok(Vec::new());
        };
        let mut workflows = self.workflows_in(&database).list_open()?;
        workflows.retain(|workflow| {
            let mut planned = workflow.draft.iter().flat_map(|draft| &draft.tasks);
            planned.any(|planned| {
                let planned_in = planned.project_id.as_deref().unwrap_or(home_project_id);
                planned_in == project_id && matches(planned)
            })
        });
        Ok(workflows)
    }

    /// `linkEndState`
    pub(crate) fn link_end_state(
        &self,
        project_id: &str,
        task_id: &str,
        workflow_id: &str,
        present_task_ids: &HashSet<String>,
        unread_project_ids: &HashSet<String>,
    ) -> Result<LinkEndState> {
        if present_task_ids.contains(task_id) {
            return Ok(LinkEndState::Present);
        }
        if unread_project_ids.contains(project_id) {
            return Ok(LinkEndState::Held);
        }
        let look = || -> Result<LinkEndState> {
            if self.app.projects.get(project_id)?.is_none() {
                let is_hidden = self.app.projects.is_hidden(project_id)?;
                return Ok(if is_hidden {
                    LinkEndState::Held
                } else {
                    LinkEndState::Gone
                });
            }
            let Some(database) = self.existing_database(project_id)? else {
                return Ok(LinkEndState::Held);
            };
            let task = self.tasks_in(&database).get_by_id(task_id)?;
            let is_member =
                task.is_some_and(|task| task.workflow_id.as_deref() == Some(workflow_id));
            Ok(if is_member {
                LinkEndState::Held
            } else {
                LinkEndState::Gone
            })
        };
        look().or_else(|error| {
            if !error.is_sqlite() {
                return Err(error);
            }
            self.report(&error, "task_hold");
            Ok(LinkEndState::Held)
        })
    }
}
