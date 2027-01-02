//! Who approves a task's plan: `workflow-task-plan-approval.ts`, and what `kangentic-agent-launch` needs to
//! read and write plan approvals.

use kangentic_agent_launch::plan_approval::{
    AgentChoice, PlanBoards, StoredApproval, WorkflowMembership, WorkflowNotices, WorkflowStore,
    WorkflowTasks, adopt_legacy_plan_approval, read_task_plan_approval,
};
use kangentic_shared_domain::workflows::{normalize_task_plan_approval, refusals};
use kangentic_shared_types::{
    BoardProfile, PlanApproval, Project, Swimlane, SwimlaneRole, Task, TaskPlanApproval, Workflow,
    WorkflowDraft, WorkflowStepPlan,
};
use rusqlite::{Connection, params};

use crate::error::{Result, WorkflowError};
use crate::service::home::is_archived;
use crate::service::requests::require_started;
use crate::turn::step_condition::has_role;
use crate::workflows::Workflows;

/// A task on a board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskOnBoard<'a> {
    pub project_id: &'a str,
    pub task_id: &'a str,
}

impl Workflows {
    /// `setTaskPlanApproval`: the task as it is afterwards.
    ///
    /// # Errors
    /// When the workflow has no such task, its plan is past approval, or a database fails.
    pub fn set_task_plan_approval(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        on_board: TaskOnBoard<'_>,
        requested: Option<PlanApproval>,
    ) -> Result<Task> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let workflow = adopt_legacy_plan_approval(self, home_project_id, workflow)?;
        require_started(&workflow, "setting a task's plan approval")?;
        let TaskOnBoard {
            project_id,
            task_id,
        } = on_board;
        let database = self
            .existing_database(project_id)?
            .ok_or_else(|| WorkflowError::request("That board is no longer in Kangentic."))?;
        let tasks = self.tasks_in(&database);
        let missing = || WorkflowError::request(format!("No task \"{task_id}\" on that board."));
        let task = tasks.get_by_id(task_id)?.ok_or_else(missing)?;
        let label = format!("#{}", task.display_id);
        if task.workflow_id.as_ref() != Some(&workflow.id) {
            return Err(WorkflowError::request(format!(
                "{label} is not in \"{}\".",
                workflow.title
            )));
        }
        let columns = self.columns_beside(&database, &task.swimlane_id)?;
        let column = columns.iter().find(|column| column.id == task.swimlane_id);
        if is_archived(&task) || column.is_some_and(|column| has_role(column, SwimlaneRole::Done)) {
            return Err(WorkflowError::request(
                refusals::plan_done(&label).english(),
            ));
        }
        let legacy = workflow.plan_approval.as_ref();
        let boards = self.plan_boards(project_id)?;
        let view = read_task_plan_approval(boards, project_id, &task, legacy, &columns);
        if let Some(view) = view.as_ref().filter(|view| view.passed) {
            let refusal = refusals::plan_passed(&label, &view.column.name);
            return Err(WorkflowError::request(refusal.english()));
        }
        let stored = stored_plan_approval(requested, view.as_ref(), legacy.is_some());
        self.store_plan_approval(&database, &task.id, stored.as_ref())?;
        self.workflows_in(&*self.database(home_project_id)?)
            .bump_revision(workflow_id)?;
        self.announce_board_change(project_id);
        self.notify_changed(home_project_id, workflow_id);
        tasks.get_by_id(&task.id)?.ok_or_else(missing)
    }

    /// The boards, for a read of a task's plan on this one. [`PlanBoards::project`] cannot say that the project
    /// could not be read, so that is found out here first.
    pub(crate) fn plan_boards(&self, project_id: &str) -> Result<&Self> {
        self.app.projects.get(project_id)?;
        Ok(self)
    }

    /// `TaskRepository.setPlanApproval`. The repository takes only the values this version knows, and a
    /// newer one may have written another.
    fn store_plan_approval(
        &self,
        database: &Connection,
        task_id: &str,
        approval: Option<&StoredApproval>,
    ) -> Result<()> {
        let known = approval.map(|approval| approval.known());
        match (approval, known) {
            (Some(unknown), Some(None)) => {
                let sql = "UPDATE tasks SET plan_approval = ? WHERE id = ?";
                database.execute(sql, params![unknown.as_str(), task_id])?;
                Ok(())
            }
            (_, known) => Ok(self
                .tasks_in(database)
                .set_plan_approval(task_id, known.flatten())?),
        }
    }
}

/// What the task's row gets. A setting that says what its column says is stored as none.
fn stored_plan_approval(
    requested: Option<PlanApproval>,
    view: Option<&TaskPlanApproval>,
    has_legacy: bool,
) -> Option<StoredApproval> {
    let Some(view) = view else {
        return requested.map(Into::into);
    };
    if has_legacy {
        return Some(requested.map_or_else(|| view.column_value.clone(), Into::into));
    }
    normalize_task_plan_approval(requested, &view.column_value).map(Into::into)
}

impl PlanBoards for Workflows {
    fn project(&self, project_id: &str) -> Option<Project> {
        self.app.projects.get(project_id).ok().flatten()
    }

    fn task_profile(
        &self,
        task_id: &str,
        profile_id: Option<&str>,
        project_path: Option<&str>,
    ) -> Option<BoardProfile> {
        let profiles = &self.app.board_profiles;
        profiles.task_profile(task_id, profile_id, project_path)
    }

    fn with_profile(
        &self,
        column: &Swimlane,
        profile: Option<&BoardProfile>,
        columns: &[Swimlane],
    ) -> Swimlane {
        self.app
            .board_profiles
            .with_profile(column, profile, columns)
    }

    fn target_agent(&self, choice: AgentChoice<'_>) -> String {
        self.app.agents.target(choice)
    }

    fn agent_plans(&self, agent: &str) -> Option<WorkflowStepPlan> {
        self.app.agents.plans(agent)
    }
}

impl WorkflowStore for Workflows {
    type Failure = WorkflowError;

    fn is_database_failure(failure: &WorkflowError) -> bool {
        failure.is_sqlite()
    }

    fn has_database(&self, project_id: &str) -> Result<bool> {
        Ok(self.existing_database(project_id)?.is_some())
    }

    fn columns(&self, project_id: &str) -> Vec<Swimlane> {
        self.safe_columns(project_id)
    }

    fn workflow(&self, home_project_id: &str, workflow_id: &str) -> Result<Option<Workflow>> {
        let database = self.database(home_project_id)?;
        Ok(self.workflows_in(&database).get_by_id(workflow_id)?)
    }

    fn workflow_tasks(&self, home_project_id: &str, workflow_id: &str) -> Result<WorkflowTasks> {
        let read = self.read_workflow_tasks(home_project_id, workflow_id)?;
        let tasks = read
            .tasks
            .into_iter()
            .map(|entry| (entry.project_id, entry.task));
        Ok(WorkflowTasks {
            tasks: tasks.collect(),
            is_partial: !read.unread_project_ids.is_empty(),
        })
    }

    fn write_adopted_draft(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        draft: &WorkflowDraft,
    ) -> Result<bool> {
        let database = self.database(home_project_id)?;
        Ok(self
            .workflows_in(&database)
            .write_adopted_draft(workflow_id, draft)?)
    }

    fn clear_legacy_plan_approval(&self, home_project_id: &str, workflow_id: &str) -> Result<()> {
        let database = self.database(home_project_id)?;
        Ok(self
            .workflows_in(&database)
            .clear_legacy_plan_approval(workflow_id)?)
    }

    fn set_task_plan_approval(
        &self,
        project_id: &str,
        task_id: &str,
        approval: &StoredApproval,
    ) -> Result<()> {
        self.store_plan_approval(&*self.database(project_id)?, task_id, Some(approval))
    }

    fn report_adoption(&self, failure: &WorkflowError) {
        self.report(failure, "plan_approval_adopt");
    }
}

impl WorkflowNotices for Workflows {
    type Failure = WorkflowError;

    fn memberships(&self, project_id: &str) -> Result<Vec<WorkflowMembership>> {
        let Some(database) = self.existing_database(project_id)? else {
            return Ok(Vec::new());
        };
        let on_board = self.tasks_in(&database).list_workflow_memberships()?;
        let memberships = on_board.into_iter().map(|on_board| WorkflowMembership {
            workflow_id: on_board.workflow_id,
            workflow_project_id: on_board.workflow_project_id,
        });
        Ok(memberships.collect())
    }

    fn project_ids(&self) -> Result<Vec<String>> {
        let projects = self.app.projects.list()?;
        Ok(projects.into_iter().map(|project| project.id).collect())
    }

    fn open_workflows(&self, project_id: &str) -> Result<Vec<Workflow>> {
        match self.existing_database(project_id)? {
            Some(database) => Ok(self.workflows_in(&database).list_open()?),
            None => Ok(Vec::new()),
        }
    }

    fn notify_changed(&self, home_project_id: &str, workflow_id: &str) {
        self.notify_changed(home_project_id, workflow_id);
    }
}
