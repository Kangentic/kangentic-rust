//! What a pass of the engine reads, and what it finds to do.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_db_repositories::TaskMoveRepository;
use kangentic_shared_domain::project_boards::board_of_column;
use kangentic_shared_domain::workflows::start_column;
use kangentic_shared_types::{Swimlane, SwimlaneRole, Task, Workflow, WorkflowState};

use super::WorkflowEngine;
use crate::engine::engine_app::{
    CoreIntent, CoreLink, CorePlace, CoreTask, CoreWorkflow, PassInput, TaskKey,
};
use crate::error::{Result, WorkflowError};
use crate::service::home::given;
use crate::service::{TaskRoute, first_eight};
use crate::tasks::LinkEndState;
use crate::workflows::Workflows;

/// What a pass found.
#[derive(Default)]
pub(super) struct Pass {
    pub(super) intents: Vec<CoreIntent>,
    /// By workflow.
    pub(super) titles: HashMap<String, String>,
    pub(super) task_counts: HashMap<String, usize>,
}

/// A workflow that runs or is paused, and the project it lives in.
struct ActiveWorkflow {
    home_project_id: String,
    workflow: Workflow,
}

impl WorkflowEngine {
    /// `lookAtUnopenedProjects`: reads what there is to know of each project whose database is not open, without
    /// opening it for good. Other work gets its turn before each one. Answers those that cannot be read.
    pub(super) async fn look_at_unopened_projects(
        &self,
        workflows: &Workflows,
        project_ids: &[String],
    ) -> Result<HashSet<String>> {
        let mut unread = HashSet::new();
        let is_open = |project_id: &str| workflows.app.databases.open(project_id).is_some();
        for project_id in project_ids {
            if is_open(project_id) || self.unopened.borrow().contains_key(project_id) {
                continue;
            }
            workflows.app.event_loop.next_turn().await;
            if self.is_disposed.get() {
                break;
            }
            if is_open(project_id) {
                continue;
            }
            match workflows.probe_project(project_id) {
                Ok(probe) => {
                    self.unopened.borrow_mut().insert(project_id.clone(), probe);
                }
                Err(error) => self.note_unread(workflows, &mut unread, project_id, error)?,
            }
        }
        Ok(unread)
    }

    /// `openForReading`
    fn open_for_reading(
        &self,
        workflows: &Workflows,
        project_id: &str,
        unread: &mut HashSet<String>,
    ) -> Result<()> {
        match workflows.existing_database(project_id) {
            Ok(_) => {
                self.unopened.borrow_mut().shift_remove(project_id);
                Ok(())
            }
            Err(error) => self.note_unread(workflows, unread, project_id, error),
        }
    }

    /// `noteUnread`: each project is reported once. An error that is not the database's ends the pass.
    fn note_unread(
        &self,
        workflows: &Workflows,
        unread: &mut HashSet<String>,
        project_id: &str,
        error: WorkflowError,
    ) -> Result<()> {
        if !error.is_sqlite() {
            return Err(error);
        }
        unread.insert(project_id.to_owned());
        if self
            .unread_reported
            .borrow_mut()
            .insert(project_id.to_owned())
        {
            workflows.report(&error, "unread");
            tracing::warn!(
                "[WORKFLOW] Could not read project {}; no workflow completes until it can be read, and the engine keeps trying: {error}",
                first_eight(project_id)
            );
        }
        Ok(())
    }

    pub(super) fn evaluate(
        &self,
        workflows: &Workflows,
        project_ids: &[String],
        unread: &mut HashSet<String>,
        hidden_ids: &[String],
    ) -> Result<Pass> {
        self.open_homes(workflows, project_ids, unread)?;
        let active = self.active_workflows(workflows, project_ids, unread)?;
        let boards = self.workflows_by_board(workflows, project_ids, &active, unread)?;
        let mut pass = Pass::default();
        let mut snapshots = Vec::new();
        for ActiveWorkflow {
            home_project_id,
            workflow,
        } in &active
        {
            let on = boards.iter().filter(|(_, ids)| ids.contains(&workflow.id));
            let on: Vec<&str> = on.map(|(project_id, _)| project_id.as_str()).collect();
            let snapshot = self.snapshot(workflows, home_project_id, workflow, &on, unread)?;
            pass.titles
                .insert(workflow.id.clone(), workflow.title.clone());
            pass.task_counts
                .insert(workflow.id.clone(), snapshot.tasks.len());
            snapshots.push(snapshot);
        }
        self.forget_settled_starts(&snapshots, unread);
        if snapshots.is_empty() {
            return Ok(pass);
        }
        let mut intents = self.plan(workflows, &snapshots)?;
        let held = self.workflows_on_hidden_boards(workflows, hidden_ids)?;
        intents.retain(|intent| match intent {
            CoreIntent::DropLinks { .. } => true,
            other => !held.contains(workflow_id_of(other)),
        });
        if !unread.is_empty() {
            drop_unread_outcomes(&mut intents, &snapshots, unread);
        }
        pass.intents = intents;
        Ok(pass)
    }

    /// Opens each project that a workflow which runs or is paused lives in.
    fn open_homes(
        &self,
        workflows: &Workflows,
        project_ids: &[String],
        unread: &mut HashSet<String>,
    ) -> Result<()> {
        let unopened = self.unopened.borrow().clone();
        for (project_id, probe) in &unopened {
            if !project_ids.contains(project_id)
                || workflows.app.databases.open(project_id).is_some()
            {
                self.unopened.borrow_mut().shift_remove(project_id);
            } else if probe.homes_active {
                self.open_for_reading(workflows, project_id, unread)?;
            }
        }
        Ok(())
    }

    fn active_workflows(
        &self,
        workflows: &Workflows,
        project_ids: &[String],
        unread: &mut HashSet<String>,
    ) -> Result<Vec<ActiveWorkflow>> {
        let mut active = Vec::new();
        for project_id in project_ids {
            let Some(database) = workflows.app.databases.open(project_id) else {
                continue;
            };
            let repository = workflows.workflows_in(&database);
            let listed = repository.has_active().and_then(|has_active| {
                if has_active {
                    repository.list_open()
                } else {
                    Ok(Vec::new())
                }
            });
            match listed {
                Ok(open) => active.extend(open.into_iter().filter(is_active).map(|workflow| {
                    ActiveWorkflow {
                        home_project_id: project_id.clone(),
                        workflow,
                    }
                })),
                Err(error) => self.note_unread(workflows, unread, project_id, error.into())?,
            }
        }
        Ok(active)
    }

    /// The workflows on each board that is open. Opens a board with a task of an active one first.
    fn workflows_by_board(
        &self,
        workflows: &Workflows,
        project_ids: &[String],
        active: &[ActiveWorkflow],
        unread: &mut HashSet<String>,
    ) -> Result<IndexMap<String, HashSet<String>>> {
        let mut boards = IndexMap::new();
        if active.is_empty() {
            return Ok(boards);
        }
        let unopened = self.unopened.borrow().clone();
        for (project_id, probe) in &unopened {
            if active
                .iter()
                .any(|entry| probe.member_of.contains(&entry.workflow.id))
            {
                self.open_for_reading(workflows, project_id, unread)?;
            }
        }
        for project_id in project_ids {
            let Some(database) = workflows.app.databases.open(project_id) else {
                continue;
            };
            match workflows.tasks_in(&database).workflow_ids_on_board() {
                Ok(ids) => {
                    boards.insert(project_id.clone(), ids.into_iter().collect());
                }
                Err(error) => self.note_unread(workflows, unread, project_id, error.into())?,
            }
        }
        Ok(boards)
    }

    /// A failed start is tried again only while its task still waits in To Do.
    fn forget_settled_starts(&self, snapshots: &[CoreWorkflow], unread: &HashSet<String>) {
        let tasks = snapshots.iter().flat_map(|snapshot| &snapshot.tasks);
        let waiting: HashSet<TaskKey> = tasks
            .filter(|task| task.place == CorePlace::Todo)
            .map(key_of)
            .collect();
        let settled: Vec<TaskKey> = {
            let (starts, in_flight) = (self.failed_starts.borrow(), self.in_flight.borrow());
            let is_settled = |key: &&TaskKey| {
                !waiting.contains(key)
                    && !in_flight.contains(key)
                    && !unread.contains(&key.project_id)
            };
            starts.keys().filter(is_settled).cloned().collect()
        };
        for key in &settled {
            self.forget_failed_start(key);
        }
    }

    fn plan(&self, workflows: &Workflows, snapshots: &[CoreWorkflow]) -> Result<Vec<CoreIntent>> {
        let now = self.timers.now_ms();
        let mut blocked = self.in_flight.borrow().clone();
        for (key, failure) in &*self.failed_starts.borrow() {
            if now < failure.retry_at {
                blocked.insert(key.clone());
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "a few starts")]
        let slots_in_flight = self.in_flight_slots.borrow().len() as f64;
        let input = PassInput {
            workflows: snapshots,
            free_slots: workflows.app.sessions.free_agent_slots() - slots_in_flight,
            in_flight: &blocked,
        };
        let mut known: HashMap<(String, String), f64> = HashMap::new();
        let mut room = |project_id: &str, column_id: &str| -> Result<f64> {
            let key = (project_id.to_owned(), column_id.to_owned());
            if let Some(room) = known.get(&key) {
                return Ok(*room);
            }
            let room = column_room(workflows, project_id, column_id)?;
            known.insert(key, room);
            Ok(room)
        };
        workflows.app.engine_core.plan_pass(input, &mut room)
    }

    /// `workflowsOnHiddenBoards`: nothing of these starts or completes. A hidden board is read once.
    fn workflows_on_hidden_boards(
        &self,
        workflows: &Workflows,
        hidden_ids: &[String],
    ) -> Result<HashSet<String>> {
        self.hidden_boards
            .borrow_mut()
            .retain(|project_id, _| hidden_ids.contains(project_id));
        let mut held = HashSet::new();
        for project_id in hidden_ids {
            let known = self.hidden_boards.borrow().get(project_id).cloned();
            let member_of = match known {
                Some(member_of) => member_of,
                None => match read_hidden_board(workflows, project_id) {
                    Ok(member_of) => {
                        let mut boards = self.hidden_boards.borrow_mut();
                        boards.insert(project_id.clone(), member_of.clone());
                        member_of
                    }
                    // As in the original, a board that cannot be read is reported at every pass and holds nothing.
                    Err(error) if error.is_sqlite() => {
                        workflows.report(&error, "hidden_project_read");
                        tracing::warn!(
                            "[WORKFLOW] Could not read hidden project {}: {error}",
                            first_eight(project_id)
                        );
                        continue;
                    }
                    Err(error) => return Err(error),
                },
            };
            held.extend(member_of);
        }
        Ok(held)
    }

    fn snapshot(
        &self,
        workflows: &Workflows,
        home_project_id: &str,
        workflow: &Workflow,
        boards: &[&str],
        unread: &mut HashSet<String>,
    ) -> Result<CoreWorkflow> {
        let mut tasks = Vec::new();
        for project_id in boards {
            match tasks_on_board(workflows, home_project_id, &workflow.id, project_id) {
                Ok(on_board) => tasks.extend(on_board),
                Err(error) => self.note_unread(workflows, unread, project_id, error)?,
            }
        }
        let present: HashSet<String> = tasks.iter().map(|task| task.task_id.clone()).collect();
        let (mut links, mut gone_links) = (Vec::new(), Vec::new());
        let home = workflows.database(home_project_id)?;
        for link in workflows.links_in(&home).list_for_workflow(&workflow.id)? {
            let ends = [
                (&link.blocker_project_id, &link.blocker_task_id),
                (&link.blocked_project_id, &link.blocked_task_id),
            ];
            let mut is_gone = false;
            for (project_id, task_id) in ends {
                let end = workflows.link_end_state(
                    project_id,
                    task_id,
                    &workflow.id,
                    &present,
                    unread,
                )?;
                if end == LinkEndState::Gone {
                    is_gone = true;
                    break;
                }
            }
            let list = if is_gone { &mut gone_links } else { &mut links };
            list.push(CoreLink {
                blocker_project_id: link.blocker_project_id,
                blocker_task_id: link.blocker_task_id,
                blocked_project_id: link.blocked_project_id,
                blocked_task_id: link.blocked_task_id,
            });
        }
        Ok(CoreWorkflow {
            workflow_id: workflow.id.clone(),
            home_project_id: home_project_id.to_owned(),
            state: workflow.state.clone(),
            started_at: workflow.started_at.clone(),
            tasks,
            links,
            gone_links,
            reopened_tasks: workflow.reopened_tasks.clone(),
        })
    }
}

fn is_active(workflow: &Workflow) -> bool {
    workflow.state == WorkflowState::Running || workflow.state == WorkflowState::Paused
}

fn read_hidden_board(workflows: &Workflows, project_id: &str) -> Result<Vec<String>> {
    let member_of = match workflows.app.databases.open(project_id) {
        Some(database) => workflows.tasks_in(&database).workflow_ids_on_board()?,
        None => workflows.probe_project(project_id)?.member_of,
    };
    Ok(member_of.into_iter().collect())
}

fn column_room(workflows: &Workflows, project_id: &str, column_id: &str) -> Result<f64> {
    let Some(database) = workflows.app.databases.open(project_id) else {
        return Ok(f64::INFINITY);
    };
    let column = workflows.columns_in(&database).get_by_id(column_id)?;
    let Some(column) = column.filter(|column| column.max_agents.is_some()) else {
        return Ok(f64::INFINITY);
    };
    let capped = TaskMoveRepository::new(&database).list_capped_column_tasks()?;
    let claimed = workflows.app.sessions.column_claims(project_id);
    Ok(workflows.app.column_limits.room(&column, &capped, &claimed))
}

fn tasks_on_board(
    workflows: &Workflows,
    home_project_id: &str,
    workflow_id: &str,
    project_id: &str,
) -> Result<Vec<CoreTask>> {
    let Some(database) = workflows.app.databases.open(project_id) else {
        return Ok(Vec::new());
    };
    let mut tasks = workflows
        .tasks_in(&database)
        .list_by_workflow(workflow_id)?;
    tasks.retain(|task| {
        task.workflow_project_id.as_deref().unwrap_or(project_id) == home_project_id
    });
    if tasks.is_empty() {
        return Ok(Vec::new());
    }
    let columns = workflows.columns_in(&database).list_all()?;
    Ok(tasks
        .iter()
        .map(|task| core_task(project_id, task, &columns))
        .collect())
}

/// `coreTask`. `columns` are those of every board of its project.
fn core_task(project_id: &str, task: &Task, columns: &[Swimlane]) -> CoreTask {
    let column = columns.iter().find(|column| column.id == task.swimlane_id);
    let is_in = |role: SwimlaneRole| {
        column.is_some_and(|column| column.role.as_ref().is_some_and(|other| *other == role))
    };
    let place = if given(task.archived_at.as_ref()).is_some() || is_in(SwimlaneRole::Done) {
        CorePlace::Done
    } else if is_in(SwimlaneRole::Todo) {
        CorePlace::Todo
    } else {
        CorePlace::Working
    };
    let route = TaskRoute::of(task);
    let own = board_of_column(columns, Some(&task.swimlane_id));
    let start = (place == CorePlace::Todo)
        .then(|| start_column(&own, route.as_route()))
        .flatten();
    CoreTask {
        project_id: project_id.to_owned(),
        task_id: task.id.clone(),
        display_id: task.display_id,
        place,
        todo_position: task.position,
        start_column_id: start.map(|column| column.id.clone()),
        start_takes_slot: start.is_some_and(|column| column.auto_spawn),
        archived_at: task.archived_at.clone(),
    }
}

fn key_of(task: &CoreTask) -> TaskKey {
    TaskKey {
        project_id: task.project_id.clone(),
        task_id: task.task_id.clone(),
    }
}

fn workflow_id_of(intent: &CoreIntent) -> &str {
    match intent {
        CoreIntent::Start(start) => &start.workflow_id,
        CoreIntent::Complete { workflow_id, .. }
        | CoreIntent::DropLinks { workflow_id, .. }
        | CoreIntent::ResumeReopened { workflow_id, .. } => workflow_id,
    }
}

/// `withoutUnreadOutcomes`: a project that cannot be read may have more tasks of any workflow, so none completes
/// or resumes, and nothing starts that waits for one of its tasks.
fn drop_unread_outcomes(
    intents: &mut Vec<CoreIntent>,
    snapshots: &[CoreWorkflow],
    unread: &HashSet<String>,
) {
    intents.retain(|intent| match intent {
        CoreIntent::Complete { .. } | CoreIntent::ResumeReopened { .. } => false,
        CoreIntent::DropLinks { .. } => true,
        CoreIntent::Start(start) => {
            // The last one, as a map made of them has it.
            let snapshot = snapshots
                .iter()
                .rfind(|snapshot| snapshot.workflow_id == start.workflow_id);
            let links = snapshot.map_or(&[][..], |snapshot| &snapshot.links);
            !links.iter().any(|link| {
                link.blocked_project_id == start.project_id
                    && link.blocked_task_id == start.task_id
                    && unread.contains(&link.blocker_project_id)
            })
        }
    });
}
