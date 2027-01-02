//! Changes a workflow that has started: its links, the routes of its tasks, and new tasks.

use indexmap::IndexMap;
use kangentic_agent_launch::plan_approval::{
    PlannedTask, StoredApproval, read_planned_plan_step_ids, read_task_plan_approval,
    read_task_plan_step_ids,
};
use kangentic_database::write_transaction;
use kangentic_db_repositories::TaskLinkInput;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{refusals, route_columns, todo_column};
use kangentic_shared_types::{
    PlanApproval, Swimlane, Task, TaskLink, TaskWorkflowMembership, Workflow, WorkflowTaskPlace,
    WorkflowTaskRunSettings,
};

use super::board::{
    Board, ResolvedTask, TaskRoute, each_once, refuse_reversed_route, route_column_id, skipped_ids,
};
use super::lanes::{PlannedPlace, only_board_of};
use super::plan::PlannedTaskInput;
use super::run_settings::run_settings_create_input;
use crate::error::{Result, WorkflowError};
use crate::service::requests::require_started;
use crate::turn::task_plan_approval::TaskOnBoard;
use crate::turn::wait::{
    Refusing, refuse_wait_ids, resolve_wait_names, split_plan_step_waits, waits_on_route,
};
use crate::workflows::Workflows;

/// Names a task by its number or id, on a board that `project` names. `None` for the workflow's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkEndSelector {
    pub task: String,
    pub project: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkedTasksInput {
    pub blocker: LinkEndSelector,
    pub blocked: LinkEndSelector,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinkedTasks {
    pub link: TaskLink,
    /// The tasks that were not in the workflow before.
    pub joined: Vec<Task>,
}

/// The change of a route, with the names of columns. An outer `None` leaves a part of it as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskRouteInput {
    pub task: LinkEndSelector,
    pub route_start: Option<Option<String>>,
    pub route_last: Option<Option<String>>,
    pub skip: Option<Vec<String>>,
    pub wait: Option<Vec<String>>,
}

/// A task for a workflow that runs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AddedTaskInput {
    pub task: PlannedTaskInput,
    pub waits_for: Vec<LinkEndSelector>,
    /// The settings a screen chose. `None` takes them from `task`.
    pub run_settings: Option<WorkflowTaskRunSettings>,
}

/// One end of a new link.
struct LinkEnd {
    on_board: ResolvedTask,
    /// It is not in the workflow yet.
    joins: bool,
}

/// What a new member of a workflow brings.
struct NewMember<'a> {
    key: &'a str,
    project_id: &'a str,
    route: TaskRoute,
    waits: Vec<String>,
    profile_id: Option<&'a str>,
    agent_override: Option<&'a str>,
    plan_approval: Option<StoredApproval>,
    columns: &'a [Swimlane],
}

fn no_such_task(selector: &str) -> WorkflowError {
    WorkflowError::request(format!("No task \"{selector}\" on that board."))
}

impl Workflows {
    /// `resolveWorkflowTask`
    pub(super) fn workflow_member(
        &self,
        home_project_id: &str,
        workflow: &Workflow,
        selector: &LinkEndSelector,
    ) -> Result<ResolvedTask> {
        let project_id = self.resolve_project_id(home_project_id, selector.project.as_deref())?;
        let Board { database, columns } = self.board(&project_id)?;
        let tasks = self.tasks_in(&database);
        let task = self.app.selectors.task(&tasks, &selector.task)?;
        let task = task.ok_or_else(|| no_such_task(&selector.task))?;
        if task.workflow_id.as_ref() != Some(&workflow.id) {
            return Err(WorkflowError::request(format!(
                "#{} is not in \"{}\".",
                task.display_id, workflow.title
            )));
        }
        Ok(ResolvedTask {
            project_id,
            columns: only_board_of(columns, &task.swimlane_id),
            task,
        })
    }

    /// `resolveLinkEnd`
    fn link_end(
        &self,
        home_project_id: &str,
        workflow: &Workflow,
        selector: &LinkEndSelector,
    ) -> Result<LinkEnd> {
        let project = selector
            .project
            .as_deref()
            .filter(|project| !project.is_empty());
        if project.is_none() {
            let mut members = self
                .workflow_tasks(home_project_id, &workflow.id)?
                .into_iter();
            if let Some(member) = members.find(|member| member.task.id == selector.task) {
                let columns = self.board(&member.project_id)?.columns;
                let columns = only_board_of(columns, &member.task.swimlane_id);
                return Ok(LinkEnd {
                    on_board: ResolvedTask {
                        project_id: member.project_id,
                        task: member.task,
                        columns,
                    },
                    joins: false,
                });
            }
        }
        let found = self.find_board_task(home_project_id, &selector.task, project)?;
        let on_board = found.ok_or_else(|| no_such_task(&selector.task))?;
        if on_board.task.workflow_id.as_ref() == Some(&workflow.id) {
            return Ok(LinkEnd {
                on_board,
                joins: false,
            });
        }
        match self.join_refusal(&on_board.task, &on_board.columns, &on_board.project_id) {
            Some(refusal) => Err(WorkflowError::request(refusal)),
            None => Ok(LinkEnd {
                on_board,
                joins: true,
            }),
        }
    }

    /// `findBoardTask`: on the workflow's own board first, then by id on every other one.
    fn find_board_task(
        &self,
        home_project_id: &str,
        selector: &str,
        project: Option<&str>,
    ) -> Result<Option<ResolvedTask>> {
        let project_id = self.resolve_project_id(home_project_id, project)?;
        let Board { database, columns } = self.board(&project_id)?;
        if let Some(task) = self
            .app
            .selectors
            .task(&self.tasks_in(&database), selector)?
        {
            return Ok(Some(ResolvedTask {
                project_id,
                columns: only_board_of(columns, &task.swimlane_id),
                task,
            }));
        }
        if project.is_some() {
            return Ok(None);
        }
        for candidate in self.app.projects.list()? {
            if candidate.id == home_project_id {
                continue;
            }
            if let Some(task) = self.board_task(&candidate.id, js::trim(selector)) {
                return Ok(Some(ResolvedTask {
                    columns: self.columns_of_task(&candidate.id, &task),
                    project_id: candidate.id,
                    task,
                }));
            }
        }
        Ok(None)
    }

    /// `takeIntoWorkflow`
    fn take_into_workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        end: &ResolvedTask,
    ) -> Result<()> {
        let member = NewMember {
            key: &end.label(),
            project_id: &end.project_id,
            route: TaskRoute::default(),
            waits: Vec::new(),
            profile_id: end.task.profile_id.as_deref(),
            agent_override: end.task.agent_override.as_deref(),
            plan_approval: end.task.plan_approval.clone(),
            columns: &end.columns,
        };
        let membership = self.membership(home_project_id, workflow_id, member)?;
        let database = self.database(&end.project_id)?;
        self.tasks_in(&database)
            .set_workflow_membership(&end.task.id, Some(&membership))?;
        self.announce_board_change(&end.project_id);
        Ok(())
    }

    /// `workflowMembership`
    fn membership(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        member: NewMember<'_>,
    ) -> Result<TaskWorkflowMembership> {
        let planned = PlannedTask {
            key: member.key,
            project_id: Some(member.project_id).filter(|project_id| *project_id != home_project_id),
            route: member.route.as_route(),
            profile_id: member.profile_id,
            agent_override: member.agent_override,
            plan_approval: None,
        };
        let plan_approval = self.planned_plan_approval(
            home_project_id,
            &planned,
            member.plan_approval,
            member.columns,
        )?;
        Ok(TaskWorkflowMembership {
            workflow_id: workflow_id.to_owned(),
            workflow_project_id: home_project_id.to_owned(),
            route_start_swimlane_id: member.route.start,
            route_last_swimlane_id: member.route.last,
            skipped_swimlane_ids: member.route.skipped,
            wait_swimlane_ids: member.waits,
            canvas_x: None,
            canvas_y: None,
            plan_approval,
        })
    }

    /// `linkTasks`
    ///
    /// # Errors
    /// Why the tasks cannot be linked, or when a database fails, here and below.
    pub fn link_tasks(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        input: &LinkedTasksInput,
    ) -> Result<LinkedTasks> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        require_started(&workflow, "linking tasks")?;
        let blocker = self.link_end(home_project_id, &workflow, &input.blocker)?;
        let blocked = self.link_end(home_project_id, &workflow, &input.blocked)?;
        let refused = |refusal: String| Err(WorkflowError::request(refusal));
        if blocker.on_board.task.id == blocked.on_board.task.id {
            return refused(refusals::self_link().english());
        }
        if blocked.on_board.place() != WorkflowTaskPlace::Todo {
            return refused(refusals::cannot_wait(&blocked.on_board.label()).english());
        }
        if blocker.on_board.place() == WorkflowTaskPlace::Done {
            return refused(refusals::blocker_done(&blocker.on_board.label()).english());
        }
        let home = self.database(home_project_id)?;
        let links = self.links_in(&home);
        let known = links.list_for_workflow(workflow_id)?;
        let known: Vec<(&str, &str)> = known
            .iter()
            .map(|link| (link.blocker_task_id.as_str(), link.blocked_task_id.as_str()))
            .collect();
        let (blocker_id, blocked_id) = (&blocker.on_board.task.id, &blocked.on_board.task.id);
        if self
            .app
            .engine_core
            .would_create_cycle(&known, blocker_id, blocked_id)
        {
            return refused(refusals::closes_loop().english());
        }
        let joining = [&blocker, &blocked].into_iter().filter(|end| end.joins);
        let mut joined = Vec::new();
        for end in joining {
            self.take_into_workflow(home_project_id, workflow_id, &end.on_board)?;
            joined.push(end.on_board.task.clone());
        }
        let link = links.insert(link_input(
            workflow_id,
            &blocker.on_board,
            &blocked.on_board,
        ))?;
        self.workflows_in(&home).bump_revision(workflow_id)?;
        self.announce_board_change(&blocked.on_board.project_id);
        if !joined.is_empty() {
            self.wake_engine(None);
        }
        self.notify_changed(home_project_id, workflow_id);
        Ok(LinkedTasks { link, joined })
    }

    /// `unlinkTasks`: whether there was such a link.
    ///
    /// # Errors
    /// See [`link_tasks`](Self::link_tasks).
    pub fn unlink_tasks(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        input: &LinkedTasksInput,
    ) -> Result<bool> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        require_started(&workflow, "unlinking tasks")?;
        let blocker = self.workflow_member(home_project_id, &workflow, &input.blocker)?;
        let blocked = self.workflow_member(home_project_id, &workflow, &input.blocked)?;
        let home = self.database(home_project_id)?;
        let is_removed = self
            .links_in(&home)
            .delete(&blocker.task.id, &blocked.task.id)?;
        if is_removed {
            self.workflows_in(&home).bump_revision(workflow_id)?;
            self.announce_board_change(&blocked.project_id);
            self.wake_engine(None);
            self.notify_changed(home_project_id, workflow_id);
        }
        Ok(is_removed)
    }

    /// `setTaskRoute`: the task as it is afterwards.
    ///
    /// # Errors
    /// See [`link_tasks`](Self::link_tasks).
    pub fn set_task_route(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        input: &TaskRouteInput,
    ) -> Result<Task> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        require_started(&workflow, "setting a route")?;
        let resolved = self.workflow_member(home_project_id, &workflow, &input.task)?;
        let label = resolved.label();
        let columns = &resolved.columns;
        let current = TaskRoute::of(&resolved.task);
        let changed =
            |name: &Option<Option<String>>, field: &str, current: Option<String>| match name {
                Some(name) => route_column_id(columns, name.as_deref(), field, &label),
                None => Ok(current),
            };
        let next = TaskRoute {
            start: changed(&input.route_start, "routeStart", current.start)?,
            last: changed(&input.route_last, "routeLast", current.last)?,
            skipped: match &input.skip {
                Some(names) => each_once(&skipped_ids(columns, names, &label)?),
                None => current.skipped,
            },
        };
        let Some(names) = &input.wait else {
            return self.apply_route(home_project_id, workflow_id, &resolved, &next, None);
        };
        let refusing = Refusing {
            label: &label,
            prefix: "",
        };
        let waits = resolve_wait_names(columns, next.as_route(), names, refusing)?;
        self.apply_started_waits(home_project_id, &workflow, &resolved, &next, waits)
    }

    /// `applyStartedWaits`: a wait in a plan column sets the task's plan approval to manual.
    fn apply_started_waits(
        &self,
        home_project_id: &str,
        workflow: &Workflow,
        resolved: &ResolvedTask,
        route: &TaskRoute,
        wait_ids: Vec<String>,
    ) -> Result<Task> {
        let label = resolved.label();
        let project_id = &resolved.project_id;
        let columns = &resolved.columns;
        let mut routed = resolved.task.clone();
        routed.route_start_swimlane_id.clone_from(&route.start);
        routed.route_last_swimlane_id.clone_from(&route.last);
        routed.skipped_swimlane_ids.clone_from(&route.skipped);
        let boards = self.plan_boards(project_id)?;
        let plan_steps = read_task_plan_step_ids(boards, project_id, &routed, columns);
        let split = split_plan_step_waits(columns, wait_ids, &plan_steps, None, "")?;
        let mut becomes_manual = false;
        if split.names_plan_step {
            let legacy = workflow.plan_approval.as_ref();
            let boards = self.plan_boards(project_id)?;
            let view = read_task_plan_approval(boards, project_id, &resolved.task, legacy, columns);
            if !view
                .as_ref()
                .is_some_and(|view| view.value == PlanApproval::Manual)
            {
                if resolved.place() == WorkflowTaskPlace::Done {
                    return Err(WorkflowError::request(
                        refusals::plan_done(&label).english(),
                    ));
                }
                if let Some(view) = view.filter(|view| view.passed) {
                    let refusal = refusals::plan_passed(&label, &view.column.name);
                    return Err(WorkflowError::request(refusal.english()));
                }
                becomes_manual = true;
            }
        }
        let task = self.apply_route(
            home_project_id,
            &workflow.id,
            resolved,
            route,
            Some(&split.waits),
        )?;
        if !becomes_manual {
            return Ok(task);
        }
        let on_board = TaskOnBoard {
            project_id,
            task_id: &task.id,
        };
        self.set_task_plan_approval(
            home_project_id,
            &workflow.id,
            on_board,
            Some(PlanApproval::Manual),
        )
    }

    /// `setTaskWaitsByIds`: the columns the task waits for the user in, by their ids.
    ///
    /// # Errors
    /// See [`link_tasks`](Self::link_tasks).
    pub fn set_task_waits_by_ids(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        on_board: TaskOnBoard<'_>,
        waits: &[String],
    ) -> Result<Task> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        require_started(&workflow, "setting where a task waits")?;
        let resolved = self.workflow_member(home_project_id, &workflow, &on_board.into())?;
        let waits = each_once(waits);
        let refusing = Refusing {
            label: &resolved.label(),
            prefix: "",
        };
        refuse_wait_ids(&resolved.columns, (&resolved.task).into(), &waits, refusing)?;
        let route = TaskRoute::of(&resolved.task);
        self.apply_started_waits(home_project_id, &workflow, &resolved, &route, waits)
    }

    /// `setTaskRouteByIds`
    ///
    /// # Errors
    /// See [`link_tasks`](Self::link_tasks).
    pub fn set_task_route_by_ids(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        on_board: TaskOnBoard<'_>,
        route: &TaskRoute,
    ) -> Result<Task> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        require_started(&workflow, "setting a route")?;
        let resolved = self.workflow_member(home_project_id, &workflow, &on_board.into())?;
        self.apply_route(home_project_id, workflow_id, &resolved, route, None)
    }

    /// `applyTaskRoute`. `next_waits` is `None` when the task waits where it did.
    fn apply_route(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        resolved: &ResolvedTask,
        next: &TaskRoute,
        next_waits: Option<&[String]>,
    ) -> Result<Task> {
        let label = resolved.label();
        let ResolvedTask {
            project_id,
            task,
            columns,
        } = resolved;
        let place = resolved.place();
        if place == WorkflowTaskPlace::Done {
            return Err(WorkflowError::request(
                refusals::done_stays(&label).english(),
            ));
        }
        refuse_reversed_route(columns, next.as_route(), &label)?;
        let board_waits = self.board_wait_reader();
        let waits = next_waits.unwrap_or(&task.wait_swimlane_ids);
        let waits = waits_on_route(columns, next.as_route(), waits);
        let waits = board_waits.asked_waits(project_id, columns, next.as_route(), &waits);
        if place == WorkflowTaskPlace::Working {
            let kept = &task.wait_swimlane_ids;
            let kept = board_waits.asked_waits(project_id, columns, task.into(), kept);
            refuse_reached_change(resolved, next, &waits, &kept)?;
        }
        let database = self.database(project_id)?;
        let tasks = self.tasks_in(&database);
        write_transaction(&database, |_| -> Result<()> {
            tasks.set_route(
                &task.id,
                next.start.as_deref(),
                next.last.as_deref(),
                &next.skipped,
            )?;
            Ok(tasks.set_waits(&task.id, &waits)?)
        })?;
        self.workflows_in(&*self.database(home_project_id)?)
            .bump_revision(workflow_id)?;
        self.announce_board_change(project_id);
        self.wake_engine(None);
        self.notify_changed(home_project_id, workflow_id);
        tasks
            .get_by_id(&task.id)?
            .ok_or_else(|| no_such_task(&label))
    }

    /// `addWorkflowTask`
    ///
    /// # Errors
    /// See [`link_tasks`](Self::link_tasks).
    pub fn add_workflow_task(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        input: AddedTaskInput,
    ) -> Result<Task> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        require_started(&workflow, "adding a task")?;
        let AddedTaskInput {
            task: entry,
            waits_for,
            run_settings,
        } = input;
        let title = entry.title.as_deref().map(js::trim);
        let title = title.filter(|title| !title.is_empty());
        let title = title.ok_or_else(|| WorkflowError::request("The task needs a title."))?;
        let project_id = self.resolve_project_id(home_project_id, entry.project.as_deref())?;
        let database = self.board_database(&project_id)?;
        let board_id = self.planned_board_id(&project_id, entry.board_id.as_deref(), "")?;
        let place = PlannedPlace {
            board_id: board_id.as_deref(),
            existing_task_id: None,
        };
        let columns = self.columns_of_planned(&project_id, place);
        let todo = todo_column(&columns)
            .ok_or_else(|| WorkflowError::request("That board has no To Do column."))?;
        let label = format!("\"{title}\"");
        let prefix = format!("{label}: ");
        let route = TaskRoute {
            start: route_column_id(&columns, entry.route_start.as_deref(), "routeStart", &label)?,
            last: route_column_id(&columns, entry.route_last.as_deref(), "routeLast", &label)?,
            skipped: skipped_ids(&columns, &entry.skip, &label)?,
        };
        refuse_reversed_route(&columns, route.as_route(), &label)?;
        let refusing = Refusing {
            label: &label,
            prefix: &prefix,
        };
        let named_waits = resolve_wait_names(&columns, route.as_route(), &entry.wait, refusing)?;
        let run_settings = match run_settings {
            Some(run_settings) => run_settings,
            None => self.planned_task_run_settings(&project_id, &entry, &prefix)?,
        };
        let planned = PlannedTask {
            key: &label,
            project_id: Some(project_id.as_str())
                .filter(|project_id| *project_id != home_project_id),
            route: route.as_route(),
            profile_id: run_settings.profile_id.as_deref(),
            agent_override: run_settings.agent_override.as_deref(),
            plan_approval: None,
        };
        let boards = self.plan_boards(&project_id)?;
        let plan_steps = read_planned_plan_step_ids(boards, home_project_id, &planned, &columns);
        let split = split_plan_step_waits(
            &columns,
            named_waits,
            &plan_steps,
            entry.plan_approval,
            &prefix,
        )?;
        let waits = self.board_wait_reader().asked_waits(
            &project_id,
            &columns,
            route.as_route(),
            &split.waits,
        );
        let member = NewMember {
            key: &label,
            project_id: &project_id,
            route,
            waits,
            profile_id: run_settings.profile_id.as_deref(),
            agent_override: run_settings.agent_override.as_deref(),
            plan_approval: split.plan_approval.map(Into::into),
            columns: &columns,
        };
        let membership = self.membership(home_project_id, workflow_id, member)?;
        let mut blockers: IndexMap<String, LinkEnd> = IndexMap::new();
        for selector in &waits_for {
            let blocker = self.link_end(home_project_id, &workflow, selector)?;
            let id = blocker.on_board.task.id.clone();
            blockers.entry(id).or_insert(blocker);
        }
        for blocker in blockers.values().filter(|blocker| blocker.joins) {
            self.take_into_workflow(home_project_id, workflow_id, &blocker.on_board)?;
        }
        let description = entry.description.clone().unwrap_or_default();
        let mut create =
            run_settings_create_input(run_settings, title.to_owned(), description, todo.id.clone());
        create.labels = Some(entry.labels.clone());
        create.priority = Some(entry.priority.unwrap_or_default());
        create.workflow = Some(membership);
        // The repository makes a task in a transaction of its own, as the original does around it.
        let task = self.tasks_in(&database).create(create)?;
        let created = ResolvedTask {
            project_id,
            task,
            columns,
        };
        let home = self.database(home_project_id)?;
        for blocker in blockers.values() {
            if blocker.on_board.place() != WorkflowTaskPlace::Done {
                let link = link_input(workflow_id, &blocker.on_board, &created);
                self.links_in(&home).insert(link)?;
            }
        }
        self.workflows_in(&home).bump_revision(workflow_id)?;
        self.announce_board_change(&created.project_id);
        self.wake_engine(None);
        self.notify_changed(home_project_id, workflow_id);
        Ok(created.task)
    }
}

impl From<TaskOnBoard<'_>> for LinkEndSelector {
    fn from(on_board: TaskOnBoard<'_>) -> Self {
        Self {
            task: on_board.task_id.to_owned(),
            project: Some(on_board.project_id.to_owned()),
        }
    }
}

fn link_input(workflow_id: &str, blocker: &ResolvedTask, blocked: &ResolvedTask) -> TaskLinkInput {
    TaskLinkInput {
        workflow_id: workflow_id.to_owned(),
        blocker_project_id: blocker.project_id.clone(),
        blocker_task_id: blocker.task.id.clone(),
        blocked_project_id: blocked.project_id.clone(),
        blocked_task_id: blocked.task.id.clone(),
    }
}

/// Refuses a change to the part of a route that a task in progress has reached.
fn refuse_reached_change(
    resolved: &ResolvedTask,
    next: &TaskRoute,
    waits: &[String],
    kept_waits: &[String],
) -> Result<()> {
    let label = resolved.label();
    let columns = &resolved.columns;
    let current = columns
        .iter()
        .find(|column| column.id == resolved.task.swimlane_id);
    let is_reached = |column: &Swimlane| {
        current.is_some_and(|current| column.position.get() <= current.position.get())
    };
    let reached_steps = |route| -> Vec<&str> {
        let steps = route_columns(columns, route).into_iter();
        let reached = steps.filter(|column| is_reached(column));
        reached.map(|column| column.id.as_str()).collect()
    };
    let reached_waits = |ids: &[String]| -> Vec<&str> {
        let reached = columns
            .iter()
            .filter(|column| is_reached(column) && ids.contains(&column.id));
        reached.map(|column| column.id.as_str()).collect()
    };
    if reached_steps((&resolved.task).into()) != reached_steps(next.as_route())
        || reached_waits(waits) != reached_waits(kept_waits)
    {
        let name = current.map_or("its column", |column| &column.name);
        return Err(WorkflowError::request(
            refusals::step_reached(&label, name).english(),
        ));
    }
    let last = next.last.as_deref().filter(|last| !last.is_empty());
    let last = last.and_then(|last| columns.iter().find(|column| column.id == last));
    if let (Some(current), Some(last)) = (current, last)
        && !route_columns(columns, next.as_route()).is_empty()
        && last.position.get() < current.position.get()
    {
        return Err(WorkflowError::request(format!(
            "{label} is already past {}. Its route can only end at or after {}.",
            last.name, current.name
        )));
    }
    Ok(())
}
