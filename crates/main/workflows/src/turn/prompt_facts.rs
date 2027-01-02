//! What a task's agent is told about its workflow: `workflow-prompt-facts.ts`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_agent_launch::prompt::{WorkflowBlocker, WorkflowDependent, WorkflowXmlInput};
use kangentic_shared_domain::project_boards::board_of_column;
use kangentic_shared_domain::workflows::{done_column, next_on_route, route_columns};
use kangentic_shared_types::{PermissionMode, Swimlane, Task};
use rusqlite::Connection;

use crate::error::Result;
use crate::service::home::{given, is_archived};
use crate::workflows::Workflows;

/// The columns of every board of the projects that were read.
type Boards = RefCell<HashMap<String, Rc<[Swimlane]>>>;

impl Workflows {
    /// `readWorkflowPromptFacts`: `None` for a task in no workflow, and when something cannot be read.
    #[must_use]
    pub fn prompt_facts(&self, task: &Task, project_id: Option<&str>) -> Option<WorkflowXmlInput> {
        let project_id = project_id.filter(|id| !id.is_empty())?;
        let workflow_id = given(task.workflow_id.as_ref())?;
        self.read_prompt_facts(task, project_id, workflow_id)
            .unwrap_or_else(|error| {
                self.report(&error, "prompt_facts");
                None
            })
    }

    fn read_prompt_facts(
        &self,
        task: &Task,
        project_id: &str,
        workflow_id: &str,
    ) -> Result<Option<WorkflowXmlInput>> {
        let home = task.workflow_project_id.as_deref().unwrap_or(project_id);
        let Some(home) = self.existing_database(home)? else {
            return Ok(None);
        };
        let Some(workflow) = self.workflows_in(&home).get_by_id(workflow_id)? else {
            return Ok(None);
        };
        let all: Rc<[Swimlane]> = self
            .columns_in(&*self.database(project_id)?)
            .list_all()?
            .into();
        let boards = Boards::new(HashMap::from([(project_id.to_owned(), all.clone())]));
        let (waits_for, blocks) = self.linked_tasks(&home, task, &boards)?;
        let columns = board_of_column(&all, Some(&task.swimlane_id));

        let own = columns.iter().find(|column| column.id == task.swimlane_id);
        let as_run = |column: &Swimlane| self.as_task_runs_it(column, task, project_id, &columns);
        let current = own.map(as_run).transpose()?;
        let plans = |column: &&Swimlane| {
            column
                .permission_mode
                .as_ref()
                .is_some_and(|mode| *mode == PermissionMode::Plan)
        };
        let plan_exit_to = current
            .as_ref()
            .filter(plans)
            .and_then(|current| next_on_route(&columns, task.into(), &current.id));
        let route = route_columns(&columns, task.into());
        let mut own_conversation = Vec::new();
        for column in &route {
            let is_isolated = match &current {
                Some(current) if current.id == column.id => {
                    self.app.board_profiles.is_isolated(current)
                }
                _ => self.app.board_profiles.is_isolated(&as_run(column)?),
            };
            if is_isolated {
                own_conversation.push(column.name.clone());
            }
        }
        let with_done = route.into_iter().chain(done_column(&columns));
        Ok(Some(WorkflowXmlInput {
            title: workflow.title,
            route: with_done.map(|column| column.name.clone()).collect(),
            plan_exit_to: plan_exit_to.map(|column| column.name.clone()),
            column: current.map(|current| current.name),
            own_conversation,
            waits_for,
            blocks,
        }))
    }

    fn linked_tasks(
        &self,
        home: &Connection,
        task: &Task,
        boards: &Boards,
    ) -> Result<(Vec<WorkflowBlocker>, Vec<WorkflowDependent>)> {
        let links = self.links_in(home);
        let mut waits_for = Vec::new();
        for link in links.list_blockers_of(&task.id)? {
            let blocker = self.linked_task(&link.blocker_project_id, &link.blocker_task_id, boards);
            if let Some((blocker, column)) = blocker {
                waits_for.push(WorkflowBlocker {
                    number: blocker.display_id,
                    title: blocker.title,
                    column,
                    branch: blocker.branch_name,
                    pr_url: blocker.pr_url,
                });
            }
        }
        let mut blocks = Vec::new();
        for link in links.list_blocked_by(&task.id)? {
            let blocked = self.linked_task(&link.blocked_project_id, &link.blocked_task_id, boards);
            if let Some((blocked, column)) = blocked {
                blocks.push(WorkflowDependent {
                    number: blocked.display_id,
                    title: blocked.title,
                    column,
                });
            }
        }
        Ok((waits_for, blocks))
    }

    /// The task at the other end of a link, with the name of its column. `None` when it cannot be read.
    fn linked_task(
        &self,
        project_id: &str,
        task_id: &str,
        boards: &Boards,
    ) -> Option<(Task, String)> {
        let read = || -> Result<Option<(Task, String)>> {
            let Some(database) = self.existing_database(project_id)? else {
                return Ok(None);
            };
            let Some(task) = self.tasks_in(&database).get_by_id(task_id)? else {
                return Ok(None);
            };
            let known = boards.borrow().get(project_id).cloned();
            let columns: Rc<[Swimlane]> = match known {
                Some(columns) => columns,
                None => {
                    let columns: Rc<[Swimlane]> = self.columns_in(&database).list_all()?.into();
                    boards
                        .borrow_mut()
                        .insert(project_id.to_owned(), columns.clone());
                    columns
                }
            };
            // Kept from 0.77.0: a column that is gone is on no board, so this is the Done of the project's first one.
            let column = columns
                .iter()
                .find(|column| column.id == task.swimlane_id)
                .or_else(|| done_column(&columns).filter(|_| is_archived(&task)));
            let name = column
                .map_or("another column", |column| &column.name)
                .to_owned();
            Ok(Some((task, name)))
        };
        read().unwrap_or_else(|error| {
            self.report(&error, "prompt_link_read");
            None
        })
    }

    /// The column with what the task's board profile changes in it. Without the rest of the app, it is the
    /// column as the board has it.
    fn as_task_runs_it(
        &self,
        column: &Swimlane,
        task: &Task,
        project_id: &str,
        columns: &[Swimlane],
    ) -> Result<Swimlane> {
        let Some(profile_id) = given(task.profile_id.as_ref()).filter(|_| self.is_ready()) else {
            return Ok(column.clone());
        };
        let project = self.app.projects.get(project_id)?;
        let path = project.as_ref().map(|project| project.path.as_str());
        let profiles = &self.app.board_profiles;
        let profile = profiles.task_profile(&task.id, Some(profile_id), path);
        Ok(profiles.with_profile(column, profile.as_ref(), columns))
    }
}
