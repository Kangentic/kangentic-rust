//! Whose plans the app approves in a workflow: a task's own setting, else its plan columns.

use std::collections::HashSet;
use std::fmt::Display;

use indexmap::IndexMap;
use kangentic_shared_domain::workflows::{
    Route, WorkflowPlanColumn, route_candidates, route_columns, task_place, task_plan_approval,
};
use kangentic_shared_types::{
    BoardProfile, OrUnknown, PermissionMode, PlanApproval, Project, Swimlane, Task,
    TaskPlanApproval, Workflow, WorkflowDraft, WorkflowDraftTask, WorkflowState, WorkflowStepPlan,
    WorkflowTaskPlace,
};

use crate::js;

/// A plan approval as a row or a file has it.
pub type StoredApproval = OrUnknown<PlanApproval>;

/// What names the agent that runs a task in a column, the first one set first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentChoice<'a> {
    pub task_override: Option<&'a str>,
    pub column: Option<&'a str>,
    pub task: Option<&'a str>,
    pub project_default: Option<&'a str>,
}

/// The boards, and the agents that run on them.
pub trait PlanBoards {
    /// `projectRepo.getById`
    fn project(&self, project_id: &str) -> Option<Project>;

    /// `loadTaskProfile`
    fn task_profile(
        &self,
        task_id: &str,
        profile_id: Option<&str>,
        project_path: Option<&str>,
    ) -> Option<BoardProfile>;

    /// `applyProfileToLane`, for a column that exists.
    fn with_profile(
        &self,
        column: &Swimlane,
        profile: Option<&BoardProfile>,
        columns: &[Swimlane],
    ) -> Swimlane;

    /// `resolveTargetAgent`
    fn target_agent(&self, choice: AgentChoice<'_>) -> String;

    /// The agent's display name, and whether the app can approve its plans. `None` for an agent the app does
    /// not have.
    fn agent_plans(&self, agent: &str) -> Option<WorkflowStepPlan>;
}

/// The tasks of a workflow on every board.
#[derive(Debug, Clone, Default)]
pub struct WorkflowTasks {
    /// Each task with the project it is on.
    pub tasks: Vec<(String, Task)>,
    /// A board could not be read, so tasks may be missing.
    pub is_partial: bool,
}

/// A workflow that has a task on a board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowMembership {
    pub workflow_id: String,
    /// The project the workflow lives in, when it is not the board's.
    pub workflow_project_id: Option<String>,
}

/// The databases of the projects. A project whose database file is gone has no rows, and gets no new file.
pub trait WorkflowStore {
    type Failure: Display;

    /// `isSqliteError`: the database failed, and not the app.
    fn is_database_failure(failure: &Self::Failure) -> bool;

    /// # Errors
    /// When the database is there and does not open.
    fn has_database(&self, project_id: &str) -> Result<bool, Self::Failure>;

    /// `safeLanes`: the columns of a board, or none when it cannot be read.
    fn columns(&self, project_id: &str) -> Vec<Swimlane>;

    /// `WorkflowRepository.getById`
    ///
    /// # Errors
    /// When the database cannot be read.
    fn workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<Option<Workflow>, Self::Failure>;

    /// `readWorkflowTasks`
    ///
    /// # Errors
    /// When something other than a database failed.
    fn workflow_tasks(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<WorkflowTasks, Self::Failure>;

    /// `writeAdoptedDraft`: whether the workflow was still a draft, and got it.
    ///
    /// # Errors
    /// When the database cannot be written.
    fn write_adopted_draft(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        draft: &WorkflowDraft,
    ) -> Result<bool, Self::Failure>;

    /// `clearLegacyPlanApproval`
    ///
    /// # Errors
    /// When the database cannot be written.
    fn clear_legacy_plan_approval(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<(), Self::Failure>;

    /// `TaskRepository.setPlanApproval`
    ///
    /// # Errors
    /// When the database cannot be written.
    fn set_task_plan_approval(
        &self,
        project_id: &str,
        task_id: &str,
        approval: &StoredApproval,
    ) -> Result<(), Self::Failure>;

    /// Reports a failure to the workflow reporter at the stage `plan_approval_adopt`.
    fn report_adoption(&self, failure: &Self::Failure);
}

/// What tells the workflows that read a board about a change on it.
pub trait WorkflowNotices {
    type Failure: Display;

    /// `listWorkflowMemberships`, or nothing for a project with no database.
    ///
    /// # Errors
    /// When the database cannot be read.
    fn memberships(&self, project_id: &str) -> Result<Vec<WorkflowMembership>, Self::Failure>;

    /// # Errors
    /// When the projects cannot be listed.
    fn project_ids(&self) -> Result<Vec<String>, Self::Failure>;

    /// `listOpen` of a project's workflows, or nothing for a project with no database.
    ///
    /// # Errors
    /// When the database cannot be read.
    fn open_workflows(&self, project_id: &str) -> Result<Vec<Workflow>, Self::Failure>;

    /// `notifyWorkflowChanged`
    fn notify_changed(&self, home_project_id: &str, workflow_id: &str);
}

/// A task of a plan that has not started.
#[derive(Debug, Clone)]
pub struct PlannedTask<'a> {
    pub key: &'a str,
    /// The board it is planned on, when that is not the workflow's own.
    pub project_id: Option<&'a str>,
    pub route: Route<'a>,
    pub profile_id: Option<&'a str>,
    pub agent_override: Option<&'a str>,
    pub plan_approval: Option<&'a StoredApproval>,
}

impl<'a> From<&'a WorkflowDraftTask> for PlannedTask<'a> {
    fn from(planned: &'a WorkflowDraftTask) -> Self {
        Self {
            key: &planned.key,
            project_id: planned.project_id.as_deref(),
            route: planned.into(),
            profile_id: planned.profile_id.as_deref(),
            agent_override: planned.agent_override.as_deref(),
            plan_approval: planned.plan_approval.as_ref(),
        }
    }
}

/// The plan approval of a task, with what its agent can do in every plan column of its board.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskPlanRead {
    pub plan_approval: Option<TaskPlanApproval>,
    /// By column, on the route or not.
    pub plan_steps: IndexMap<String, WorkflowStepPlan>,
}

/// One task on one board, for the four questions about its plan columns.
struct RoutedTask<'a, Boards> {
    boards: &'a Boards,
    columns: &'a [Swimlane],
    project: Option<Project>,
    route: Route<'a>,
    profile_owner: &'a str,
    profile_id: Option<&'a str>,
    agent_override: Option<&'a str>,
    agent: Option<&'a str>,
    set: Option<&'a StoredApproval>,
    place: WorkflowTaskPlace,
    column_id: Option<&'a str>,
}

/// A column the task plans in.
struct PlanStep<'a> {
    column: &'a Swimlane,
    plan: WorkflowStepPlan,
}

impl<'a, Boards: PlanBoards> RoutedTask<'a, Boards> {
    fn started(
        boards: &'a Boards,
        project_id: &str,
        task: &'a Task,
        columns: &'a [Swimlane],
    ) -> Self {
        Self {
            boards,
            columns,
            project: boards.project(project_id),
            route: task.into(),
            profile_owner: &task.id,
            profile_id: task.profile_id.as_deref(),
            agent_override: task.agent_override.as_deref(),
            agent: task.agent.as_deref(),
            set: task.plan_approval.as_ref(),
            place: task_place(columns, task),
            column_id: Some(&task.swimlane_id),
        }
    }

    fn planned(
        boards: &'a Boards,
        home_project_id: &str,
        planned: &PlannedTask<'a>,
        columns: &'a [Swimlane],
    ) -> Self {
        Self {
            boards,
            columns,
            project: boards.project(planned.project_id.unwrap_or(home_project_id)),
            route: planned.route,
            profile_owner: planned.key,
            profile_id: planned.profile_id,
            agent_override: planned.agent_override,
            agent: None,
            set: planned.plan_approval,
            place: WorkflowTaskPlace::Planned,
            column_id: None,
        }
    }

    /// Which of these columns the task plans in, with its Board Profile applied.
    fn plan_steps(&self, candidates: Vec<&'a Swimlane>) -> Vec<PlanStep<'a>> {
        let project_path = self.project.as_ref().map(|project| project.path.as_str());
        let profile = self
            .boards
            .task_profile(self.profile_owner, self.profile_id, project_path);
        let step = |column: &'a Swimlane| {
            let settings = self
                .boards
                .with_profile(column, profile.as_ref(), self.columns);
            let plans = settings
                .permission_mode
                .is_some_and(|mode| mode == PermissionMode::Plan);
            if !plans {
                return None;
            }
            let agent = self.boards.target_agent(AgentChoice {
                task_override: self.agent_override,
                column: settings.agent_override.as_deref(),
                task: self.agent,
                project_default: self
                    .project
                    .as_ref()
                    .map(|project| project.default_agent.as_str()),
            });
            let plan = self.boards.agent_plans(&agent).unwrap_or(WorkflowStepPlan {
                can_approve: false,
                agent_name: agent,
            });
            Some(PlanStep { column, plan })
        };
        candidates.into_iter().filter_map(step).collect()
    }

    fn approval<'step>(
        &self,
        legacy: Option<&StoredApproval>,
        steps: impl Iterator<Item = &'step PlanStep<'a>>,
    ) -> Option<TaskPlanApproval>
    where
        'a: 'step,
    {
        let mut last = None;
        let plan_columns: Vec<WorkflowPlanColumn> = steps
            .map(|PlanStep { column, plan }| {
                last = Some(*column);
                WorkflowPlanColumn {
                    name: column.name.clone(),
                    plan_approval: column.plan_approval.clone(),
                    agent_can_approve: plan.can_approve,
                    agent_name: plan.agent_name.clone(),
                }
            })
            .collect();
        let board_name = self
            .project
            .as_ref()
            .map_or("its board", |project| project.name.as_str());
        let set = self.set.or(legacy).cloned();
        task_plan_approval(set, &plan_columns, board_name, self.has_passed(last))
    }

    /// Whether the task is behind the last column it plans in.
    fn has_passed(&self, last: Option<&Swimlane>) -> bool {
        match self.place {
            WorkflowTaskPlace::Done => true,
            WorkflowTaskPlace::Working => {
                let current = self
                    .columns
                    .iter()
                    .find(|column| Some(column.id.as_str()) == self.column_id);
                current
                    .zip(last)
                    .is_some_and(|(current, last)| current.position.get() > last.position.get())
            }
            WorkflowTaskPlace::Planned | WorkflowTaskPlace::Todo => false,
        }
    }

    fn read_approval(&self, legacy: Option<&StoredApproval>) -> Option<TaskPlanApproval> {
        let steps = self.plan_steps(route_columns(self.columns, self.route));
        self.approval(legacy, steps.iter())
    }

    fn read_plan(&self, legacy: Option<&StoredApproval>) -> TaskPlanRead {
        let steps = self.plan_steps(route_candidates(self.columns));
        let on_route: HashSet<&str> = route_columns(self.columns, self.route)
            .into_iter()
            .map(|column| column.id.as_str())
            .collect();
        let route_steps = steps
            .iter()
            .filter(|step| on_route.contains(step.column.id.as_str()));
        TaskPlanRead {
            plan_approval: self.approval(legacy, route_steps),
            plan_steps: steps
                .into_iter()
                .map(|step| (step.column.id.clone(), step.plan))
                .collect(),
        }
    }

    fn read_step_ids(&self) -> HashSet<String> {
        self.plan_steps(route_candidates(self.columns))
            .into_iter()
            .map(|step| step.column.id.clone())
            .collect()
    }
}

/// The plan approval of a started task. `None` when it plans in no column of its route.
///
/// `legacy` is what the whole workflow had before each task got its own, read before
/// [`adopt_legacy_plan_approval`] ran.
pub fn read_task_plan_approval(
    boards: &impl PlanBoards,
    project_id: &str,
    task: &Task,
    legacy: Option<&StoredApproval>,
    columns: &[Swimlane],
) -> Option<TaskPlanApproval> {
    RoutedTask::started(boards, project_id, task, columns).read_approval(legacy)
}

/// The plan approval of a task before its workflow starts. `columns` are those of the board it is planned on.
pub fn read_planned_task_plan_approval(
    boards: &impl PlanBoards,
    home_project_id: &str,
    planned: &PlannedTask<'_>,
    legacy: Option<&StoredApproval>,
    columns: &[Swimlane],
) -> Option<TaskPlanApproval> {
    RoutedTask::planned(boards, home_project_id, planned, columns).read_approval(legacy)
}

/// The plan approval of a started task, with all its plan columns.
pub fn read_task_plan(
    boards: &impl PlanBoards,
    project_id: &str,
    task: &Task,
    legacy: Option<&StoredApproval>,
    columns: &[Swimlane],
) -> TaskPlanRead {
    RoutedTask::started(boards, project_id, task, columns).read_plan(legacy)
}

/// The plan approval of a task before its workflow starts, with all its plan columns.
pub fn read_planned_task_plan(
    boards: &impl PlanBoards,
    home_project_id: &str,
    planned: &PlannedTask<'_>,
    legacy: Option<&StoredApproval>,
    columns: &[Swimlane],
) -> TaskPlanRead {
    RoutedTask::planned(boards, home_project_id, planned, columns).read_plan(legacy)
}

/// The columns a started task plans in, on its route or not.
pub fn read_task_plan_step_ids(
    boards: &impl PlanBoards,
    project_id: &str,
    task: &Task,
    columns: &[Swimlane],
) -> HashSet<String> {
    RoutedTask::started(boards, project_id, task, columns).read_step_ids()
}

/// The columns a planned task will plan in, on its route or not.
pub fn read_planned_plan_step_ids(
    boards: &impl PlanBoards,
    home_project_id: &str,
    planned: &PlannedTask<'_>,
    columns: &[Swimlane],
) -> HashSet<String> {
    RoutedTask::planned(boards, home_project_id, planned, columns).read_step_ids()
}

/// Copies the plan approval of a whole workflow, which older versions set, to each of its tasks that has none
/// and is not done, then clears it. Returns the workflow as it is now.
///
/// When a board does not open, the value stays for the next read to try again. Nothing is announced, because
/// what each task gets is the same as before.
///
/// # Errors
/// When the workflow's own database does not open, or something other than a database failed.
pub fn adopt_legacy_plan_approval<Store: WorkflowStore>(
    store: &Store,
    home_project_id: &str,
    workflow: Workflow,
) -> Result<Workflow, Store::Failure> {
    let Some(legacy) = workflow
        .plan_approval
        .clone()
        .filter(|legacy| !legacy.as_str().is_empty())
    else {
        return Ok(workflow);
    };
    if !store.has_database(home_project_id)? {
        return Ok(workflow);
    }
    match copy_to_tasks(store, home_project_id, &workflow, &legacy) {
        Ok(true) => Ok(store
            .workflow(home_project_id, &workflow.id)?
            .unwrap_or(workflow)),
        Ok(false) => Ok(workflow),
        Err(failure) if Store::is_database_failure(&failure) => {
            store.report_adoption(&failure);
            let id = js::first_units(&workflow.id, 8);
            tracing::warn!(
                "[plan-approval] Could not move workflow {id}'s plan approval onto its tasks: {failure}"
            );
            Ok(workflow)
        }
        Err(failure) => Err(failure),
    }
}

/// Whether every task got its copy, and the workflow's own value is gone.
fn copy_to_tasks<Store: WorkflowStore>(
    store: &Store,
    home_project_id: &str,
    workflow: &Workflow,
    legacy: &StoredApproval,
) -> Result<bool, Store::Failure> {
    if workflow.state == WorkflowState::Draft {
        let mut draft = workflow.draft.clone().unwrap_or(WorkflowDraft {
            tasks: Vec::new(),
            links: Vec::new(),
        });
        for planned in &mut draft.tasks {
            planned.plan_approval.get_or_insert_with(|| legacy.clone());
        }
        if !store.write_adopted_draft(home_project_id, &workflow.id, &draft)? {
            return Ok(false);
        }
    } else if workflow.state != WorkflowState::Done {
        let WorkflowTasks { tasks, is_partial } =
            store.workflow_tasks(home_project_id, &workflow.id)?;
        if is_partial {
            return Ok(false);
        }
        for (project_id, task) in tasks {
            let is_settled = task.plan_approval.is_some()
                || task_place(&store.columns(&project_id), &task) == WorkflowTaskPlace::Done;
            if is_settled {
                continue;
            }
            if !store.has_database(&project_id)? {
                return Ok(false);
            }
            store.set_task_plan_approval(&project_id, &task.id, legacy)?;
        }
    }
    store.clear_legacy_plan_approval(home_project_id, &workflow.id)?;
    Ok(true)
}

/// Tells every workflow with a task on this board, planned or started, that its plan approval may be another
/// one now. A database that cannot be read is passed over.
pub fn notify_workflows_reading_board(host: &impl WorkflowNotices, board_project_id: &str) {
    let mut notified = HashSet::new();
    let mut notify = |home_project_id: &str, workflow_id: String| {
        if !notified.contains(&workflow_id) {
            host.notify_changed(home_project_id, &workflow_id);
            notified.insert(workflow_id);
        }
    };
    match host.memberships(board_project_id) {
        Ok(memberships) => {
            for membership in memberships {
                let home = membership.workflow_project_id;
                notify(
                    home.as_deref().unwrap_or(board_project_id),
                    membership.workflow_id,
                );
            }
        }
        Err(failure) => {
            tracing::warn!(
                "[plan-approval] Could not read the workflows with a task on a board: {failure}"
            );
        }
    }
    let project_ids = match host.project_ids() {
        Ok(project_ids) => project_ids,
        Err(failure) => {
            tracing::warn!(
                "[plan-approval] Could not list the projects for a board change: {failure}"
            );
            return;
        }
    };
    for project_id in project_ids {
        let workflows = match host.open_workflows(&project_id) {
            Ok(workflows) => workflows,
            Err(failure) => {
                let id = js::first_units(&project_id, 8);
                tracing::warn!(
                    "[plan-approval] Could not read the draft workflows of project {id}: {failure}"
                );
                continue;
            }
        };
        for workflow in workflows {
            let is_on_board = |planned: &WorkflowDraftTask| {
                planned.project_id.as_deref().unwrap_or(&project_id) == board_project_id
            };
            let draft = workflow
                .draft
                .filter(|_| workflow.state == WorkflowState::Draft);
            if draft.is_some_and(|draft| draft.tasks.iter().any(is_on_board)) {
                notify(&project_id, workflow.id);
            }
        }
    }
}
