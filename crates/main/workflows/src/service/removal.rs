//! Takes tasks out of a workflow, sends them back to To Do, and renames and deletes workflows.

use indexmap::IndexMap;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{WorkflowMoveOrigin, refusals, task_place, todo_column};
use kangentic_shared_types::{Number, Swimlane, Task, Workflow, WorkflowState, WorkflowTaskPlace};

use super::board::{ResolvedTask, is_done};
use super::members::LinkEndSelector;
use super::pause::describe_state;
use super::start::first_eight;
use crate::error::{Result, WorkflowError};
use crate::service::home::given;
use crate::tasks::WorkflowTask;
use crate::turn::turn_app::TaskMove;
use crate::workflows::Workflows;

/// A task that waited for the one that was removed.
#[derive(Debug, Clone, PartialEq)]
pub struct RemovalDependent {
    pub display_id: Number,
    /// The numbers of the other tasks it waits for.
    pub still_waits_for: Vec<Number>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowRemoval {
    pub task: Task,
    pub freed: Vec<RemovalDependent>,
    pub still_waiting: Vec<RemovalDependent>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SentBackTask {
    pub task: Task,
    /// The numbers of the tasks it waits for.
    pub waits_for: Vec<Number>,
}

/// A task that a deleted workflow left on its board.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleasedWorkflowTask {
    pub project_id: String,
    pub task_id: String,
    pub display_id: Number,
    /// Its project's name. `None` in the workflow's own.
    pub other_project: Option<String>,
    pub never_started: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeletedWorkflow {
    pub workflow: Workflow,
    pub released: Vec<ReleasedWorkflowTask>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FailedDeletion {
    pub task: ReleasedWorkflowTask,
    pub reason: String,
}

/// What became of the tasks that a deleted workflow left.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NeverStartedDeletion {
    pub deleted: Vec<ReleasedWorkflowTask>,
    pub kept: Vec<ReleasedWorkflowTask>,
    pub failed: Vec<FailedDeletion>,
}

/// A task in progress that can go back to To Do, for whoever asks before it acts.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskToSendBack {
    pub project_id: String,
    pub task: Task,
    /// The name of the To Do column of its board.
    pub todo_name: String,
}

/// A task that can go back to To Do.
pub(crate) struct SendBack {
    pub(crate) workflow: Workflow,
    pub(crate) on_board: ResolvedTask,
    pub(crate) todo: Swimlane,
}

/// `workflowTitleKey`: two titles with one key name the same workflow.
#[must_use]
pub fn workflow_title_key(title: &str) -> String {
    js::trim(title).to_lowercase()
}

type Members = IndexMap<String, WorkflowTask>;

impl Workflows {
    fn members_by_id(&self, home_project_id: &str, workflow_id: &str) -> Result<Members> {
        let members = self
            .workflow_tasks(home_project_id, workflow_id)?
            .into_iter();
        Ok(members
            .map(|member| (member.task.id.clone(), member))
            .collect())
    }

    /// `placeOfMember`
    fn member_place(&self, member: &WorkflowTask) -> WorkflowTaskPlace {
        task_place(&self.safe_columns(&member.project_id), &member.task)
    }

    /// `blockersNotDone`: their numbers, lowest first.
    fn blockers_not_done<'a>(
        &self,
        members: &Members,
        blocker_ids: impl Iterator<Item = &'a String>,
    ) -> Vec<Number> {
        let blockers = blocker_ids.filter_map(|blocker_id| members.get(blocker_id));
        let mut open: Vec<Number> = blockers
            .filter(|blocker| self.member_place(blocker) != WorkflowTaskPlace::Done)
            .map(|blocker| blocker.task.display_id)
            .collect();
        open.sort_by(|left, right| left.get().total_cmp(&right.get()));
        open
    }

    /// `dependentsOfRemoval`: the tasks that wait for nothing more, and those that still do.
    fn dependents_of_removal(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task_id: &str,
    ) -> Result<(Vec<RemovalDependent>, Vec<RemovalDependent>)> {
        let home = self.database(home_project_id)?;
        let links = self.links_in(&home).list_for_workflow(workflow_id)?;
        let members = self.members_by_id(home_project_id, workflow_id)?;
        let (mut freed, mut still_waiting) = (Vec::new(), Vec::new());
        for link in links.iter().filter(|link| link.blocker_task_id == task_id) {
            let dependent = members.get(&link.blocked_task_id);
            let is_waiting =
                |member: &&WorkflowTask| self.member_place(member) == WorkflowTaskPlace::Todo;
            let Some(dependent) = dependent.filter(is_waiting) else {
                continue;
            };
            let others = links
                .iter()
                .filter(|other| {
                    other.blocked_task_id == dependent.task.id && other.blocker_task_id != task_id
                })
                .map(|other| &other.blocker_task_id);
            let still_waits_for = self.blockers_not_done(&members, others);
            let group = if still_waits_for.is_empty() {
                &mut freed
            } else {
                &mut still_waiting
            };
            group.push(RemovalDependent {
                display_id: dependent.task.display_id,
                still_waits_for,
            });
        }
        for group in [&mut freed, &mut still_waiting] {
            group.sort_by(|left, right| left.display_id.get().total_cmp(&right.display_id.get()));
        }
        Ok((freed, still_waiting))
    }

    /// `removeFromWorkflow`
    ///
    /// # Errors
    /// Why the task stays, or when a database fails, here and below.
    pub fn remove_from_workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task: &LinkEndSelector,
    ) -> Result<WorkflowRemoval> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let resolved = self.workflow_member(home_project_id, &workflow, task)?;
        if resolved.place() == WorkflowTaskPlace::Done {
            let refusal = refusals::done_stays(&resolved.label());
            return Err(WorkflowError::request(refusal.english()));
        }
        let task_id = &resolved.task.id;
        let (freed, still_waiting) =
            self.dependents_of_removal(home_project_id, workflow_id, task_id)?;
        let database = self.database(&resolved.project_id)?;
        let tasks = self.tasks_in(&database);
        let home = self.database(home_project_id)?;
        self.links_in(&home).delete_for_task(task_id)?;
        tasks.set_workflow_membership(task_id, None)?;
        self.recovery().forget(task_id);
        self.workflows_in(&home).bump_revision(workflow_id)?;
        self.announce_board_change(&resolved.project_id);
        self.wake_engine(None);
        self.notify_changed(home_project_id, workflow_id);
        Ok(WorkflowRemoval {
            task: tasks.get_by_id(task_id)?.ok_or_else(|| gone(&resolved))?,
            freed,
            still_waiting,
        })
    }

    /// `resolveSendBack`: refuses a task that cannot go back to To Do.
    pub(crate) fn resolve_send_back(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task: &LinkEndSelector,
    ) -> Result<SendBack> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let on_board = self.workflow_member(home_project_id, &workflow, task)?;
        let label = on_board.label();
        if workflow.state != WorkflowState::Paused {
            return Err(WorkflowError::request(format!(
                "\"{}\" is {}. Pause it first (kangentic_pause_workflow), then send {label} back to To Do.",
                workflow.title,
                describe_state(&workflow)
            )));
        }
        match on_board.place() {
            WorkflowTaskPlace::Todo => {
                return Err(WorkflowError::request(format!(
                    "{label} is in To Do already. Nothing changed."
                )));
            }
            WorkflowTaskPlace::Done => {
                return Err(WorkflowError::request(format!(
                    "{label} is done, and a done task stays done. Nothing changed."
                )));
            }
            _ => {}
        }
        let todo = todo_column(&on_board.columns).cloned();
        let todo = todo.ok_or_else(|| {
            WorkflowError::request(format!("{label}'s board has no To Do column."))
        })?;
        Ok(SendBack {
            workflow,
            on_board,
            todo,
        })
    }

    /// `resolveSendBack` for whoever asks before it acts.
    ///
    /// # Errors
    /// Why the task cannot go back, or when a database fails.
    pub fn task_to_send_back(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task: &LinkEndSelector,
    ) -> Result<TaskToSendBack> {
        let SendBack { on_board, todo, .. } =
            self.resolve_send_back(home_project_id, workflow_id, task)?;
        Ok(TaskToSendBack {
            project_id: on_board.project_id,
            task: on_board.task,
            todo_name: todo.name,
        })
    }

    /// `sendWorkflowTaskToTodo`
    ///
    /// # Errors
    /// See [`remove_from_workflow`](Self::remove_from_workflow). Also when the task does not move.
    pub async fn send_task_to_todo(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task: &LinkEndSelector,
    ) -> Result<SentBackTask> {
        let SendBack {
            workflow,
            on_board,
            todo,
        } = self.resolve_send_back(home_project_id, workflow_id, task)?;
        let project_id = &on_board.project_id;
        let task_id = &on_board.task.id;
        let project_path = self.app.projects.context_path(project_id)?;
        let reason = format!("Sent back to To Do in {}", workflow.title);
        let database = self.database(project_id)?.keep();
        let moved = self.app.moves.move_task(TaskMove {
            project_id,
            project_path: project_path.as_deref(),
            task_id,
            to_swimlane_id: &todo.id,
            origin: WorkflowMoveOrigin::Agent,
            reason: &reason,
            from_turn_end_group: false,
            sent_back_in: Some(workflow_id),
        });
        moved.await?;
        let members = self.members_by_id(home_project_id, workflow_id)?;
        let home = self.database(home_project_id)?;
        let links = self.links_in(&home).list_blockers_of(task_id)?;
        let waits_for =
            self.blockers_not_done(&members, links.iter().map(|link| &link.blocker_task_id));
        self.wake_engine(None);
        self.notify_changed(home_project_id, workflow_id);
        let task = self.tasks_in(&*database.again()?).get_by_id(task_id)?;
        // The refusal stands for a task that was deleted while it moved.
        Ok(SentBackTask {
            task: task.ok_or_else(|| gone(&on_board))?,
            waits_for,
        })
    }

    /// `deleteWorkflow`: its tasks stay on their boards. A done task keeps its place in the workflow's history.
    ///
    /// # Errors
    /// When there is no such workflow, or a database fails.
    pub fn delete_workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<DeletedWorkflow> {
        let workflow = self.require_workflow(home_project_id, workflow_id)?;
        let mut released = Vec::new();
        if workflow.state != WorkflowState::Draft {
            let read = self.read_workflow_tasks(home_project_id, workflow_id)?;
            for hidden in &read.hidden_tasks {
                self.tasks_in(&*self.database(&hidden.project_id)?)
                    .set_workflow_membership(&hidden.task.id, None)?;
            }
            for WorkflowTask { project_id, task } in read.tasks {
                let columns = self.safe_columns(&project_id);
                if is_done(&task, &columns) {
                    continue;
                }
                self.tasks_in(&*self.database(&project_id)?)
                    .set_workflow_membership(&task.id, None)?;
                let other_project = if project_id == home_project_id {
                    None
                } else {
                    Some(self.project_name_or_id(&project_id)?)
                };
                released.push(ReleasedWorkflowTask {
                    never_started: self.is_never_started(&project_id, &task, &columns),
                    task_id: task.id,
                    display_id: task.display_id,
                    other_project,
                    project_id: project_id.clone(),
                });
                self.announce_board_change(&project_id);
            }
        }
        self.workflows_in(&*self.database(home_project_id)?)
            .delete(workflow_id)?;
        self.recovery().cancel_workflow(workflow_id);
        if let Some(workflows) = self.this.upgrade() {
            let workflow_id = workflow_id.to_owned();
            // The original reports a failure of this as `delete_end_agent`. Here it has none.
            self.detach(async move { workflows.end_agent(&workflow_id).await });
        }
        self.notify_changed(home_project_id, workflow_id);
        Ok(DeletedWorkflow { workflow, released })
    }

    /// `deleteNeverStartedTasks`: deletes the tasks a deleted workflow left that no agent worked on.
    pub async fn delete_never_started(
        &self,
        released: Vec<ReleasedWorkflowTask>,
    ) -> NeverStartedDeletion {
        let mut result = NeverStartedDeletion::default();
        let mut attempted: IndexMap<String, Vec<String>> = IndexMap::new();
        for entry in released {
            if !entry.never_started {
                result.kept.push(entry);
                continue;
            }
            let outcome = self.delete_one_never_started(&entry).await;
            if !matches!(outcome, Ok(false)) {
                let on_board = attempted.entry(entry.project_id.clone()).or_default();
                on_board.push(entry.task_id.clone());
            }
            match outcome {
                Ok(true) => result.deleted.push(entry),
                Ok(false) => result.kept.push(entry),
                Err(error) => {
                    tracing::error!(
                        "[WORKFLOW] Could not delete task {}, which never started: {error}",
                        first_eight(&entry.task_id)
                    );
                    result.failed.push(FailedDeletion {
                        task: entry,
                        reason: error.to_string(),
                    });
                }
            }
        }
        for (project_id, task_ids) in &attempted {
            self.app.notices.tasks_deleted(project_id, task_ids);
            self.announce_board_change(project_id);
        }
        result
    }

    async fn delete_one_never_started(&self, entry: &ReleasedWorkflowTask) -> Result<bool> {
        let project_id = &entry.project_id;
        let project_path = self.app.projects.context_path(project_id)?;
        let is_untouched = |task: &Task| {
            given(task.workflow_id.as_ref()).is_none()
                && self.is_never_started(project_id, task, &self.safe_columns(project_id))
        };
        let removals = &self.app.task_removals;
        removals
            .delete(
                project_id,
                project_path.as_deref(),
                &entry.task_id,
                &is_untouched,
            )
            .await
    }

    /// `renameWorkflow`
    ///
    /// # Errors
    /// See [`delete_workflow`](Self::delete_workflow).
    pub fn rename_workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        title: &str,
    ) -> Result<Workflow> {
        self.require_workflow(home_project_id, workflow_id)?;
        let database = self.database(home_project_id)?;
        let renamed = self.workflows_in(&database).rename(workflow_id, title)?;
        self.notify_changed(home_project_id, workflow_id);
        self.announce_workflow_boards(home_project_id, workflow_id)?;
        Ok(renamed)
    }

    /// `resolveWorkflow`: by its id, or by a title that only one has.
    ///
    /// # Errors
    /// When no workflow or more than one has the title, or the database fails.
    pub fn resolve_workflow(&self, home_project_id: &str, selector: &str) -> Result<Workflow> {
        let database = self.database(home_project_id)?;
        let repository = self.workflows_in(&database);
        if let Some(workflow) = repository.get_by_id(js::trim(selector))? {
            return Ok(workflow);
        }
        let wanted = workflow_title_key(selector);
        let mut matches = repository.list_all()?;
        matches.retain(|workflow| workflow_title_key(&workflow.title) == wanted);
        if matches.len() > 1 {
            return Err(WorkflowError::request(format!(
                "More than one workflow is named \"{selector}\". Use its id."
            )));
        }
        matches.pop().ok_or_else(|| {
            WorkflowError::request(format!(
                "{} List them with kangentic_list_workflows.",
                refusals::not_found(selector).english()
            ))
        })
    }
}

/// The task was deleted while it was changed.
fn gone(on_board: &ResolvedTask) -> WorkflowError {
    WorkflowError::request(format!("No task \"{}\" on that board.", on_board.label()))
}
