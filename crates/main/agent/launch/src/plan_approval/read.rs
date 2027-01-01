//! Reads from the board what the plan hook of a session answers.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use kangentic_shared_content::automations::manifest::can_task_run_automations;
use kangentic_shared_domain::project_boards::board_of_column;
use kangentic_shared_types::{PermissionMode, PlanApproval, Swimlane, Task, Workflow};

use super::workflow::{
    PlanBoards, WorkflowStore, adopt_legacy_plan_approval, read_task_plan_approval,
};
use super::{
    DecisionColumn, PlanApprovalDecision, PlanApprovalDecisionInput, ResolveEffectiveMode,
    StoredMode, resolve_plan_approval_decision,
};

/// What a decision reads, beyond the boards and the workflows on them.
pub trait DecisionHost: PlanBoards + WorkflowStore {
    /// # Errors
    /// When the database of the project cannot be read.
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, Self::Failure>;

    /// The columns of all the project's boards.
    ///
    /// # Errors
    /// When the database of the project cannot be read.
    fn project_columns(&self, project_id: &str) -> Result<Vec<Swimlane>, Self::Failure>;

    /// `workflowOfTask`
    ///
    /// # Errors
    /// When the database the workflow lives in cannot be read.
    fn workflow_of_task(
        &self,
        task: &Task,
        project_id: &str,
    ) -> Result<Option<Workflow>, Self::Failure>;

    /// `readBoardWaits`: the columns of the task's route that only a person moves a card out of.
    ///
    /// # Errors
    /// When the database of the project cannot be read.
    fn board_waits(
        &self,
        project_id: &str,
        columns: &[Swimlane],
        task: &Task,
    ) -> Result<HashSet<String>, Self::Failure>;

    /// `planExitTargetFor`, from the column the task is in.
    fn plan_exit_target(
        &self,
        task: &Task,
        project_columns: &[Swimlane],
        project_path: Option<&str>,
    ) -> Option<Swimlane>;

    /// The permission mode of the settings that hold for this project.
    fn global_permission_mode(&self, project_path: Option<&str>) -> StoredMode;

    /// `resolveEffectivePermissionMode`
    fn effective_mode(&self) -> ResolveEffectiveMode;
}

struct ProjectBoards {
    project_path: Option<String>,
    /// Those of every board, because one pass asks for tasks of several.
    columns: Vec<Swimlane>,
}

/// What the sessions of one pass share, so that each is read once.
#[derive(Default)]
pub struct DecisionReadCache {
    /// By project path, empty for none.
    global_modes: HashMap<String, StoredMode>,
    projects: HashMap<String, Arc<ProjectBoards>>,
    legacy_adoptions_tried: HashSet<String>,
}

impl DecisionReadCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn project<Host: DecisionHost>(
        &mut self,
        host: &Host,
        project_id: &str,
    ) -> Result<Arc<ProjectBoards>, Host::Failure> {
        if let Some(project) = self.projects.get(project_id) {
            return Ok(Arc::clone(project));
        }
        let project = Arc::new(ProjectBoards {
            columns: host.project_columns(project_id)?,
            project_path: host.project(project_id).map(|project| project.path),
        });
        self.projects
            .insert(project_id.to_owned(), Arc::clone(&project));
        Ok(project)
    }
}

/// The session a decision is for.
#[derive(Debug, Clone, Copy)]
pub struct DecisionSession<'a> {
    pub project_id: &'a str,
    /// The task of the session itself. The task's row may not name the session yet.
    pub task_id: &'a str,
    pub agent_can_approve: bool,
    pub bypass_available: bool,
    /// For the question before a start: what the session has to be able to do once the user turns the task's
    /// automations on again.
    pub ignore_disabled_automations: bool,
}

/// The decision for one session, from the board as it is now. `None` when there is no task to decide for.
///
/// # Errors
/// When a database cannot be read.
pub fn read_plan_approval_decision<Host: DecisionHost>(
    host: &Host,
    session: &DecisionSession<'_>,
    cache: &mut DecisionReadCache,
) -> Result<Option<PlanApprovalDecision>, Host::Failure> {
    let project_id = session.project_id;
    let is_archived = |task: &Task| task.archived_at.as_ref().is_some_and(|at| !at.is_empty());
    let Some(task) = host
        .task(project_id, session.task_id)?
        .filter(|task| !is_archived(task))
    else {
        return Ok(None);
    };
    let project = cache.project(host, project_id)?;
    let project_path = project.project_path.as_deref();
    let columns = &*board_of_column(&project.columns, Some(&task.swimlane_id));
    let Some(raw_column) = columns.iter().find(|column| column.id == task.swimlane_id) else {
        return Ok(None);
    };
    let profile = host.task_profile(&task.id, task.profile_id.as_deref(), project_path);
    let column = host.with_profile(raw_column, profile.as_ref(), columns);

    let mut workflow_task_value = None;
    if let Some(workflow) = host.workflow_of_task(&task, project_id)? {
        // Read before the adoption, because this task was read before it got its copy.
        let legacy = workflow.plan_approval.clone();
        if cache.legacy_adoptions_tried.insert(workflow.id.clone()) {
            let home = task.workflow_project_id.as_deref().unwrap_or(project_id);
            adopt_legacy_plan_approval(host, home, workflow)?;
        }
        let approval = read_task_plan_approval(host, project_id, &task, legacy.as_ref(), columns);
        workflow_task_value = approval.map(|approval| approval.value);
        let would_approve = workflow_task_value
            .as_ref()
            .is_some_and(|value| *value == PlanApproval::Automatic);
        let plans = column
            .permission_mode
            .as_ref()
            .is_some_and(|mode| *mode == PermissionMode::Plan);
        // Only a person moves a card out of such a column, and an approved plan would.
        if would_approve
            && plans
            && host
                .board_waits(project_id, columns, &task)?
                .contains(&column.id)
        {
            workflow_task_value = Some(PlanApproval::Manual.into());
        }
    }

    let target = host
        .plan_exit_target(&task, &project.columns, project_path)
        .map(|target| host.with_profile(&target, profile.as_ref(), columns));
    let global_permission_mode = cache
        .global_modes
        .entry(project_path.unwrap_or_default().to_owned())
        .or_insert_with(|| host.global_permission_mode(project_path))
        .clone();
    let automations_disabled = !session.ignore_disabled_automations
        && can_task_run_automations(task.automations_disabled).is_err();
    let input = PlanApprovalDecisionInput {
        agent_can_approve: session.agent_can_approve,
        automations_disabled,
        bypass_available: session.bypass_available,
        column_plan_approval: column.plan_approval.clone(),
        column: decision_column(column),
        workflow_task_value,
        target: target.map(decision_column),
        task_permission_mode: task.permission_mode,
        global_permission_mode,
    };
    Ok(Some(resolve_plan_approval_decision(
        &input,
        host.effective_mode(),
    )))
}

fn decision_column(column: Swimlane) -> DecisionColumn {
    DecisionColumn {
        name: column.name,
        permission_mode: column.permission_mode,
    }
}
