//! Starts a workflow: its planned tasks become tasks on their boards.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_agent_launch::plan_approval::adopt_legacy_plan_approval;
use kangentic_database::write_transaction;
use kangentic_db_repositories::{SUPERSEDED_MOVE_REASON_PREFIX, TaskLinkInput};
use kangentic_shared_domain::workflows::{
    WorkflowMoveOrigin, done_column, refusals, task_place, todo_column,
};
use kangentic_shared_types::{
    Number, SwimlaneRole, Task, TaskWorkflowMembership, Workflow, WorkflowDraft, WorkflowDraftTask,
    WorkflowFinishedTakeIn, WorkflowStartedWaiter, WorkflowState, WorkflowTaskPlace,
};
use rusqlite::Connection;

use super::board::{Board, is_done, started_route_refusal};
use super::lanes::only_board_of;
use super::read::planned_run_settings;
use super::run_settings::run_settings_create_input;
use crate::error::{Result, WorkflowError};
use crate::service::home::{given, is_archived};
use crate::turn::step_condition::has_role;
use crate::turn::turn_app::TaskMove;
use crate::workflows::Workflows;

#[derive(Debug, Clone, PartialEq)]
pub struct StartResult {
    pub workflow: Workflow,
    pub created_count: usize,
    pub link_count: usize,
    /// The number of the task the workflow was planned from, which moved to Done.
    pub superseded_source: Option<Number>,
    /// The tasks it took in that were done already.
    pub counted_finished: Vec<WorkflowFinishedTakeIn>,
}

/// What a start is about to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StartPlan {
    pub(crate) workflow: Workflow,
    pub(crate) draft: WorkflowDraft,
    /// Each task as its board has it now, which for one it takes in may be another board than the plan knew.
    by_project: IndexMap<String, Vec<WorkflowDraftTask>>,
    finished_keys: HashSet<String>,
    pub(crate) counted_finished: Vec<WorkflowFinishedTakeIn>,
    /// The tasks in progress that go back to To Do, because they have to wait for another.
    pub(crate) resets: Vec<WorkflowStartedWaiter>,
}

impl StartPlan {
    fn unconfirmed(&self) -> WorkflowError {
        let resets = self.resets.iter();
        let labels: Vec<String> = resets
            .map(|reset| format!("#{}", reset.display_id))
            .collect();
        WorkflowError::request(format!(
            "Starting \"{}\" resets {}. Start it again to confirm.",
            self.workflow.title,
            labels.join(", ")
        ))
    }
}

/// What a start wrote on one board.
struct BoardWrite {
    project_id: String,
    created_task_ids: Vec<String>,
    taken_in_task_ids: Vec<String>,
}

/// A planned task with the project it goes in.
#[derive(Clone, Copy)]
struct PlannedOnBoard<'a> {
    project_id: &'a str,
    planned: &'a WorkflowDraftTask,
}

/// Where a planned task is now that it exists.
struct Written {
    project_id: String,
    task_id: String,
}

impl Workflows {
    /// `startedWaiters`: the tasks in progress that the plan makes wait for a task that is not done.
    pub(crate) fn started_waiters(
        &self,
        home_project_id: &str,
        draft: &WorkflowDraft,
    ) -> Vec<WorkflowStartedWaiter> {
        let mut columns_of = HashMap::new();
        let mut taken_in: HashMap<&str, (&str, Task, WorkflowTaskPlace)> = HashMap::new();
        for planned in &draft.tasks {
            let project_id = planned.project_id.as_deref().unwrap_or(home_project_id);
            let task = given(planned.existing_task_id.as_ref())
                .and_then(|task_id| self.board_task(project_id, task_id));
            let Some(task) = task else {
                taken_in.remove(planned.key.as_str());
                continue;
            };
            let columns = columns_of
                .entry(project_id)
                .or_insert_with(|| self.safe_columns(project_id));
            let place = task_place(columns, &task);
            taken_in.insert(&planned.key, (project_id, task, place));
        }
        let is_done = |key: &str| {
            let blocker = taken_in.get(key);
            blocker.is_some_and(|(_, _, place)| *place == WorkflowTaskPlace::Done)
        };
        let waiters = draft.tasks.iter().filter_map(|planned| {
            let (project_id, task, place) = taken_in.get(planned.key.as_str())?;
            let mut links = draft.links.iter();
            let waits = links.any(|link| link.blocked == planned.key && !is_done(&link.blocker));
            (*place == WorkflowTaskPlace::Working && waits).then(|| WorkflowStartedWaiter {
                project_id: (*project_id).to_owned(),
                task_id: task.id.clone(),
                display_id: task.display_id,
            })
        });
        waiters.collect()
    }

    /// `planStart`
    pub(crate) fn check_start(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<StartPlan> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let workflow = adopt_legacy_plan_approval(self, home_project_id, workflow)?;
        let workflow_title = &workflow.title;
        if workflow.state != WorkflowState::Draft {
            return Err(WorkflowError::request(format!(
                "\"{workflow_title}\" has already started."
            )));
        }
        let draft = workflow
            .draft
            .clone()
            .filter(|draft| !draft.tasks.is_empty())
            .ok_or_else(|| {
                WorkflowError::request(format!(
                    "\"{workflow_title}\" has no tasks yet. Save a plan with kangentic_save_workflow first."
                ))
            })?;
        let mut plan = StartPlan {
            by_project: IndexMap::new(),
            resets: self.started_waiters(home_project_id, &draft),
            finished_keys: HashSet::new(),
            counted_finished: Vec::new(),
            workflow,
            draft,
        };
        for planned in &plan.draft.tasks {
            let project_id = planned.project_id.as_deref().unwrap_or(home_project_id);
            let (on_its_board, finished) =
                self.check_planned_start(project_id, planned, &plan.resets)?;
            if let Some(finished) = finished {
                plan.finished_keys.insert(planned.key.clone());
                plan.counted_finished.push(finished);
            }
            let in_project = plan.by_project.entry(project_id.to_owned()).or_default();
            in_project.push(on_its_board);
        }
        if plan.finished_keys.len() == plan.draft.tasks.len() {
            return Err(WorkflowError::request(format!(
                "\"{}\" has nothing left to run: every task it takes in is already done. Save a plan with a \
                 task that still has work to do.",
                plan.workflow.title
            )));
        }
        Ok(plan)
    }

    /// `planStart`, for whoever asks before it acts: the tasks in progress that a start sends back to To Do.
    ///
    /// # Errors
    /// Why the workflow cannot start, or when a database fails.
    pub fn tasks_a_start_resets(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<Vec<WorkflowStartedWaiter>> {
        Ok(self.check_start(home_project_id, workflow_id)?.resets)
    }

    /// Whether one planned task can start. Answers with the task as its board has it now, and with what it takes in
    /// when that is done already.
    fn check_planned_start(
        &self,
        project_id: &str,
        planned: &WorkflowDraftTask,
        resets: &[WorkflowStartedWaiter],
    ) -> Result<(WorkflowDraftTask, Option<WorkflowFinishedTakeIn>)> {
        let refused =
            |reason: &str| WorkflowError::request(format!("\"{}\" {reason}", planned.title));
        if self.app.projects.get(project_id)?.is_none() {
            return Err(refused(
                "goes on a board that is no longer in Kangentic. Save the plan again without it.",
            ));
        }
        let database = self.board_database(project_id)?;
        let columns = self.columns_of_planned(project_id, planned.into());
        let (on_its_board, lost_waits) = self.planned_on_its_board(project_id, planned, &columns);
        let on_its_board = on_its_board.into_owned();
        if let Some(board_id) = given(planned.board_id.as_ref())
            && self.boards_in(&database).get_by_id(board_id)?.is_none()
        {
            return Err(refused(
                "goes on a board its project no longer has. Save the plan again with one it has.",
            ));
        }
        if todo_column(&columns).is_none() || done_column(&columns).is_none() {
            return Err(refused(
                "goes on a board with no To Do or no Done column, which a workflow needs.",
            ));
        }
        let Some(existing_task_id) = given(planned.existing_task_id.as_ref()) else {
            return Ok((on_its_board, None));
        };
        let existing = self.tasks_in(&database).get_by_id(existing_task_id)?;
        let existing = existing.ok_or_else(|| {
            refused("takes in a board task that is gone. Save the plan again without it.")
        })?;
        if self.is_finished_take_in(&existing, &columns, project_id) {
            let finished = WorkflowFinishedTakeIn {
                project_id: project_id.to_owned(),
                display_id: existing.display_id,
                task_id: existing.id,
            };
            return Ok((on_its_board, Some(finished)));
        }
        let refusal = if is_done(&existing, &columns) {
            Some(refusals::in_another_workflow(&format!("#{}", existing.display_id)).english())
        } else {
            self.join_refusal(&existing, &columns, project_id)
        };
        if let Some(refusal) = refusal {
            return Err(refused(&format!(
                "takes in a board task that can no longer join: {refusal} Save the plan again without it."
            )));
        }
        let is_reset = resets.iter().any(|reset| reset.task_id == existing.id);
        if !is_reset
            && let Some(refusal) =
                started_route_refusal(&existing, &columns, (&on_its_board).into())
        {
            return Err(WorkflowError::request(format!(
                "\"{}\": {refusal} Save the plan again with a route that does.",
                planned.title
            )));
        }
        if let Some(lost) = lost_waits.first() {
            let label = refusals::workflow_task_label(Some(existing.display_id), &existing.title);
            let refusal = refusals::wait_not_on_board(&label, &lost.name);
            return Err(WorkflowError::request(refusal.english()));
        }
        Ok((on_its_board, None))
    }

    /// `startWorkflow`. `reset_task_ids` are the tasks in progress that the user agreed to send back to To Do.
    ///
    /// # Errors
    /// Why it cannot start, or when a database fails or a task does not move.
    pub async fn start_workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        reset_task_ids: &[String],
    ) -> Result<StartResult> {
        let plan = self.check_start(home_project_id, workflow_id)?;
        if plan.resets.is_empty() {
            return self.start_planned(home_project_id, plan).await;
        }
        let mut resets = plan.resets.iter();
        if resets.any(|reset| !reset_task_ids.contains(&reset.task_id)) {
            return Err(plan.unconfirmed());
        }
        let mut done: Vec<String> = Vec::new();
        let started = self
            .reset_then_start(home_project_id, &plan, &mut done)
            .await;
        started.map_err(|error| {
            if done.is_empty() {
                return error;
            }
            WorkflowError::PartlyReset {
                cause: Box::new(error),
                done: done.join(", "),
            }
        })
    }

    /// `resetThenStart`. `done` gets each task that went back.
    async fn reset_then_start(
        &self,
        home_project_id: &str,
        plan: &StartPlan,
        done: &mut Vec<String>,
    ) -> Result<StartResult> {
        for reset in &plan.resets {
            let project_id = &reset.project_id;
            let columns = {
                let Board { database, columns } = self.board(project_id)?;
                match self.tasks_in(&database).get_by_id(&reset.task_id)? {
                    Some(task) => only_board_of(columns, &task.swimlane_id),
                    None => columns,
                }
            };
            let todo = todo_column(&columns).ok_or_else(|| {
                WorkflowError::request(format!(
                    "#{}'s board has no To Do column.",
                    reset.display_id
                ))
            })?;
            let project_path = self.app.projects.context_path(project_id)?;
            let reason = format!("Reset to wait in {}", plan.workflow.title);
            let moved = self.app.moves.move_task(TaskMove {
                project_id,
                project_path: project_path.as_deref(),
                task_id: &reset.task_id,
                to_swimlane_id: &todo.id,
                origin: WorkflowMoveOrigin::Workflow,
                reason: &reason,
                from_turn_end_group: false,
                sent_back_in: None,
            });
            moved.await?;
            done.push(format!("#{}", reset.display_id));
        }
        let plan = self.check_start(home_project_id, &plan.workflow.id)?;
        if !plan.resets.is_empty() {
            return Err(plan.unconfirmed());
        }
        self.start_planned(home_project_id, plan).await
    }

    /// The rest of `startWorkflow`, once nothing has to go back first.
    async fn start_planned(&self, home_project_id: &str, plan: StartPlan) -> Result<StartResult> {
        let workflow = &plan.workflow;
        let mut committed = Vec::new();
        let written = self.write_start(home_project_id, &plan, &mut committed);
        let link_count = written.inspect_err(|_| self.undo_start(&committed))?;
        for project_id in plan.by_project.keys() {
            self.announce_board_change(project_id);
        }
        let mut taken_in = plan.draft.tasks.iter().map(|task| &task.existing_task_id);
        let mut superseded_source = None;
        if let Some(source) = given(workflow.source_task_id.as_ref())
            && !taken_in.any(|task_id| task_id.as_deref() == Some(source))
        {
            let superseded = self
                .supersede_source(home_project_id, workflow, source)
                .await;
            superseded_source = superseded.unwrap_or_else(|error| {
                self.report(&error, "start_done_move");
                tracing::error!(
                    "[WORKFLOW] Started {}, but could not move its source task to Done: {error}",
                    first_eight(&workflow.id)
                );
                None
            });
        }
        self.app.notices.workflow_started();
        self.wake_engine(None);
        self.notify_changed(home_project_id, &workflow.id);
        let created = plan.draft.tasks.iter();
        Ok(StartResult {
            workflow: self.require_workflow(home_project_id, &workflow.id)?,
            created_count: created
                .filter(|task| given(task.existing_task_id.as_ref()).is_none())
                .count(),
            link_count,
            superseded_source,
            counted_finished: plan.counted_finished,
        })
    }

    /// Writes the tasks of each board, then the links and the state. Answers how many links there are.
    /// `committed` gets each board that is written, so that a later failure can undo it.
    fn write_start(
        &self,
        home_project_id: &str,
        plan: &StartPlan,
        committed: &mut Vec<BoardWrite>,
    ) -> Result<usize> {
        let mut by_key: HashMap<&str, Written> = HashMap::new();
        for (project_id, planned_tasks) in &plan.by_project {
            let database = self.board_database(project_id)?;
            let mut write = BoardWrite {
                project_id: project_id.clone(),
                created_task_ids: Vec::new(),
                taken_in_task_ids: Vec::new(),
            };
            write_transaction(&database, |database| -> Result<()> {
                for planned in planned_tasks {
                    let on_board = PlannedOnBoard {
                        project_id,
                        planned,
                    };
                    let task_id =
                        self.write_planned(database, home_project_id, &plan.workflow, on_board)?;
                    let ids = if given(planned.existing_task_id.as_ref()).is_some() {
                        &mut write.taken_in_task_ids
                    } else {
                        &mut write.created_task_ids
                    };
                    ids.push(task_id.clone());
                    let project_id = project_id.clone();
                    by_key.insert(
                        &planned.key,
                        Written {
                            project_id,
                            task_id,
                        },
                    );
                }
                Ok(())
            })?;
            committed.push(write);
        }
        let database = self.database(home_project_id)?;
        write_transaction(&database, |database| {
            let links = self.links_in(database);
            let mut link_count = 0;
            for link in &plan.draft.links {
                if plan.finished_keys.contains(&link.blocked) {
                    continue;
                }
                let ends = (
                    by_key.get(link.blocker.as_str()),
                    by_key.get(link.blocked.as_str()),
                );
                let (Some(blocker), Some(blocked)) = ends else {
                    continue;
                };
                links.insert(TaskLinkInput {
                    workflow_id: plan.workflow.id.clone(),
                    blocker_project_id: blocker.project_id.clone(),
                    blocker_task_id: blocker.task_id.clone(),
                    blocked_project_id: blocked.project_id.clone(),
                    blocked_task_id: blocked.task_id.clone(),
                })?;
                link_count += 1;
            }
            self.workflows_in(database)
                .mark_started(&plan.workflow.id)?;
            Ok(link_count)
        })
    }

    /// Takes a planned task in, or makes it. Answers its id.
    fn write_planned(
        &self,
        database: &Connection,
        home_project_id: &str,
        workflow: &Workflow,
        PlannedOnBoard {
            project_id,
            planned,
        }: PlannedOnBoard<'_>,
    ) -> Result<String> {
        let tasks = self.tasks_in(database);
        let membership = TaskWorkflowMembership {
            workflow_id: workflow.id.clone(),
            workflow_project_id: home_project_id.to_owned(),
            route_start_swimlane_id: planned.route_start_swimlane_id.clone(),
            route_last_swimlane_id: planned.route_last_swimlane_id.clone(),
            skipped_swimlane_ids: planned.skipped_swimlane_ids.clone(),
            wait_swimlane_ids: planned.wait_swimlane_ids.clone(),
            canvas_x: planned.canvas_x,
            canvas_y: planned.canvas_y,
            plan_approval: planned.plan_approval.clone(),
        };
        if let Some(existing_task_id) = given(planned.existing_task_id.as_ref()) {
            tasks.set_workflow_membership(existing_task_id, Some(&membership))?;
            return Ok(existing_task_id.to_owned());
        }
        let columns = self.columns_of_planned(project_id, planned.into());
        let todo = todo_column(&columns)
            .ok_or_else(|| WorkflowError::request("That board has no To Do column."))?;
        let mut input = run_settings_create_input(
            planned_run_settings(planned),
            planned.title.clone(),
            planned.description.clone(),
            todo.id.clone(),
        );
        input.labels = Some(planned.labels.clone());
        input.priority = Some(planned.priority);
        input.workflow = Some(membership);
        Ok(tasks.create(input)?.id)
    }

    /// `undoStartWrites`
    fn undo_start(&self, committed: &[BoardWrite]) {
        for write in committed {
            if let Err(error) = self.undo_board_write(write) {
                self.report(&error, "start_undo");
                tracing::error!(
                    "[WORKFLOW] Could not undo a failed Start on project {}: {error}",
                    first_eight(&write.project_id)
                );
            }
        }
    }

    fn undo_board_write(&self, write: &BoardWrite) -> Result<()> {
        let database = self.board_database(&write.project_id)?;
        write_transaction(&database, |database| -> Result<()> {
            let tasks = self.tasks_in(database);
            for task_id in &write.taken_in_task_ids {
                tasks.set_workflow_membership(task_id, None)?;
            }
            Ok(())
        })?;
        for task_id in &write.created_task_ids {
            self.app.task_removals.delete_row(&database, task_id)?;
        }
        Ok(())
    }

    /// `supersedeSourceTask`: the task the workflow was planned from goes to Done, when it still waits in To Do.
    async fn supersede_source(
        &self,
        home_project_id: &str,
        workflow: &Workflow,
        source_task_id: &str,
    ) -> Result<Option<Number>> {
        let (source, columns) = {
            let Board { database, columns } = self.board(home_project_id)?;
            (self.tasks_in(&database).get_by_id(source_task_id)?, columns)
        };
        let Some(source) = source.filter(|source| !is_archived(source)) else {
            return Ok(None);
        };
        let column = columns
            .iter()
            .find(|column| column.id == source.swimlane_id);
        if !column.is_some_and(|column| has_role(column, SwimlaneRole::Todo)) {
            return Ok(None);
        }
        let columns = only_board_of(columns, &source.swimlane_id);
        let Some(done) = done_column(&columns) else {
            return Ok(None);
        };
        let project = self.app.projects.get(home_project_id)?;
        let reason = format!("{SUPERSEDED_MOVE_REASON_PREFIX}{}", workflow.title);
        let moved = self.app.moves.move_task(TaskMove {
            project_id: home_project_id,
            project_path: project.as_ref().map(|project| project.path.as_str()),
            task_id: &source.id,
            to_swimlane_id: &done.id,
            origin: WorkflowMoveOrigin::Workflow,
            reason: &reason,
            from_turn_end_group: false,
            sent_back_in: None,
        });
        moved.await?;
        Ok(Some(source.display_id))
    }
}

/// `id.slice(0, 8)`, for the log.
pub(crate) fn first_eight(id: &str) -> &str {
    kangentic_shared_domain::js::first_units(id, 8)
}
