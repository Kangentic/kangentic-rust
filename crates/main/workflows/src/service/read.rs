//! A workflow with its tasks, as an agent's tools show it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_launch::plan_approval::{
    TaskPlanRead, adopt_legacy_plan_approval, read_planned_task_plan, read_task_plan,
};
use kangentic_db_repositories::AutomationRunRepository;
use kangentic_shared_domain::workflows::{Route, plan_step_waits_for_person, route_columns};
use kangentic_shared_types::{
    BoardProfile, PlanApproval, Swimlane, SwimlaneRole, Task, TaskLink, Workflow, WorkflowDraft,
    WorkflowDraftTask, WorkflowState, WorkflowTaskPlace, WorkflowTaskRunSettings,
};

use crate::error::Result;
use crate::service::home::{given, is_archived};
use crate::service::lanes::{BoardNames, board_id_of};
use crate::service::view::{DefaultRouteGate, WorkflowTaskView, WorkflowView};
use crate::tasks::{LinkEndState, WorkflowTask, WorkflowTasksRead, hidden_boards_of};
use crate::turn::step_condition::has_role;
use crate::turn::wait::{BoardWaitReader, column_purpose, waits_on_route};
use crate::workflows::Workflows;

/// `stallReader`: why a task of a running workflow stopped. Reads each board once.
pub(crate) struct StallReader<'a> {
    workflows: &'a Workflows,
    is_running: bool,
    by_project: RefCell<HashMap<String, IndexMap<String, String>>>,
}

impl<'a> StallReader<'a> {
    pub(crate) fn new(workflows: &'a Workflows, workflow: &Workflow) -> Self {
        Self {
            workflows,
            is_running: workflow.state == WorkflowState::Running,
            by_project: RefCell::default(),
        }
    }

    pub(crate) fn read(&self, project_id: &str, task_id: &str) -> Option<String> {
        if !self.is_running {
            return None;
        }
        if let Some(stalls) = self.by_project.borrow().get(project_id) {
            return stalls.get(task_id).cloned();
        }
        let stalls = self.stalls_on(project_id).unwrap_or_else(|error| {
            self.workflows.report(&error, "stalls_read");
            IndexMap::new()
        });
        let stall = stalls.get(task_id).cloned();
        self.by_project
            .borrow_mut()
            .insert(project_id.to_owned(), stalls);
        stall
    }

    fn stalls_on(&self, project_id: &str) -> Result<IndexMap<String, String>> {
        let Some(database) = self.workflows.existing_database(project_id)? else {
            return Ok(IndexMap::new());
        };
        let runs = AutomationRunRepository::new(&database, &*self.workflows.app.stamps);
        Ok(runs.list_stalled_tasks()?)
    }
}

/// What every task of one reading shares.
struct Reading<'a> {
    workflows: &'a Workflows,
    home_project_id: &'a str,
    project_names: RefCell<HashMap<String, String>>,
    board_names: BoardNames<'a>,
    board_waits: BoardWaitReader<'a>,
}

/// The names of the columns a task waits in, by who asked for the wait.
struct WaitNames {
    wait: Vec<String>,
    board_wait: Vec<String>,
    plan_wait: Vec<String>,
}

impl Workflows {
    /// `readWorkflow`
    ///
    /// # Errors
    /// When there is no such workflow, or its project cannot be read. A link into a project whose database
    /// fails otherwise than `SQLite` does ends the whole reading too, as it does in the original.
    pub fn read_workflow(&self, home_project_id: &str, workflow_id: &str) -> Result<WorkflowView> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let workflow = adopt_legacy_plan_approval(self, home_project_id, workflow)?;
        let reading = Reading {
            workflows: self,
            home_project_id,
            project_names: RefCell::default(),
            board_names: BoardNames::new(self),
            board_waits: self.board_wait_reader(),
        };
        if workflow.state == WorkflowState::Draft {
            let none = WorkflowDraft {
                tasks: Vec::new(),
                links: Vec::new(),
            };
            let draft = workflow.draft.as_ref().unwrap_or(&none);
            let planned = draft.tasks.iter();
            let tasks = planned.map(|planned| reading.planned_task(&workflow, draft, planned));
            return Ok(WorkflowView {
                tasks: tasks.collect::<Result<_>>()?,
                home_project_id: home_project_id.to_owned(),
                hidden_boards: Vec::new(),
                workflow,
            });
        }
        let read = self.read_workflow_tasks(home_project_id, workflow_id)?;
        let present: HashSet<String> = read
            .tasks
            .iter()
            .map(|entry| entry.task.id.clone())
            .collect();
        let links = self
            .links_in(&*self.database(home_project_id)?)
            .list_for_workflow(workflow_id)?;
        let stalls = StallReader::new(self, &workflow);
        let mut tasks = Vec::new();
        for entry in &read.tasks {
            let mut view = reading.created_task(&workflow, entry, &stalls)?;
            for link in links
                .iter()
                .filter(|link| link.blocked_task_id == entry.task.id)
            {
                view.waits_for
                    .extend(reading.blocker(link, workflow_id, &read, &present)?);
            }
            tasks.push(view);
        }
        Ok(WorkflowView {
            home_project_id: home_project_id.to_owned(),
            hidden_boards: hidden_boards_of(&read.hidden_tasks),
            workflow,
            tasks,
        })
    }

    /// `projectNameOrId`
    pub(crate) fn project_name_or_id(&self, project_id: &str) -> Result<String> {
        let project = self.app.projects.get(project_id)?;
        Ok(project.map_or_else(|| project_id.to_owned(), |project| project.name))
    }

    /// `boardTask`: `None` for a task that cannot be read too.
    pub(crate) fn board_task(&self, project_id: &str, task_id: &str) -> Option<Task> {
        let read = || -> Result<Option<Task>> {
            match self.existing_database(project_id)? {
                Some(database) => Ok(self.tasks_in(&database).get_by_id(task_id)?),
                None => Ok(None),
            }
        };
        read().unwrap_or_else(|error| {
            self.report(&error, "take_in_read");
            None
        })
    }

    /// `boardProfilesOf`: none when they cannot be read, which the original does not report either.
    pub(crate) fn board_profiles_of(&self, project_id: &str) -> Vec<BoardProfile> {
        let Ok(Some(project)) = self.app.projects.get(project_id) else {
            return Vec::new();
        };
        if project.path.is_empty() {
            return Vec::new();
        }
        self.app
            .board_profiles
            .list(&project.path)
            .unwrap_or_default()
    }

    /// `profileNameOn`
    fn profile_name(&self, project_id: &str, profile_id: Option<&String>) -> Option<String> {
        let profile_id = given(profile_id)?;
        let mut profiles = self.board_profiles_of(project_id).into_iter();
        profiles
            .find(|profile| profile.id == profile_id)
            .map(|profile| profile.name)
    }
}

impl Reading<'_> {
    /// The name of a task's project. `None` for the workflow's own.
    fn other_project(&self, project_id: &str) -> Result<Option<String>> {
        if project_id == self.home_project_id {
            return Ok(None);
        }
        if let Some(name) = self.project_names.borrow().get(project_id) {
            return Ok(Some(name.clone()));
        }
        let name = self.workflows.project_name_or_id(project_id)?;
        self.project_names
            .borrow_mut()
            .insert(project_id.to_owned(), name.clone());
        Ok(Some(name))
    }

    fn planned_task(
        &self,
        workflow: &Workflow,
        draft: &WorkflowDraft,
        stored: &WorkflowDraftTask,
    ) -> Result<WorkflowTaskView> {
        let project_id = stored.project_id.as_deref().unwrap_or(self.home_project_id);
        let columns = self.workflows.columns_of_planned(project_id, stored.into());
        let (planned, _) = self
            .workflows
            .planned_on_its_board(project_id, stored, &columns);
        let planned = &*planned;
        let existing = given(planned.existing_task_id.as_ref());
        let taken_in = existing.and_then(|task_id| self.workflows.board_task(project_id, task_id));
        let taken_in_column = taken_in
            .as_ref()
            .and_then(|task| columns.iter().find(|column| column.id == task.swimlane_id));
        let column = match &taken_in {
            Some(task) => {
                let name = taken_in_column.map_or("its column", |column| &column.name);
                format!("{name} (#{}, taken in at Start)", task.display_id)
            }
            None if existing.is_some() => "an unknown column (taken in at Start)".to_owned(),
            None => "To Do (created at Start)".to_owned(),
        };
        let legacy = workflow.plan_approval.as_ref();
        let plan = read_planned_task_plan(
            self.workflows.plan_boards(project_id)?,
            self.home_project_id,
            &planned.into(),
            legacy,
            &columns,
        );
        let route: Route<'_> = planned.into();
        let route_names = route_columns(&columns, route);
        let waits = self.wait_names(
            project_id,
            &columns,
            route,
            &planned.wait_swimlane_ids,
            &plan,
        );
        let gates = default_route_gates(route, &route_names, &waits.board_wait, taken_in_column);
        let links = draft.links.iter();
        Ok(WorkflowTaskView {
            key: planned.key.clone(),
            task_id: planned.existing_task_id.clone(),
            display_id: taken_in.as_ref().map(|task| task.display_id),
            other_project: self.other_project(project_id)?,
            board_name: self.board_names.name(project_id, board_id_of(&columns)),
            title: planned.title.clone(),
            column,
            place: WorkflowTaskPlace::Planned,
            route: names(&route_names),
            wait: waits.wait,
            board_wait: waits.board_wait,
            plan_wait: waits.plan_wait,
            default_route_gates: Some(gates),
            waits_for: links
                .filter(|link| link.blocked == planned.key)
                .map(|link| link.blocker.clone())
                .collect(),
            run_settings: planned_run_settings(planned),
            profile_name: self
                .workflows
                .profile_name(project_id, planned.profile_id.as_ref()),
            stalled: None,
            plan_approval: plan.plan_approval,
            own_plan_approval: planned.plan_approval.as_ref().or(legacy).cloned(),
            project_id: project_id.to_owned(),
        })
    }

    /// A task on a board, without what it waits for.
    fn created_task(
        &self,
        workflow: &Workflow,
        entry: &WorkflowTask,
        stalls: &StallReader<'_>,
    ) -> Result<WorkflowTaskView> {
        let WorkflowTask { project_id, task } = entry;
        let columns = self.workflows.columns_of_task(project_id, task);
        let column = columns.iter().find(|column| column.id == task.swimlane_id);
        let is_in = |role| column.is_some_and(|column| has_role(column, role));
        let place = if is_archived(task) || is_in(SwimlaneRole::Done) {
            WorkflowTaskPlace::Done
        } else if is_in(SwimlaneRole::Todo) {
            WorkflowTaskPlace::Todo
        } else {
            WorkflowTaskPlace::Working
        };
        let legacy = workflow.plan_approval.as_ref();
        let boards = self.workflows.plan_boards(project_id)?;
        let plan = read_task_plan(boards, project_id, task, legacy, &columns);
        let route: Route<'_> = task.into();
        let waits = self.wait_names(project_id, &columns, route, &task.wait_swimlane_ids, &plan);
        let route_names = route_columns(&columns, route);
        let is_done = place == WorkflowTaskPlace::Done;
        let gates = if is_done {
            Vec::new()
        } else {
            default_route_gates(route, &route_names, &waits.board_wait, column)
        };
        Ok(WorkflowTaskView {
            key: format!("#{}", task.display_id),
            task_id: Some(task.id.clone()),
            display_id: Some(task.display_id),
            project_id: project_id.clone(),
            other_project: self.other_project(project_id)?,
            board_name: self.board_names.name(project_id, board_id_of(&columns)),
            title: task.title.clone(),
            column: column
                .map_or("an unknown column", |column| &column.name)
                .to_owned(),
            place,
            route: names(&route_names),
            wait: waits.wait,
            board_wait: waits.board_wait,
            plan_wait: waits.plan_wait,
            default_route_gates: Some(gates),
            waits_for: Vec::new(),
            run_settings: run_settings(task),
            profile_name: self
                .workflows
                .profile_name(project_id, task.profile_id.as_ref()),
            stalled: if is_done {
                None
            } else {
                stalls.read(project_id, &task.id)
            },
            plan_approval: plan.plan_approval,
            own_plan_approval: task.plan_approval.as_ref().or(legacy).cloned(),
        })
    }

    /// How a text names the task that a link waits for. `None` for one that is gone.
    fn blocker(
        &self,
        link: &TaskLink,
        workflow_id: &str,
        read: &WorkflowTasksRead,
        present: &HashSet<String>,
    ) -> Result<Option<String>> {
        let blocker = read
            .tasks
            .iter()
            .find(|entry| entry.task.id == link.blocker_task_id);
        if let Some(WorkflowTask { project_id, task }) = blocker {
            return Ok(Some(match self.other_project(project_id)? {
                Some(project) => format!("#{} on \"{project}\"", task.display_id),
                None => format!("#{}", task.display_id),
            }));
        }
        let project_id = &link.blocker_project_id;
        let end = self.workflows.link_end_state(
            project_id,
            &link.blocker_task_id,
            workflow_id,
            present,
            &read.unread_project_ids,
        )?;
        if end == LinkEndState::Gone {
            return Ok(None);
        }
        let mut hidden = read.hidden_tasks.iter();
        let hidden = hidden.find(|task| task.project_id == *project_id);
        let project = self.other_project(project_id)?;
        let project = project
            .as_deref()
            .or(hidden.map(|task| task.project_name.as_str()))
            .unwrap_or("this board");
        Ok(Some(format!(
            "a task on \"{project}\" that could not be read"
        )))
    }

    /// `waitNamesOf`
    fn wait_names(
        &self,
        project_id: &str,
        columns: &[Swimlane],
        route: Route<'_>,
        wait_ids: &[String],
        plan: &TaskPlanRead,
    ) -> WaitNames {
        let on_route = route_columns(columns, route);
        let asked: IndexSet<String> = waits_on_route(columns, route, wait_ids)
            .into_iter()
            .collect();
        let board = self.board_waits.read(project_id, columns, Some(route));
        // A value of a newer version is not "manual".
        let value = plan
            .plan_approval
            .as_ref()
            .map_or(PlanApproval::Manual, |plan| {
                plan.value.known().unwrap_or(PlanApproval::Automatic)
            });
        let named = |is_wanted: &dyn Fn(&str) -> bool| -> Vec<String> {
            let wanted = on_route.iter().filter(|column| is_wanted(&column.id));
            wanted.map(|column| column.name.clone()).collect()
        };
        WaitNames {
            wait: named(&|id| {
                asked.contains(id) && !board.contains(id) && !plan.plan_steps.contains_key(id)
            }),
            board_wait: named(&|id| board.contains(id)),
            plan_wait: named(&|id| {
                let step = plan.plan_steps.get(id);
                !board.contains(id)
                    && step.is_some_and(|step| plan_step_waits_for_person(step, value))
            }),
        }
    }
}

fn names(columns: &[&Swimlane]) -> Vec<String> {
    columns.iter().map(|column| column.name.clone()).collect()
}

/// `defaultRouteGatesOf`: the columns ahead where only a person moves the card on, when nobody chose the route.
pub(crate) fn default_route_gates(
    route: Route<'_>,
    route_columns: &[&Swimlane],
    board_wait: &[String],
    current: Option<&Swimlane>,
) -> Vec<DefaultRouteGate> {
    if route.start.is_some() || !route.skipped.is_empty() {
        return Vec::new();
    }
    if current.is_some_and(|column| has_role(column, SwimlaneRole::Done)) {
        return Vec::new();
    }
    let is_ahead = |column: &Swimlane| {
        current.is_none_or(|current| {
            has_role(current, SwimlaneRole::Todo) || column.position.get() > current.position.get()
        })
    };
    let ahead = route_columns
        .iter()
        .filter(|column| is_ahead(column) && board_wait.contains(&column.name));
    ahead
        .filter_map(|column| {
            Some(DefaultRouteGate {
                column: column.name.clone(),
                purpose: column_purpose(column)?,
            })
        })
        .collect()
}

/// `runSettingsOf` for a task on a board.
pub(crate) fn run_settings(task: &Task) -> WorkflowTaskRunSettings {
    WorkflowTaskRunSettings {
        base_branch: task.base_branch.clone(),
        use_worktree: task.use_worktree,
        run_mode: task.run_mode.clone(),
        profile_id: task.profile_id.clone(),
        agent_override: task.agent_override.clone(),
        model_override: task.model_override.clone(),
        effort_override: task.effort_override.clone(),
        permission_mode: task.permission_mode.clone(),
    }
}

/// `runSettingsOf` for a planned one.
pub(crate) fn planned_run_settings(planned: &WorkflowDraftTask) -> WorkflowTaskRunSettings {
    WorkflowTaskRunSettings {
        base_branch: planned.base_branch.clone(),
        use_worktree: planned.use_worktree,
        run_mode: planned.run_mode.clone(),
        profile_id: planned.profile_id.clone(),
        agent_override: planned.agent_override.clone(),
        model_override: planned.model_override.clone(),
        effort_override: planned.effort_override.clone(),
        permission_mode: planned.permission_mode.clone(),
    }
}
