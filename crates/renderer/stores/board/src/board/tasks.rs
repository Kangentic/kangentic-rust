//! The tasks on the board: making, changing, moving and deleting them.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;

use futures_util::future::try_join;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::{
    RunGroup, anchor_to_raw_position, run_drop_at, sort_by_run_order,
};
use kangentic_shared_types::{
    BoardArchivedPreview, GitPendingChangesInput, Number, Swimlane, SwimlaneRole, Task,
    TaskCreateInput, TaskMoveInput, TaskSetRuntimeOverrideInput, TaskSetRuntimeOverrideResult,
    TaskSetRuntimeOverrideResultOkMode, TaskUpdateInput,
};

use super::Board;
use super::lane_pins::LanePin;
use super::state::{BoardState, PendingMoveConfirm};
use crate::flow::Running;
use crate::sessions::remove_sessions_of_tasks;
use crate::window::{InProject, Toast, ToastTask, ToastVariant};
use crate::{Rows, Shared, rows};

/// The number of the newest move of each task. What an older one brings back is out of date.
pub(super) type MoveGenerations = RefCell<HashMap<String, u64>>;

pub(super) fn by_position(left: &Task, right: &Task) -> Ordering {
    // Adding 0 makes -0 the same as 0, as it is in JavaScript.
    (left.position.get() + 0.0).total_cmp(&(right.position.get() + 0.0))
}

pub(super) fn has_role(lane: Option<&Swimlane>, role: SwimlaneRole) -> bool {
    lane.is_some_and(|lane| lane.role.as_ref().is_some_and(|known| *known == role))
}

fn end_of_column<'a>(tasks: impl Iterator<Item = &'a Shared<Task>>) -> Number {
    let highest = tasks.fold(-1.0, |highest: f64, task| highest.max(task.position.get()));
    Number::new(highest + 1.0)
}

fn filled(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}

fn replace_task(tasks: &mut Rows<Task>, row: &Shared<Task>) {
    tasks.change(|tasks| {
        for task in tasks.iter_mut().filter(|task| task.id == row.id) {
            *task = row.clone();
        }
    });
}

/// What a drop in a column with an agent limit comes to.
enum RunOrderMove {
    Unmoved,
    Moved {
        /// Where the main process puts it. `None` is the end.
        target_position: Option<Number>,
        positions: HashMap<String, Number>,
    },
}

/// Such a column draws its cards by who runs, not by position, so a drop is worked out in the drawn order.
fn move_in_run_order(
    lane_tasks: impl Iterator<Item = Shared<Task>>,
    task_id: &str,
    over_id: &str,
    group_of: &dyn Fn(&str) -> RunGroup,
) -> Option<RunOrderMove> {
    let lane_tasks: Vec<Shared<Task>> = lane_tasks.collect();
    let drawn: Vec<&Task> = sort_by_run_order(lane_tasks.iter().map(|task| &**task), group_of);
    let drawn_index = drawn.iter().position(|task| task.id == task_id)?;
    let over_index = drawn.iter().position(|task| task.id == over_id)?;
    let moved = drawn[drawn_index];
    let others: Vec<&Task> = drawn
        .iter()
        .copied()
        .filter(|task| task.id != task_id)
        .collect();
    let drop = run_drop_at(&others, group_of, over_index, group_of(task_id));
    if drop.slot == drawn_index {
        return Some(RunOrderMove::Unmoved);
    }
    let target_position = anchor_to_raw_position(&others, &drop.anchor, Some(moved.position));
    let landed = target_position.unwrap_or_else(|| end_of_column(lane_tasks.iter()));
    let one = Number::from(1);
    let mut positions = HashMap::from([(task_id.to_owned(), landed)]);
    for task in others {
        let closed_up = if task.position > moved.position {
            task.position - one
        } else {
            task.position
        };
        let position = if closed_up >= landed {
            closed_up + one
        } else {
            closed_up
        };
        positions.insert(task.id.clone(), position);
    }
    Some(RunOrderMove::Moved {
        target_position,
        positions,
    })
}

impl BoardState {
    /// The tasks of a column, first to last.
    #[must_use]
    pub fn tasks_by_swimlane(&self, swimlane_id: &str) -> Vec<Shared<Task>> {
        let mut tasks: Vec<Shared<Task>> = self.in_lane(swimlane_id).cloned().collect();
        tasks.sort_by(|left, right| by_position(left, right));
        tasks
    }

    fn in_lane(&self, swimlane_id: &str) -> impl Iterator<Item = &Shared<Task>> {
        self.tasks
            .iter()
            .filter(move |task| task.swimlane_id == swimlane_id)
    }

    pub fn update_attachment_count(&mut self, task_id: &str, delta: i32) {
        self.tasks.change(|tasks| {
            for task in tasks.iter_mut().filter(|task| task.id == task_id) {
                *task = task.with(|task| {
                    let count = task.attachment_count + Number::from(delta);
                    task.attachment_count = Number::new(count.get().max(0.0));
                });
            }
        });
    }

    /// Shows a move before the database says so, and pins the card there.
    fn show_move(&mut self, input: &TaskMoveInput, leaves_for_done: bool) {
        let Some(index) = self.tasks.iter().position(|task| task.id == input.task_id) else {
            return;
        };
        if leaves_for_done {
            self.tasks
                .change(|tasks| tasks.retain(|task| task.id != input.task_id));
            return;
        }
        let previous = self.tasks[index].clone();
        let target_id = &input.target_swimlane_id;
        let position = input
            .target_position
            .unwrap_or_else(|| end_of_column(self.in_lane(target_id)));
        let is_same_lane = previous.swimlane_id == *target_id;
        let one = Number::from(1);
        self.tasks.change(|tasks| {
            for (at, task) in tasks.iter_mut().enumerate() {
                if at == index {
                    *task = task.with(|task| {
                        task.swimlane_id.clone_from(target_id);
                        task.position = position;
                    });
                } else if is_same_lane {
                    // The siblings keep their places. A move within a column goes through the reorder.
                } else if task.swimlane_id == previous.swimlane_id
                    && task.position > previous.position
                {
                    *task = task.with(|task| task.position -= one);
                } else if task.swimlane_id == *target_id && task.position >= position {
                    *task = task.with(|task| task.position += one);
                }
            }
        });
        if !is_same_lane {
            self.pin_task_lane(
                &input.task_id,
                LanePin {
                    lane_id: target_id.clone(),
                    from_lane_id: previous.swimlane_id.clone(),
                    from_updated_at: previous.updated_at.clone(),
                },
            );
        }
    }
}

/// A move that is under way.
struct Move {
    input: TaskMoveInput,
    generation: u64,
    /// The project it was made in.
    project_id: Option<String>,
    /// The task's row before the move.
    previous: Option<Shared<Task>>,
    /// Whether the card changed columns and the new one starts an agent.
    starts_agent: bool,
}

impl Move {
    fn previous_session_id(&self) -> Option<&str> {
        self.previous.as_ref()?.session_id.as_deref()
    }
}

impl Board {
    fn claim_move_generation(&self, task_id: &str) -> u64 {
        let mut generations = self.0.moves.borrow_mut();
        let generation = generations.entry(task_id.to_owned()).or_default();
        *generation += 1;
        *generation
    }

    fn is_superseded(&self, task_id: &str, generation: u64) -> bool {
        self.0.moves.borrow().get(task_id) != Some(&generation)
    }

    pub fn create_task(
        &self,
        input: TaskCreateInput,
    ) -> Running<Result<Shared<Task>, CaughtError>> {
        let board = self.clone();
        self.start(async move {
            let window = board.window();
            let project_id = window.current_project_id();
            let task = Shared::new(window.create_task(&input, project_id.as_deref()).await?);
            board.set(|state| state.tasks.change(|tasks| tasks.push(task.clone())));
            if !window.is_first_run_over() {
                window.end_first_run();
            }
            Ok(task)
        })
    }

    pub fn update_task(
        &self,
        input: TaskUpdateInput,
    ) -> Running<Result<Shared<Task>, CaughtError>> {
        let board = self.clone();
        self.start(async move {
            let window = board.window();
            let project_id = window.current_project_id();
            let task = Shared::new(window.update_task(&input, project_id.as_deref()).await?);
            board.set(|state| {
                replace_task(&mut state.tasks, &task);
                replace_task(&mut state.archived_tasks, &task);
            });
            Ok(task)
        })
    }

    /// Changes the model or the effort of one task. The user hears of it when that does not work.
    pub fn set_task_runtime_override(
        &self,
        input: TaskSetRuntimeOverrideInput,
    ) -> Running<Result<TaskSetRuntimeOverrideResult, CaughtError>> {
        let board = self.clone();
        self.start(async move {
            let before = board.get();
            let previous = before.tasks.iter().find(|task| task.id == input.task_id);
            let put_back = || {
                if let Some(previous) = previous {
                    board.set(|state| replace_task(&mut state.tasks, previous));
                }
            };
            board.set(|state| {
                state.tasks.change(|tasks| {
                    for task in tasks.iter_mut().filter(|task| task.id == input.task_id) {
                        *task = task.with(|task| {
                            if let Some(model) = &input.model {
                                task.model_override.clone_from(model);
                            }
                            if let Some(effort) = &input.effort {
                                task.effort_override.clone_from(effort);
                            }
                        });
                    }
                });
            });
            let window = board.window();
            let project_id = window.current_project_id();
            let answer = window
                .set_runtime_override(&input, project_id.as_deref())
                .await;
            match &answer {
                Err(error) => {
                    put_back();
                    window.toast_failure(t!("Couldn't apply model or effort"), error, None);
                }
                Ok(TaskSetRuntimeOverrideResult::Failed { reason, .. }) => {
                    // It was saved, and only the agent that runs did not take it up.
                    let is_saved = reason.starts_with("suspend failed")
                        || reason.starts_with("respawn failed")
                        || reason == "respawn aborted";
                    if is_saved {
                        window.add_toast(Toast::new(
                            ToastVariant::Info,
                            t!("Model change saved"),
                            t!("The running agent picks it up the next time it resumes."),
                        ));
                    } else {
                        put_back();
                        window.add_toast(Toast::new(
                            ToastVariant::Error,
                            t!("Couldn't apply model or effort"),
                            window.as_sentence(reason),
                        ));
                    }
                }
                Ok(TaskSetRuntimeOverrideResult::Ok { mode, .. }) => {
                    if *mode == TaskSetRuntimeOverrideResultOkMode::Restart {
                        board.load_board().await;
                    }
                }
            }
            answer
        })
    }

    /// Deletes a task for good. It leaves the board at once, and comes back when that fails.
    pub fn delete_task(&self, task_id: &str) -> Running<Result<(), CaughtError>> {
        let (board, task_id) = (self.clone(), task_id.to_owned());
        self.start(async move {
            let before = board.get();
            let archive_before = before.snapshot_archive();
            board.set(|state| {
                state
                    .tasks
                    .change(|tasks| tasks.retain(|task| task.id != task_id));
                state.delete_from_archive(&task_id);
            });
            board
                .sessions()
                .set(|state| remove_sessions_of_tasks(state, |of_task| of_task == task_id));
            let window = board.window();
            let project_id = window.current_project_id();
            let deleted = window.delete_task(&task_id, project_id.as_deref()).await;
            if let Err(error) = &deleted {
                board.set(|state| {
                    state.tasks = before.tasks.clone();
                    state.restore_archive(&archive_before);
                });
                window.toast_failure(t!("Couldn't delete task"), error, None);
            }
            deleted
        })
    }

    /// Moves a task to a column, and says whether that worked. The card shows there at once.
    ///
    /// `skip_confirmation` moves it to To Do without asking about work that would be lost. A move that has to
    /// ask first counts as one that worked.
    pub fn move_task(
        &self,
        input: TaskMoveInput,
        skip_confirmation: bool,
        project: InProject,
    ) -> Running<bool> {
        let board = self.clone();
        self.start(async move { board.run_move(input, skip_confirmation, project).await })
    }

    /// Whether another project is open than the one a move was made in.
    fn has_left(&self, project_id: Option<&str>) -> bool {
        project_id.is_some() && !self.is_open(project_id)
    }

    async fn run_move(
        &self,
        input: TaskMoveInput,
        skip_confirmation: bool,
        project: InProject,
    ) -> bool {
        let window = self.window();
        let project_id = self.project_id(project);
        let state = self.get();
        let previous = state
            .tasks
            .iter()
            .find(|task| task.id == input.task_id)
            .cloned();
        let target_id = input.target_swimlane_id.as_str();
        if let Some(previous) = &previous
            && let Some(refusal) = window.refused_board_move(previous, target_id, &state.swimlanes)
        {
            if !self.has_left(project_id.as_deref()) {
                self.load_board().await;
            }
            window.show_workflow_refusal(previous, &refusal);
            return false;
        }

        let target = self.swimlane(target_id);
        let target = target.as_deref();
        let is_column_change = previous
            .as_ref()
            .is_none_or(|previous| previous.swimlane_id != target_id);
        // To Do on another board is no reset: the main process keeps the worktree and the branch.
        let from = previous
            .as_ref()
            .and_then(|task| self.swimlane(&task.swimlane_id));
        let resets =
            has_role(target, SwimlaneRole::Todo) && !has_role(from.as_deref(), SwimlaneRole::Todo);
        let leaves_for_done = is_column_change && has_role(target, SwimlaneRole::Done);
        if leaves_for_done {
            self.set(|state| state.add_completing_task_id(&input.task_id));
        }
        self.set(|state| state.show_move(&input, leaves_for_done));

        if resets
            && !skip_confirmation
            && let Some(previous) = &previous
            && self.asks_about_changes(&input, previous).await
        {
            return true;
        }

        let generation = self.claim_move_generation(&input.task_id);
        let starts_agent = is_column_change && target.is_some_and(|target| target.auto_spawn);
        let moving = Move {
            input,
            generation,
            project_id,
            previous,
            starts_agent,
        };
        self.expect_agent(&moving, target);
        if resets {
            self.sessions().set(|state| {
                let task_id = &moving.input.task_id;
                remove_sessions_of_tasks(state, |of_task| of_task == task_id);
                state.spawn_progress.change(|progress| {
                    progress.shift_remove(task_id);
                });
                state.pending_command_label.change(|labels| {
                    labels.shift_remove(task_id);
                });
            });
        }

        let moved = self.save_move(&moving).await;
        if leaves_for_done {
            self.set(|state| state.remove_completing_task_id(&moving.input.task_id));
        }
        moved
    }

    /// Asks before a move to To Do, when the task's worktree holds work. Asks as well when nobody can tell.
    async fn asks_about_changes(&self, input: &TaskMoveInput, previous: &Task) -> bool {
        let worktree_path = filled(previous.worktree_path.as_ref());
        if worktree_path.is_none() && filled(previous.branch_name.as_ref()).is_none() {
            return false;
        }
        let project_path = self.window().current_project().map(|project| project.path);
        let Some(check_path) = worktree_path.or_else(|| filled(project_path.as_ref())) else {
            return false;
        };
        let question = GitPendingChangesInput {
            check_path: check_path.to_owned(),
            task_id: Some(input.task_id.clone()),
            auto_cleanup: None,
            pr_number: None,
            pr_state: None,
            pr_head_shas: None,
            pr_url: None,
        };
        let (uncommitted_file_count, unpushed_commit_count) =
            match self.window().check_pending_changes(&question).await {
                Ok(changes) if !changes.has_pending_changes => return false,
                Ok(changes) => (
                    changes.uncommitted_file_count,
                    changes.unpushed_commit_count,
                ),
                Err(_) => (Number::ZERO, Number::ZERO),
            };
        self.set(|state| {
            state.enqueue_move_confirm(PendingMoveConfirm {
                input: input.clone(),
                uncommitted_file_count,
                unpushed_commit_count,
                task_title: previous.title.clone(),
                has_worktree: worktree_path.is_some(),
            });
        });
        true
    }

    /// Shows on the card what the column's agent is about to do.
    fn expect_agent(&self, moving: &Move, target: Option<&Swimlane>) {
        if !moving.starts_agent {
            return;
        }
        let task_id = &moving.input.task_id;
        let command = target.and_then(|target| target.auto_command.as_deref());
        if let Some(command) = command.map(js::trim).filter(|command| !command.is_empty()) {
            self.window().set_pending_command_label(task_id, command);
        }
        if moving.previous_session_id().is_none_or(str::is_empty) {
            self.window()
                .set_spawn_progress(task_id, Some(&t!("Initializing...")));
        }
    }

    async fn save_move(&self, moving: &Move) -> bool {
        match self.send_move(moving).await {
            Ok(None) => true,
            Ok(Some((tasks, archive))) => {
                let tasks = rows(tasks);
                self.set(|state| {
                    state.apply_task_list(tasks.clone());
                    state.apply_archive_payload(archive);
                });
                self.follow_agent(moving, &tasks);
                true
            }
            Err(error) => {
                if self.is_superseded(&moving.input.task_id, moving.generation) {
                    return true;
                }
                self.undo_move(moving, &error).await;
                false
            }
        }
    }

    /// Sends the move, and gives back what the database holds then. `None` when that shows nowhere: a newer
    /// move of the task is under way, or another project is open.
    async fn send_move(
        &self,
        moving: &Move,
    ) -> Result<Option<(Vec<Task>, BoardArchivedPreview)>, CaughtError> {
        let window = self.window();
        window
            .move_task(&moving.input, moving.project_id.as_deref())
            .await?;
        if self.is_out_of_date(moving) {
            return Ok(None);
        }
        let answer = try_join(window.list_tasks(), self.fetch_archived_reconcile()).await?;
        Ok((!self.is_out_of_date(moving)).then_some(answer))
    }

    fn is_out_of_date(&self, moving: &Move) -> bool {
        if self.is_superseded(&moving.input.task_id, moving.generation) {
            return true;
        }
        let has_left = self.has_left(moving.project_id.as_deref());
        if has_left {
            self.invalidate(moving.project_id.as_deref());
        }
        has_left
    }

    /// Shows the agent the move started, if there is one.
    fn follow_agent(&self, moving: &Move, tasks: &[Shared<Task>]) {
        let window = self.window();
        let task_id = &moving.input.task_id;
        let previous_session_id = moving.previous_session_id();
        let started = tasks
            .iter()
            .find(|task| task.id == *task_id)
            .and_then(|task| {
                let session_id = filled(task.session_id.as_ref())?;
                (Some(session_id) != previous_session_id).then_some((task, session_id))
            });
        if let Some((task, session_id)) = started {
            self.sessions()
                .set(|state| state.active_session_id = Some(session_id.to_owned()));
            window.set_spawn_progress(task_id, None);
            let title = if previous_session_id.is_some() {
                t!("Agent resumed")
            } else {
                t!("Agent started")
            };
            let message = t!("\"{taskTitle}\" is running.", taskTitle = &task.title);
            window.add_toast(
                Toast::new(ToastVariant::Success, title, message)
                    .opening(ToastTask::new(moving.project_id.clone(), task_id)),
            );
        } else if moving.starts_agent {
            window.clear_pending_command_label(task_id);
            window.set_spawn_progress(task_id, None);
        }
    }

    async fn undo_move(&self, moving: &Move, error: &CaughtError) {
        let window = self.window();
        let input = &moving.input;
        window.report_failure("board", "move", error);
        self.set(|state| state.drop_task_lane_pin(&input.task_id, &input.target_swimlane_id));
        window.clear_pending_command_label(&input.task_id);
        window.set_spawn_progress(&input.task_id, None);
        if self.has_left(moving.project_id.as_deref()) {
            self.invalidate(moving.project_id.as_deref());
        } else {
            self.load_board().await;
        }
        let message = window.describe_error(error);
        if let Some(previous) = &moving.previous
            && window.is_workflow_lock_message(&message, previous)
        {
            window.show_workflow_refusal(previous, &message);
            return;
        }
        window.toast_failure(t!("Couldn't move task"), error, None);
    }

    /// Moves a card within its column. `group_of` is there for a column with an agent limit, and says which
    /// part of it a card is drawn in.
    pub fn reorder_task_in_column(
        &self,
        task_id: &str,
        swimlane_id: &str,
        active_id: &str,
        over_id: &str,
        group_of: Option<&dyn Fn(&str) -> RunGroup>,
    ) -> Running<()> {
        if active_id == over_id {
            return self.start(async {});
        }
        let state = self.get();
        let in_run_order = group_of.and_then(|group_of| {
            move_in_run_order(
                state.in_lane(swimlane_id).cloned(),
                task_id,
                over_id,
                group_of,
            )
        });
        if matches!(in_run_order, Some(RunOrderMove::Unmoved)) {
            return self.start(async {});
        }
        let project_id = self.window().current_project_id();
        let generation = self.claim_move_generation(task_id);

        let mut lane = state.tasks_by_swimlane(swimlane_id);
        let index_of = |id: &str| lane.iter().position(|task| task.id == id);
        let (Some(from), Some(to)) = (index_of(active_id), index_of(over_id)) else {
            return self.load_board();
        };
        let (target_position, positions) = if let Some(RunOrderMove::Moved {
            target_position,
            positions,
        }) = in_run_order
        {
            (target_position, positions)
        } else {
            let moved = lane.remove(from);
            lane.insert(to, moved);
            let positions = lane
                .iter()
                .enumerate()
                .map(|(index, task)| (task.id.clone(), Number::from(index)))
                .collect();
            (Some(Number::from(to)), positions)
        };
        self.set(|state| {
            state.tasks.change(|tasks| {
                for task in tasks.iter_mut() {
                    if let Some(position) = positions.get(&task.id) {
                        *task = task.with(|task| task.position = *position);
                    }
                }
            });
        });
        let input = TaskMoveInput {
            task_id: task_id.to_owned(),
            target_swimlane_id: swimlane_id.to_owned(),
            target_position,
        };
        let board = self.clone();
        self.start(async move {
            let saved = board
                .send_reorder(&input, project_id.as_deref(), generation)
                .await;
            if board.is_superseded(&input.task_id, generation) {
                return;
            }
            match saved {
                Ok(tasks) => {
                    if let Some(tasks) = tasks {
                        board.set(|state| state.apply_task_list(rows(tasks)));
                    }
                }
                Err(error) => {
                    let window = board.window();
                    window.report_failure("board", "reorder", &error);
                    board.load_board().await;
                    window.toast_failure(t!("Couldn't reorder task"), &error, None);
                }
            }
        })
    }

    async fn send_reorder(
        &self,
        input: &TaskMoveInput,
        project_id: Option<&str>,
        generation: u64,
    ) -> Result<Option<Vec<Task>>, CaughtError> {
        self.window().move_task(input, project_id).await?;
        if self.is_superseded(&input.task_id, generation) {
            return Ok(None);
        }
        self.window().list_tasks().await.map(Some)
    }
}
