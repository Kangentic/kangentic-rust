//! What the screens show of a workflow: the first half of `workflow-view-service.ts`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_agent_launch::plan_approval::{
    TaskPlanRead, adopt_legacy_plan_approval, read_planned_task_plan, read_task_plan,
};
use kangentic_db_repositories::TaskMoveRepository;
use kangentic_shared_domain::workflows::{
    Route, RouteStepWaits, UNNAMED_BLOCKER_LABEL, board_ends, planned_route_steps, route_steps,
    task_place,
};
use kangentic_shared_types::{
    Number, Swimlane, TaskLink, Workflow, WorkflowBoardEnds, WorkflowBoardTask, WorkflowDetail,
    WorkflowDraft, WorkflowDraftTask, WorkflowListEntry, WorkflowRouteStep, WorkflowStalledTask,
    WorkflowState, WorkflowStepWaitValue, WorkflowSummary, WorkflowSupersession, WorkflowTaskPlace,
    WorkflowViewLink, WorkflowViewTask,
};

use super::lanes::{BoardNames, PlannedPlace, board_id_of};
use super::read::StallReader;
use crate::error::Result;
use crate::tasks::{LinkEndState, WorkflowTask, WorkflowTasksRead, hidden_boards_of};
use crate::turn::wait::BoardWaitReader;
use crate::workflows::Workflows;

/// The projects and boards of one workflow as its view shows them.
struct Boards<'a> {
    workflows: &'a Workflows,
    project_names: IndexMap<String, String>,
    /// By board, here and below.
    names: IndexMap<String, String>,
    ends: IndexMap<String, WorkflowBoardEnds>,
    name_of: BoardNames<'a>,
    waits: BoardWaitReader<'a>,
}

impl Boards<'_> {
    fn note_project(&mut self, project_id: &str) -> Result<()> {
        if !self.project_names.contains_key(project_id) {
            let name = self.workflows.shown_project_name(project_id)?;
            self.project_names.insert(project_id.to_owned(), name);
        }
        Ok(())
    }

    /// Notes the board that these columns are on. Answers its id, or `None` without columns.
    fn note_board(&mut self, project_id: &str, columns: &[Swimlane]) -> Option<String> {
        let board_id = board_id_of(columns)?;
        if !self.ends.contains_key(board_id) {
            self.ends.insert(board_id.to_owned(), board_ends(columns));
            if let Some(name) = self.name_of.name(project_id, Some(board_id)) {
                self.names.insert(board_id.to_owned(), name);
            }
        }
        Some(board_id.to_owned())
    }

    fn waits(&self, project_id: &str, columns: &[Swimlane], route: Route<'_>) -> HashSet<String> {
        self.waits
            .read(project_id, columns, Some(route))
            .into_iter()
            .collect()
    }

    /// `plannedSteps`
    fn planned_steps(
        &self,
        project_id: &str,
        columns: &[Swimlane],
        planned: &WorkflowDraftTask,
    ) -> Vec<WorkflowRouteStep> {
        let board = self.waits(project_id, columns, planned.into());
        let waits = RouteStepWaits {
            asked: &planned.wait_swimlane_ids,
            board: &board,
        };
        planned_route_steps(columns, planned.into(), Some(waits))
    }
}

/// `withPlanSteps`: a plan column says who approves the plan, and not that somebody asked for a wait.
fn with_plan_steps(
    mut steps: Vec<WorkflowRouteStep>,
    plan: &TaskPlanRead,
) -> Vec<WorkflowRouteStep> {
    for step in &mut steps {
        let plan = plan.plan_steps.get(&step.swimlane_id).cloned();
        if plan.is_some() && step.wait == Some(WorkflowStepWaitValue::Asked) {
            step.wait = None;
        }
        step.plan = Some(plan);
    }
    steps
}

/// `spannedProjects`: the workflow's own first, and each once.
fn spanned_projects<'a>(
    home_project_id: &str,
    task_project_ids: impl Iterator<Item = &'a str>,
) -> Vec<String> {
    let mut project_ids = vec![home_project_id.to_owned()];
    for project_id in task_project_ids {
        if !project_ids.iter().any(|known| known == project_id) {
            project_ids.push(project_id.to_owned());
        }
    }
    project_ids
}

/// What a summary counts and lists of a workflow that has started.
#[derive(Default)]
struct Tally {
    done: usize,
    in_progress: usize,
    queued: usize,
    blocked: usize,
    never_started: usize,
    board_tasks: IndexMap<String, WorkflowBoardTask>,
    stalled_tasks: Vec<WorkflowStalledTask>,
}

/// The tasks of a started workflow, with what the links between them need.
struct Members<'a> {
    workflow_id: &'a str,
    read: &'a WorkflowTasksRead,
    links: Vec<TaskLink>,
    present: HashSet<String>,
    places: HashMap<&'a str, WorkflowTaskPlace>,
    display_ids: HashMap<&'a str, Number>,
}

impl Workflows {
    /// `projectNameOf`
    fn shown_project_name(&self, project_id: &str) -> Result<String> {
        let project = self.app.projects.get(project_id)?;
        Ok(project.map_or_else(|| "Another project".to_owned(), |project| project.name))
    }

    /// `leftAtByColumn`: when the task last left each column. None when the moves cannot be read.
    fn left_at_by_column(&self, project_id: &str, task_id: &str) -> HashMap<String, String> {
        let read = || -> Result<_> {
            let database = self.database(project_id)?;
            Ok(TaskMoveRepository::new(&database).list_for_task(task_id)?)
        };
        let moves = read().unwrap_or_else(|error| {
            self.report(&error, "view_read");
            Vec::new()
        });
        let left = moves
            .into_iter()
            .filter_map(|task_move| Some((task_move.from_swimlane_id?, task_move.at)));
        left.filter(|(column_id, _)| !column_id.is_empty())
            .collect()
    }

    /// `readWorkflowDetail`
    ///
    /// # Errors
    /// When there is no such workflow, or its project cannot be read. As in
    /// [`read_workflow`](Self::read_workflow), so does a database it reaches that fails otherwise than `SQLite` does.
    pub fn read_workflow_detail(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<WorkflowDetail> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let workflow = adopt_legacy_plan_approval(self, home_project_id, workflow)?;
        let home = home_project_id.to_owned();
        let mut boards = Boards {
            workflows: self,
            project_names: IndexMap::new(),
            names: IndexMap::new(),
            ends: IndexMap::new(),
            name_of: BoardNames::new(self),
            waits: self.board_wait_reader(),
        };
        boards.note_project(home_project_id)?;
        let home_columns = self.columns_of_planned(home_project_id, PlannedPlace::default());
        let home_board_id = boards.note_board(home_project_id, &home_columns);
        let (tasks, links, started_waiters) = if workflow.state == WorkflowState::Draft {
            let none = WorkflowDraft {
                tasks: Vec::new(),
                links: Vec::new(),
            };
            let draft = workflow.draft.as_ref().unwrap_or(&none);
            let tasks = draft.tasks.iter();
            let tasks = tasks
                .map(|planned| self.planned_view(&workflow, home_project_id, planned, &mut boards));
            let tasks = tasks.collect::<Result<_>>()?;
            let links = draft.links.iter().map(|link| WorkflowViewLink {
                blocker_key: link.blocker.clone(),
                blocked_key: link.blocked.clone(),
            });
            (
                tasks,
                links.collect(),
                self.started_waiters(home_project_id, draft),
            )
        } else {
            let (tasks, links) = self.created_views(&workflow, home_project_id, &mut boards)?;
            (tasks, links, Vec::new())
        };
        Ok(WorkflowDetail {
            home_project_id: home,
            project_names: boards.project_names,
            board_names: boards.names,
            home_board_id,
            board_ends: boards.ends,
            workflow,
            tasks,
            links,
            started_waiters,
        })
    }

    fn planned_view(
        &self,
        workflow: &Workflow,
        home_project_id: &str,
        stored: &WorkflowDraftTask,
        boards: &mut Boards<'_>,
    ) -> Result<WorkflowViewTask> {
        let project_id = stored.project_id.as_deref().unwrap_or(home_project_id);
        boards.note_project(project_id)?;
        let columns = self.columns_of_planned(project_id, stored.into());
        let (planned, _) = self.planned_on_its_board(project_id, stored, &columns);
        let planned = &*planned;
        let legacy = workflow.plan_approval.as_ref();
        let on = self.plan_boards(project_id)?;
        let plan = read_planned_task_plan(on, home_project_id, &planned.into(), legacy, &columns);
        let steps = boards.planned_steps(project_id, &columns, planned);
        Ok(WorkflowViewTask {
            key: planned.key.clone(),
            project_id: project_id.to_owned(),
            board_id: boards.note_board(project_id, &columns),
            task: None,
            planned: Some(planned.clone()),
            title: planned.title.clone(),
            display_id: None,
            place: WorkflowTaskPlace::Planned,
            swimlane_id: None,
            steps: with_plan_steps(steps, &plan),
            canvas_x: planned.canvas_x,
            canvas_y: planned.canvas_y,
            unnamed_blocker_count: Number::ZERO,
            stall_reason: None,
            plan_approval: plan.plan_approval,
        })
    }

    /// The tasks of a workflow that has started, and the links between them.
    fn created_views(
        &self,
        workflow: &Workflow,
        home_project_id: &str,
        boards: &mut Boards<'_>,
    ) -> Result<(Vec<WorkflowViewTask>, Vec<WorkflowViewLink>)> {
        let read = self.read_workflow_tasks(home_project_id, &workflow.id)?;
        let present: HashSet<String> = read
            .tasks
            .iter()
            .map(|entry| entry.task.id.clone())
            .collect();
        let database = self.database(home_project_id)?;
        let links = self.links_in(&database).list_for_workflow(&workflow.id)?;
        let mut unnamed_blockers: HashMap<&str, usize> = HashMap::new();
        for link in &links {
            if present.contains(&link.blocker_task_id) || !present.contains(&link.blocked_task_id) {
                continue;
            }
            if self.is_blocker_held(link, &workflow.id, &present, &read)? {
                *unnamed_blockers.entry(&link.blocked_task_id).or_default() += 1;
            }
        }
        let stalls = StallReader::new(self, workflow);
        let mut tasks = Vec::with_capacity(read.tasks.len());
        for WorkflowTask { project_id, task } in &read.tasks {
            boards.note_project(project_id)?;
            let columns = self.columns_of_task(project_id, task);
            let place = task_place(&columns, task);
            let legacy = workflow.plan_approval.as_ref();
            let plan = read_task_plan(
                self.plan_boards(project_id)?,
                project_id,
                task,
                legacy,
                &columns,
            );
            let left_at = if place == WorkflowTaskPlace::Todo {
                HashMap::new()
            } else {
                self.left_at_by_column(project_id, &task.id)
            };
            let board = boards.waits(project_id, &columns, task.into());
            let waits = RouteStepWaits {
                asked: &task.wait_swimlane_ids,
                board: &board,
            };
            let steps = route_steps(&columns, task, &left_at, Some(waits));
            let unnamed = unnamed_blockers.get(task.id.as_str());
            tasks.push(WorkflowViewTask {
                key: task.id.clone(),
                project_id: project_id.clone(),
                board_id: boards.note_board(project_id, &columns),
                task: Some(task.clone()),
                planned: None,
                title: task.title.clone(),
                display_id: Some(task.display_id),
                place,
                swimlane_id: Some(task.swimlane_id.clone()),
                steps: with_plan_steps(steps, &plan),
                canvas_x: task.canvas_x,
                canvas_y: task.canvas_y,
                unnamed_blocker_count: Number::from(unnamed.copied().unwrap_or_default()),
                stall_reason: if place == WorkflowTaskPlace::Done {
                    None
                } else {
                    stalls.read(project_id, &task.id)
                },
                plan_approval: plan.plan_approval,
            });
        }
        let is_shown = |link: &&TaskLink| {
            present.contains(&link.blocker_task_id) && present.contains(&link.blocked_task_id)
        };
        let links = links.iter().filter(is_shown).map(|link| WorkflowViewLink {
            blocker_key: link.blocker_task_id.clone(),
            blocked_key: link.blocked_task_id.clone(),
        });
        Ok((tasks, links.collect()))
    }

    /// Whether the task that a link waits for still holds, though it cannot be read now.
    fn is_blocker_held(
        &self,
        link: &TaskLink,
        workflow_id: &str,
        present: &HashSet<String>,
        read: &WorkflowTasksRead,
    ) -> Result<bool> {
        let end = self.link_end_state(
            &link.blocker_project_id,
            &link.blocker_task_id,
            workflow_id,
            present,
            &read.unread_project_ids,
        )?;
        Ok(end == LinkEndState::Held)
    }

    /// `listWorkflowSummaries`: the workflows of one project that are not complete.
    ///
    /// # Errors
    /// When one of them cannot be read.
    pub fn list_workflow_summaries(&self, home_project_id: &str) -> Result<Vec<WorkflowSummary>> {
        let Some(database) = self.existing_database(home_project_id)? else {
            return Ok(Vec::new());
        };
        let workflows = self.workflows_in(&database).list_open()?;
        let summaries = workflows
            .into_iter()
            .map(|workflow| self.summarize_workflow(home_project_id, workflow));
        summaries.collect()
    }

    /// `listAllWorkflowSummaries`: every workflow of every project, without those that cannot be read.
    ///
    /// # Errors
    /// When the projects cannot be listed.
    pub fn list_all_workflow_summaries(&self) -> Result<Vec<WorkflowListEntry>> {
        let mut entries = Vec::new();
        for project in self.app.projects.list()? {
            let list = || -> Result<Vec<Workflow>> {
                let Some(database) = self.existing_database(&project.id)? else {
                    return Ok(Vec::new());
                };
                Ok(self.workflows_in(&database).list_all()?)
            };
            let workflows = list().unwrap_or_else(|error| {
                self.report(&error, "view_list_all");
                Vec::new()
            });
            for workflow in workflows {
                match self.summarize(&project.id, workflow) {
                    Ok((summary, project_ids)) => entries.push(WorkflowListEntry {
                        home_project_id: project.id.clone(),
                        project_ids,
                        summary,
                    }),
                    Err(error) => self.report(&error, "view_list_all_summary"),
                }
            }
        }
        Ok(entries)
    }

    /// `summarizeWorkflow`
    ///
    /// # Errors
    /// When its project cannot be read.
    pub fn summarize_workflow(
        &self,
        home_project_id: &str,
        workflow: Workflow,
    ) -> Result<WorkflowSummary> {
        Ok(self.summarize(home_project_id, workflow)?.0)
    }

    /// `listWorkflowSupersessions`
    ///
    /// # Errors
    /// When the project's database fails.
    pub fn list_workflow_supersessions(
        &self,
        home_project_id: &str,
    ) -> Result<Vec<WorkflowSupersession>> {
        match self.existing_database(home_project_id)? {
            Some(database) => Ok(self.workflows_in(&database).list_supersessions()?),
            None => Ok(Vec::new()),
        }
    }

    /// `summarize`: a summary, and the projects the workflow has tasks on.
    fn summarize(
        &self,
        home_project_id: &str,
        workflow: Workflow,
    ) -> Result<(WorkflowSummary, Vec<String>)> {
        if workflow.state == WorkflowState::Draft {
            let planned = workflow
                .draft
                .as_ref()
                .map_or(&[][..], |draft| draft.tasks.as_slice());
            let boards = planned
                .iter()
                .map(|planned| planned.project_id.as_deref().unwrap_or(home_project_id));
            let project_ids = spanned_projects(home_project_id, boards);
            let summary = WorkflowSummary {
                task_count: Number::from(planned.len()),
                done_count: Number::ZERO,
                in_progress_count: Number::ZERO,
                queued_count: Number::ZERO,
                blocked_count: Number::ZERO,
                never_started_count: Number::ZERO,
                board_tasks: IndexMap::new(),
                agent: self.agent_summary(&workflow.id),
                stalled_tasks: Vec::new(),
                hidden_boards: Vec::new(),
                paused_tasks: Vec::new(),
                workflow,
            };
            return Ok((summary, project_ids));
        }
        let read = self.read_workflow_tasks(home_project_id, &workflow.id)?;
        let boards = read.tasks.iter().map(|entry| entry.project_id.as_str());
        let project_ids = spanned_projects(home_project_id, boards);
        let columns_by_project: RefCell<HashMap<String, Rc<[Swimlane]>>> = RefCell::default();
        let columns_of = |project_id: &str| {
            if let Some(columns) = columns_by_project.borrow().get(project_id) {
                return columns.clone();
            }
            let columns: Rc<[Swimlane]> = self.safe_columns(project_id).into();
            columns_by_project
                .borrow_mut()
                .insert(project_id.to_owned(), columns.clone());
            columns
        };
        let mut places = HashMap::new();
        let mut display_ids = HashMap::new();
        for WorkflowTask { project_id, task } in &read.tasks {
            places.insert(task.id.as_str(), task_place(&columns_of(project_id), task));
            display_ids.insert(task.id.as_str(), task.display_id);
        }
        let database = self.database(home_project_id)?;
        let members = Members {
            workflow_id: &workflow.id,
            links: self.links_in(&database).list_for_workflow(&workflow.id)?,
            present: places.keys().map(|task_id| (*task_id).to_owned()).collect(),
            read: &read,
            places,
            display_ids,
        };
        let tally = self.tally(&members, &StallReader::new(self, &workflow), columns_of)?;
        let summary = WorkflowSummary {
            task_count: Number::from(members.places.len()),
            done_count: Number::from(tally.done),
            in_progress_count: Number::from(tally.in_progress),
            queued_count: Number::from(tally.queued),
            blocked_count: Number::from(tally.blocked),
            never_started_count: Number::from(tally.never_started),
            board_tasks: tally.board_tasks,
            agent: self.agent_summary(&workflow.id),
            stalled_tasks: tally.stalled_tasks,
            hidden_boards: hidden_boards_of(&read.hidden_tasks),
            paused_tasks: self.paused_tasks(&read.tasks, columns_of)?,
            workflow,
        };
        Ok((summary, project_ids))
    }

    fn tally(
        &self,
        members: &Members<'_>,
        stalls: &StallReader<'_>,
        columns_of: impl Fn(&str) -> Rc<[Swimlane]>,
    ) -> Result<Tally> {
        let links = &members.links;
        let linked: HashSet<&String> = links
            .iter()
            .flat_map(|link| [&link.blocker_task_id, &link.blocked_task_id])
            .collect();
        let mut tally = Tally::default();
        for WorkflowTask { project_id, task } in &members.read.tasks {
            let mut waiting_for = Vec::new();
            match members.places.get(task.id.as_str()) {
                Some(WorkflowTaskPlace::Done) => {
                    tally.done += 1;
                    continue;
                }
                Some(WorkflowTaskPlace::Working) => tally.in_progress += 1,
                _ => {
                    waiting_for = self.waiting_for(members, &task.id)?;
                    if waiting_for.is_empty() {
                        tally.queued += 1;
                    } else {
                        tally.blocked += 1;
                    }
                    if self.is_never_started(project_id, task, &columns_of(project_id)) {
                        tally.never_started += 1;
                    }
                }
            }
            let stall_reason = stalls.read(project_id, &task.id);
            if let Some(reason) = &stall_reason {
                tally.stalled_tasks.push(WorkflowStalledTask {
                    task_id: task.id.clone(),
                    display_id: task.display_id,
                    reason: reason.clone(),
                });
            }
            let on_board = WorkflowBoardTask {
                display_id: task.display_id,
                waiting_for,
                has_links: linked.contains(&task.id),
                stall_reason,
            };
            tally.board_tasks.insert(task.id.clone(), on_board);
        }
        Ok(tally)
    }

    /// How a card names the tasks it waits for.
    fn waiting_for(&self, members: &Members<'_>, task_id: &str) -> Result<Vec<String>> {
        let mut waiting_for = Vec::new();
        for link in members
            .links
            .iter()
            .filter(|link| link.blocked_task_id == task_id)
        {
            let blocker_id = link.blocker_task_id.as_str();
            if members.places.get(blocker_id) == Some(&WorkflowTaskPlace::Done) {
                continue;
            }
            let display_id = members.display_ids.get(blocker_id);
            if let Some(display_id) = display_id.filter(|display_id| **display_id != 0.0) {
                waiting_for.push(format!("#{display_id}"));
            } else if self.is_blocker_held(
                link,
                members.workflow_id,
                &members.present,
                members.read,
            )? {
                waiting_for.push(UNNAMED_BLOCKER_LABEL.to_owned());
            }
        }
        Ok(waiting_for)
    }
}
