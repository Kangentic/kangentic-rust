//! Saves the plan of a workflow that has not started.

use std::collections::{HashMap, HashSet};

use kangentic_agent_launch::plan_approval::{
    PlannedTask, StoredApproval, adopt_legacy_plan_approval, read_planned_plan_step_ids,
    read_planned_task_plan_approval,
};
use kangentic_database::write_transaction;
use kangentic_db_repositories::WorkflowCreateInput;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{has_run_settings, normalize_task_plan_approval};
use kangentic_shared_types::{
    Number, OrUnknown, PermissionMode, PlanApproval, Swimlane, Task, TaskRunMode, Workflow,
    WorkflowDraft, WorkflowDraftLink, WorkflowDraftTask, WorkflowState,
};
use rusqlite::Connection;

use super::board::{
    TaskRoute, each_once, refuse_reversed_route, route_column_id, skipped_ids,
    started_route_refusal,
};
use super::lanes::{PlannedPlace, board_id_of};
use crate::error::{Result, WorkflowError};
use crate::turn::wait::{BoardWaitReader, Refusing, resolve_wait_names, split_plan_step_waits};
use crate::workflows::Workflows;

/// `workflow-limits.ts`
pub const MAX_WORKFLOW_TASKS: usize = 100;

/// A task of a plan, as an agent's tool or a screen sends it.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(
    test,
    derive(serde::Deserialize),
    serde(rename_all = "camelCase", default)
)]
pub struct PlannedTaskInput {
    pub key: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// The project it goes in, by id or name. `None` for the workflow's own.
    pub project: Option<String>,
    /// The id of the board of that project it goes on. `None` for the home board. With `existing_task` it has to be the
    /// board that task is on.
    pub board_id: Option<String>,
    /// The number or id of a task on a board that the plan takes in.
    pub existing_task: Option<String>,
    /// The names of columns, here and below.
    pub route_start: Option<String>,
    pub route_last: Option<String>,
    pub skip: Vec<String>,
    pub wait: Vec<String>,
    pub labels: Vec<String>,
    pub priority: Option<Number>,
    pub base_branch: Option<String>,
    pub use_worktree: Option<bool>,
    pub run_mode: Option<OrUnknown<TaskRunMode>>,
    /// By id or name.
    pub profile: Option<String>,
    pub agent_override: Option<String>,
    pub model_override: Option<String>,
    pub effort_override: Option<String>,
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
    pub plan_approval: Option<PlanApproval>,
}

/// One task of a plan waits for another, by their keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(
    test,
    derive(serde::Deserialize),
    serde(rename_all = "camelCase", default)
)]
pub struct PlanLinkInput {
    pub blocker: Option<String>,
    pub blocked: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(
    test,
    derive(serde::Deserialize),
    serde(rename_all = "camelCase", default)
)]
pub struct PlanInput {
    pub title: Option<String>,
    /// `None` when what was sent is not a list, here and below.
    pub tasks: Option<Vec<PlannedTaskInput>>,
    pub links: Option<Vec<PlanLinkInput>>,
    /// The revision the caller read.
    pub revision: Option<Number>,
}

/// Where a plan looks for a task to take in.
struct TakeIn<'a> {
    project_id: &'a str,
    database: &'a Connection,
    /// The board the plan names for it.
    board_id: Option<&'a str>,
}

/// What the tasks of one plan share while they are read.
struct PlanReading<'a> {
    workflows: &'a Workflows,
    home_project_id: &'a str,
    keys: HashSet<String>,
    taken_in: HashSet<String>,
    /// The keys that a link makes wait.
    waiting_keys: HashSet<&'a str>,
    board_waits: BoardWaitReader<'a>,
}

impl Workflows {
    /// `createWorkflow`
    ///
    /// # Errors
    /// When the project's database cannot be written, here and below.
    pub fn create_workflow(
        &self,
        home_project_id: &str,
        input: &WorkflowCreateInput,
    ) -> Result<Workflow> {
        let database = self.database(home_project_id)?;
        let created = self.workflows_in(&database).create(input)?;
        self.notify_changed(home_project_id, &created.id);
        Ok(created)
    }

    /// `savePlan`
    ///
    /// # Errors
    /// Why the plan is not valid, or when a database fails.
    pub fn save_plan(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        input: &PlanInput,
    ) -> Result<Workflow> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let workflow = adopt_legacy_plan_approval(self, home_project_id, workflow)?;
        let title = &workflow.title;
        if workflow.state != WorkflowState::Draft {
            return Err(WorkflowError::request(format!(
                "\"{title}\" has started, so its plan is its tasks now. Change it with \
                 kangentic_add_workflow_task, kangentic_link_workflow_tasks, kangentic_set_task_route or \
                 kangentic_remove_from_workflow."
            )));
        }
        if let Some(read) = input
            .revision
            .filter(|revision| *revision != workflow.revision)
        {
            return Err(WorkflowError::request(format!(
                "\"{title}\" changed since you read it (revision {}, you sent {read}). Read it again with \
                 kangentic_get_workflow and apply your change to what is there now.",
                workflow.revision
            )));
        }
        let draft = self.validate_plan(home_project_id, workflow.draft.as_ref(), input)?;
        let database = self.database(home_project_id)?;
        let workflows = self.workflows_in(&database);
        let saved =
            workflows.save_draft(workflow_id, &draft, input.title.as_deref(), input.revision)?;
        self.notify_changed(home_project_id, workflow_id);
        Ok(saved)
    }

    /// `createWorkflowWithPlan`
    ///
    /// # Errors
    /// See [`save_plan`](Self::save_plan).
    pub fn create_workflow_with_plan(
        &self,
        home_project_id: &str,
        brief: Option<&str>,
        input: &PlanInput,
    ) -> Result<Workflow> {
        let draft = self.validate_plan(home_project_id, None, input)?;
        let database = self.database(home_project_id)?;
        let workflows = self.workflows_in(&database);
        let saved = write_transaction(&database, |_| -> Result<Workflow> {
            let created = workflows.create(&WorkflowCreateInput {
                title: input.title.clone(),
                brief: brief.map(str::to_owned),
                source_task_id: None,
            })?;
            Ok(workflows.save_draft(&created.id, &draft, input.title.as_deref(), None)?)
        })?;
        self.notify_changed(home_project_id, &saved.id);
        Ok(saved)
    }

    /// `validatePlan`
    fn validate_plan(
        &self,
        home_project_id: &str,
        previous: Option<&WorkflowDraft>,
        input: &PlanInput,
    ) -> Result<WorkflowDraft> {
        let Some(tasks) = &input.tasks else {
            return Err(WorkflowError::request("tasks must be a list."));
        };
        if tasks.len() > MAX_WORKFLOW_TASKS {
            return Err(WorkflowError::request(format!(
                "A workflow plans at most {MAX_WORKFLOW_TASKS} tasks; this one has {}.",
                tasks.len()
            )));
        }
        let links = input.links.iter().flatten();
        let mut reading = PlanReading {
            workflows: self,
            home_project_id,
            keys: HashSet::new(),
            taken_in: HashSet::new(),
            waiting_keys: links.filter_map(|link| link.blocked.as_deref()).collect(),
            board_waits: self.board_wait_reader(),
        };
        let mut planned = Vec::with_capacity(tasks.len());
        for (index, entry) in tasks.iter().enumerate() {
            planned.push(reading.task(index, entry)?);
        }
        let previous = previous.iter().flat_map(|draft| &draft.tasks);
        let previous: HashMap<&str, &WorkflowDraftTask> =
            previous.map(|task| (task.key.as_str(), task)).collect();
        for task in &mut planned {
            if let Some(before) = previous.get(task.key.as_str()) {
                task.canvas_x = before.canvas_x;
                task.canvas_y = before.canvas_y;
            }
        }
        let links = input.links.as_ref().ok_or_else(|| {
            WorkflowError::request("links must be a list (an empty one for none).")
        })?;
        Ok(WorkflowDraft {
            links: self.plan_links(&reading.keys, links)?,
            tasks: planned,
        })
    }

    fn plan_links(
        &self,
        keys: &HashSet<String>,
        links: &[PlanLinkInput],
    ) -> Result<Vec<WorkflowDraftLink>> {
        let mut planned: Vec<WorkflowDraftLink> = Vec::new();
        for link in links {
            let (Some(blocker), Some(blocked)) = (&link.blocker, &link.blocked) else {
                return Err(WorkflowError::request(
                    "Each link needs a blocker key and a blocked key.",
                ));
            };
            for key in [blocker, blocked] {
                if !keys.contains(key) {
                    return Err(WorkflowError::request(format!(
                        "A link names \"{key}\", which is not a task key in this plan."
                    )));
                }
            }
            if planned
                .iter()
                .any(|known| known.blocker == *blocker && known.blocked == *blocked)
            {
                continue;
            }
            let known: Vec<(&str, &str)> = planned
                .iter()
                .map(|known| (known.blocker.as_str(), known.blocked.as_str()))
                .collect();
            if self
                .app
                .engine_core
                .would_create_cycle(&known, blocker, blocked)
            {
                return Err(WorkflowError::request(format!(
                    "Linking \"{blocked}\" to wait for \"{blocker}\" closes a loop. A workflow's links cannot \
                     go in a circle."
                )));
            }
            planned.push(WorkflowDraftLink {
                blocker: blocker.clone(),
                blocked: blocked.clone(),
            });
        }
        Ok(planned)
    }

    /// `plannedPlanApproval`: what is stored for a task. A setting that says what its column says is stored as
    /// none.
    pub(crate) fn planned_plan_approval(
        &self,
        home_project_id: &str,
        planned: &PlannedTask<'_>,
        plan_approval: Option<StoredApproval>,
        columns: &[Swimlane],
    ) -> Result<Option<StoredApproval>> {
        let Some(plan_approval) = plan_approval else {
            return Ok(None);
        };
        let boards = self.plan_boards(planned.project_id.unwrap_or(home_project_id))?;
        let view = read_planned_task_plan_approval(boards, home_project_id, planned, None, columns);
        let Some(view) = view else {
            return Ok(Some(plan_approval));
        };
        Ok(match plan_approval.known() {
            Some(known) => {
                normalize_task_plan_approval(Some(known), &view.column_value).map(Into::into)
            }
            // A value of a newer version of the app stays as it is.
            None => Some(plan_approval).filter(|unknown| *unknown != view.column_value),
        })
    }
}

impl PlanReading<'_> {
    fn task(&mut self, index: usize, entry: &PlannedTaskInput) -> Result<WorkflowDraftTask> {
        let mut label = format!("Task {}", index + 1);
        if let Some(key) = &entry.key {
            label.push_str(&format!(" (\"{key}\")"));
        }
        let refused = |reason: String| WorkflowError::request(format!("{label}: {reason}"));
        let filled = |text: &Option<String>| {
            let text = js::trim(text.as_deref()?);
            (!text.is_empty()).then(|| text.to_owned())
        };
        let key = filled(&entry.key)
            .ok_or_else(|| WorkflowError::request(format!("{label} needs a key.")))?;
        if !self.keys.insert(key.clone()) {
            return Err(WorkflowError::request(format!(
                "Two tasks share the key \"{key}\". Keys must be unique."
            )));
        }
        let title = filled(&entry.title)
            .ok_or_else(|| WorkflowError::request(format!("{label} needs a title.")))?;
        let workflows = self.workflows;
        let home_project_id = self.home_project_id;
        let project_id = workflows.resolve_project_id(home_project_id, entry.project.as_deref())?;
        let database = workflows.board_database(&project_id)?;
        let prefix = format!("{label}: ");
        let board_id = entry.board_id.as_deref();
        let selector = entry
            .existing_task
            .as_deref()
            .filter(|task| !task.is_empty());
        let (existing, board_id, columns) = if let Some(selector) = selector {
            let on_board = TakeIn {
                project_id: &project_id,
                database: &database,
                board_id: board_id.filter(|board_id| !board_id.is_empty()),
            };
            let (existing, columns) = self.take_in(on_board, selector, &label)?;
            (Some(existing), None, columns)
        } else {
            let board_id = workflows.planned_board_id(&project_id, board_id, &prefix)?;
            let place = PlannedPlace {
                board_id: board_id.as_deref(),
                existing_task_id: None,
            };
            let columns = workflows.columns_of_planned(&project_id, place);
            (None, board_id, columns)
        };
        let columns = &columns;
        let route = TaskRoute {
            start: route_column_id(columns, entry.route_start.as_deref(), "routeStart", &label)?,
            last: route_column_id(columns, entry.route_last.as_deref(), "routeLast", &label)?,
            skipped: skipped_ids(columns, &entry.skip, &label)?,
        };
        refuse_reversed_route(columns, route.as_route(), &label)?;
        if let Some(existing) = &existing
            && !self.waiting_keys.contains(key.as_str())
            && let Some(refusal) = started_route_refusal(existing, columns, route.as_route())
        {
            return Err(refused(refusal));
        }
        let refusing = Refusing {
            label: &format!("\"{key}\""),
            prefix: &prefix,
        };
        let named_waits = resolve_wait_names(columns, route.as_route(), &entry.wait, refusing)?;
        let run_settings = workflows.planned_task_run_settings(&project_id, entry, &prefix)?;
        if existing.is_some() && has_run_settings(&run_settings) {
            return Err(refused(
                "a task taken in with existingTask keeps its own base branch, worktree and agent settings. \
                 Drop baseBranch, useWorktree, runMode, profile and the overrides from it."
                    .to_owned(),
            ));
        }
        let skipped = each_once(&route.skipped);
        let source = PlannedTask {
            key: &key,
            project_id: Some(project_id.as_str())
                .filter(|project_id| *project_id != home_project_id),
            route: route.as_route(),
            profile_id: run_settings.profile_id.as_deref(),
            agent_override: run_settings.agent_override.as_deref(),
            plan_approval: None,
        };
        let boards = workflows.plan_boards(&project_id)?;
        let plan_steps = read_planned_plan_step_ids(boards, home_project_id, &source, columns);
        let split = split_plan_step_waits(
            columns,
            named_waits,
            &plan_steps,
            entry.plan_approval,
            &prefix,
        )?;
        let waits =
            self.board_waits
                .asked_waits(&project_id, columns, route.as_route(), &split.waits);
        let plan_approval = split.plan_approval.map(Into::into);
        let plan_approval =
            workflows.planned_plan_approval(home_project_id, &source, plan_approval, columns)?;
        Ok(WorkflowDraftTask {
            project_id: source.project_id.map(str::to_owned),
            board_id,
            title,
            description: entry.description.clone().unwrap_or_default(),
            existing_task_id: existing.map(|task| task.id),
            route_start_swimlane_id: route.start.clone(),
            route_last_swimlane_id: route.last.clone(),
            skipped_swimlane_ids: skipped,
            wait_swimlane_ids: waits,
            labels: entry.labels.clone(),
            priority: entry.priority.unwrap_or_default(),
            canvas_x: None,
            canvas_y: None,
            plan_approval,
            base_branch: run_settings.base_branch,
            use_worktree: run_settings.use_worktree,
            run_mode: run_settings.run_mode,
            profile_id: run_settings.profile_id,
            agent_override: run_settings.agent_override,
            model_override: run_settings.model_override,
            effort_override: run_settings.effort_override,
            permission_mode: run_settings.permission_mode,
            key,
        })
    }

    /// A task on a board that the plan takes in, with the columns of its board.
    fn take_in(
        &mut self,
        on_board: TakeIn<'_>,
        selector: &str,
        label: &str,
    ) -> Result<(Task, Vec<Swimlane>)> {
        let TakeIn {
            project_id,
            database,
            board_id,
        } = on_board;
        let refused = |reason: String| WorkflowError::request(format!("{label}: {reason}"));
        let workflows = self.workflows;
        let tasks = workflows.tasks_in(database);
        let task = workflows.app.selectors.task(&tasks, selector)?;
        let task = task.ok_or_else(|| refused(format!("no task \"{selector}\" on that board.")))?;
        let place = PlannedPlace {
            board_id: None,
            existing_task_id: Some(&task.id),
        };
        let columns = workflows.columns_of_planned(project_id, place);
        if board_id.is_some() && board_id_of(&columns) != board_id {
            return Err(refused(format!(
                "#{} is on another board, and a task taken in stays where it is. Leave `board` out.",
                task.display_id
            )));
        }
        if let Some(refusal) = workflows.join_refusal(&task, &columns, project_id) {
            return Err(refused(refusal));
        }
        if !self.taken_in.insert(task.id.clone()) {
            return Err(refused(format!(
                "#{} is in the plan twice.",
                task.display_id
            )));
        }
        Ok((task, columns))
    }
}
