//! The tasks in Done. The board holds the newest few, and all of them once a screen asked.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use futures_util::FutureExt as _;
use futures_util::future::{self, LocalBoxFuture, try_join};
use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_content::board::restore_lane_order::restored_lane_order;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BoardArchivedPreview, Number, Swimlane, SwimlaneRole, Task, TaskBulkDeleteProgress,
    TaskUnarchiveInput,
};

use super::Board;
use super::state::BoardState;
use super::structural_sharing::{keep_if_same_json, share_tasks};
use super::tasks::{by_position, has_role};
use crate::flow::Running;
use crate::sessions::remove_sessions_of_tasks;
use crate::window::{Toast, ToastTask, ToastVariant};
use crate::{Rows, Shared, rows};

/// How many tasks in Done the board loads by itself.
pub const ARCHIVED_PREVIEW_LIMIT: u32 = 15;

type LoadWork = future::Shared<LocalBoxFuture<'static, Result<(), CaughtError>>>;

/// The load of the whole archive that is under way.
#[derive(Default)]
pub(super) struct ArchiveLoad {
    current: RefCell<Option<CurrentLoad>>,
    loads: Cell<u64>,
}

struct CurrentLoad {
    number: u64,
    project_id: Option<String>,
    work: LoadWork,
}

/// The archive as it was before a change that may fail.
#[derive(Debug, Clone)]
pub struct HeldArchive {
    pub archived_tasks: Rows<Task>,
    pub archived_total_count: Number,
    pub older_label_counts: Shared<Vec<(String, Number)>>,
    pub older_count_by_board: Shared<IndexMap<String, Number>>,
    pub archived_fully_loaded: bool,
}

/// So many less, and never below zero.
fn fewer(count: Number, by: usize) -> Number {
    Number::new((count - Number::from(by)).get().max(0.0))
}

impl BoardState {
    /// Takes in a list of tasks in Done.
    pub fn apply_archive_payload(&mut self, payload: BoardArchivedPreview) {
        self.archived_tasks = Shared::new(share_tasks(&self.archived_tasks, rows(payload.tasks)));
        self.archived_total_count = payload.total_count;
        self.older_label_counts =
            keep_if_same_json(&self.older_label_counts, payload.older_label_counts);
        self.older_count_by_board =
            keep_if_same_json(&self.older_count_by_board, payload.older_count_by_board);
    }

    #[must_use]
    pub fn snapshot_archive(&self) -> HeldArchive {
        HeldArchive {
            archived_tasks: self.archived_tasks.clone(),
            archived_total_count: self.archived_total_count,
            older_label_counts: self.older_label_counts.clone(),
            older_count_by_board: self.older_count_by_board.clone(),
            archived_fully_loaded: self.archived_fully_loaded,
        }
    }

    /// Puts the archive back, unless the whole of it arrived after a snapshot of a part.
    pub fn restore_archive(&mut self, snapshot: &HeldArchive) {
        if self.archived_fully_loaded && !snapshot.archived_fully_loaded {
            return;
        }
        let snapshot = snapshot.clone();
        self.archived_tasks = snapshot.archived_tasks;
        self.archived_total_count = snapshot.archived_total_count;
        self.older_label_counts = snapshot.older_label_counts;
        self.older_count_by_board = snapshot.older_count_by_board;
        self.archived_fully_loaded = snapshot.archived_fully_loaded;
    }

    /// A screen that shows every task in Done opened.
    pub fn acquire_archive_view(&mut self) {
        self.archive_viewers += 1;
    }

    pub fn release_archive_view(&mut self) {
        self.archive_viewers = self.archive_viewers.saturating_sub(1);
    }

    fn take_out_of_archive(&mut self, leaves: impl Fn(&str) -> bool) {
        let before = self.archived_tasks.len();
        self.archived_tasks
            .change(|tasks| tasks.retain(|task| !leaves(&task.id)));
        self.archived_total_count = fewer(
            self.archived_total_count,
            before - self.archived_tasks.len(),
        );
    }

    /// Takes one task out. The count goes down by one even when the task is not loaded.
    fn restore_from_archive(&mut self, task_id: &str) {
        self.archived_tasks
            .change(|tasks| tasks.retain(|task| task.id != task_id));
        self.archived_total_count = fewer(self.archived_total_count, 1);
    }

    /// Takes one task out. The count goes down only when the task is loaded.
    pub(super) fn delete_from_archive(&mut self, task_id: &str) {
        if self.archived_tasks.iter().any(|task| task.id == task_id) {
            self.archived_total_count = fewer(self.archived_total_count, 1);
        }
        self.archived_tasks
            .change(|tasks| tasks.retain(|task| task.id != task_id));
    }
}

fn restored_task_message(title: &str, column: Option<&Swimlane>) -> String {
    match column.filter(|column| !column.name.is_empty()) {
        Some(column) => t!(
            "\"{taskTitle}\" is back in {columnName}.",
            taskTitle = title,
            columnName = &column.name
        ),
        None => t!("\"{taskTitle}\" is back on the board.", taskTitle = title),
    }
}

fn restored_tasks_message(count: usize, column: Option<&Swimlane>) -> String {
    match column.filter(|column| !column.name.is_empty()) {
        Some(column) => t!(
            "{taskCount, plural, one {# task is back in {columnName}.} other {# tasks are back in {columnName}.}}",
            taskCount = count,
            columnName = &column.name
        ),
        None => t!(
            "{taskCount, plural, one {# task is back on the board.} other {# tasks are back on the board.}}",
            taskCount = count
        ),
    }
}

impl Board {
    /// The newest tasks in Done, or all of them once the board holds all: also when that comes true while the
    /// newest are read.
    pub(super) fn fetch_archived_reconcile(
        &self,
    ) -> Running<Result<BoardArchivedPreview, CaughtError>> {
        let board = self.clone();
        self.start(async move {
            if !board.get().archived_fully_loaded {
                let preview = board
                    .window()
                    .list_archived_preview(ARCHIVED_PREVIEW_LIMIT)
                    .await?;
                if !board.get().archived_fully_loaded {
                    return Ok(preview);
                }
            }
            let tasks = board.window().list_archived_tasks().await?;
            Ok(whole_archive(tasks))
        })
    }

    /// Loads every task in Done. A second call for the same project waits for the first.
    pub fn load_archived_tasks(&self) -> Running<Result<(), CaughtError>> {
        let project_id = self.window().current_project_id();
        let load = &self.0.archive_load;
        let under_way = load
            .current
            .borrow()
            .as_ref()
            .filter(|current| current.project_id == project_id)
            .map(|current| current.work.clone());
        if let Some(work) = under_way {
            return self.start(work);
        }

        let number = load.loads.get() + 1;
        load.loads.set(number);
        let answer = self.window().list_archived_tasks();
        let (board, asked_for) = (self.clone(), project_id.clone());
        let work = async move {
            let answer = answer.await;
            let result = answer.map(|tasks| {
                if board.is_open(asked_for.as_deref()) {
                    board.set(|state| {
                        state.apply_archive_payload(whole_archive(tasks));
                        state.archived_fully_loaded = true;
                    });
                }
            });
            let mut current = board.0.archive_load.current.borrow_mut();
            if current
                .as_ref()
                .is_some_and(|current| current.number == number)
            {
                *current = None;
            }
            result
        };
        let work = work.boxed_local().shared();
        load.current.replace(Some(CurrentLoad {
            number,
            project_id,
            work: work.clone(),
        }));
        self.start(work)
    }

    /// Moves a card into Done on the screen. Whoever calls it tells the main process.
    pub fn archive_task(&self, task_id: &str) {
        let now = Timestamp::from_millisecond(self.window().now()).unwrap_or_default();
        self.set(|state| {
            let Some(task) = state.tasks.iter().find(|task| task.id == task_id) else {
                return;
            };
            let archived = task.with(|task| task.archived_at = Some(js::to_iso_string(now)));
            state
                .tasks
                .change(|tasks| tasks.retain(|task| task.id != task_id));
            state
                .archived_tasks
                .change(|tasks| tasks.insert(0, archived));
            state.archived_total_count += Number::from(1);
        });
    }

    fn drop_sessions_of(&self, leaves: impl Fn(&str) -> bool) {
        self.sessions()
            .set(|state| remove_sessions_of_tasks(state, leaves));
    }

    /// Takes a task out of Done, and says whether that worked. The card shows in its column at once.
    pub fn unarchive_task(&self, input: TaskUnarchiveInput) -> Running<bool> {
        let board = self.clone();
        self.start(async move {
            let before = board.get();
            let archive_before = before.snapshot_archive();
            let window = board.window();
            let Some(record) = before
                .archived_tasks
                .iter()
                .find(|task| task.id == input.id)
            else {
                window.add_toast(Toast::new(
                    ToastVariant::Error,
                    t!("Couldn't restore task"),
                    t!("This task is no longer available."),
                ));
                return false;
            };
            let target = board.swimlane(&input.target_swimlane_id);
            let target = target.as_deref();
            if window.refuse_restore_if_locked(record, target) {
                return false;
            }

            board.set(|state| state.show_restored(record, &input));
            if target.is_some_and(|lane| lane.auto_spawn) {
                window.set_spawn_progress(&input.id, Some(&t!("Resuming agent...")));
            }
            let is_to_do = has_role(target, SwimlaneRole::Todo);
            if is_to_do {
                board.drop_sessions_of(|task_id| task_id == input.id);
            }

            let project_id = window.current_project_id();
            let opens = ToastTask::new(project_id.clone(), &input.id);
            let restored = match board.save_unarchive(&input, project_id.as_deref()).await {
                Ok(tasks) => {
                    let done = Toast::new(
                        ToastVariant::Success,
                        t!("Task restored"),
                        restored_task_message(&record.title, target),
                    );
                    window.add_toast(done.opening(opens.clone()));
                    board.follow_resumed_agent(&tasks, &input.id, opens);
                    true
                }
                Err(error) => {
                    window.report_failure("board", "unarchive", &error);
                    board.set(|state| {
                        state.tasks = before.tasks.clone();
                        state.restore_archive(&archive_before);
                    });
                    board.load_board().await;
                    if is_to_do {
                        window.sync_sessions().await;
                    }
                    let message = window.describe_error(&error);
                    if window.is_workflow_lock_message(&message, record) {
                        window.show_workflow_refusal(record, &message);
                    } else {
                        window.toast_failure(t!("Couldn't restore task"), &error, None);
                    }
                    false
                }
            };
            window.set_spawn_progress(&input.id, None);
            restored
        })
    }

    /// Saves it, and takes in what the database holds then.
    async fn save_unarchive(
        &self,
        input: &TaskUnarchiveInput,
        project_id: Option<&str>,
    ) -> Result<Vec<Shared<Task>>, CaughtError> {
        self.window().unarchive_task(input, project_id).await?;
        let (tasks, archive) =
            try_join(self.window().list_tasks(), self.fetch_archived_reconcile()).await?;
        let tasks = rows(tasks);
        self.set(|state| {
            state.apply_task_list(tasks.clone());
            state.apply_archive_payload(archive);
        });
        Ok(tasks)
    }

    fn follow_resumed_agent(
        &self,
        tasks: &[Shared<Task>],
        task_id: &str,
        opens: Option<ToastTask>,
    ) {
        let Some(task) = tasks.iter().find(|task| task.id == task_id) else {
            return;
        };
        let Some(session_id) = task.session_id.clone().filter(|id| !id.is_empty()) else {
            return;
        };
        self.sessions()
            .set(|state| state.active_session_id = Some(session_id));
        let resumed = Toast::new(
            ToastVariant::Success,
            t!("Agent resumed"),
            t!("\"{taskTitle}\" is running.", taskTitle = &task.title),
        );
        self.window().add_toast(resumed.opening(opens));
    }

    /// Deletes a task in Done for good. The user hears of it when that fails.
    pub fn delete_archived_task(&self, task_id: &str) -> Running<()> {
        let (board, task_id) = (self.clone(), task_id.to_owned());
        self.start(async move {
            let archive_before = board.get().snapshot_archive();
            board.set(|state| state.delete_from_archive(&task_id));
            let window = board.window();
            let project_id = window.current_project_id();
            match window.delete_task(&task_id, project_id.as_deref()).await {
                Ok(()) => board.drop_sessions_of(|of_task| of_task == task_id),
                Err(error) => {
                    window.report_failure("board", "archived_delete", &error);
                    board.set(|state| state.restore_archive(&archive_before));
                    window.toast_failure(t!("Couldn't delete task"), &error, None);
                }
            }
        })
    }

    pub fn bulk_delete_archived_tasks(&self, task_ids: Vec<String>) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let archive_before = board.get().snapshot_archive();
            let leaving: HashSet<&str> = task_ids.iter().map(String::as_str).collect();
            board.set(|state| {
                state.take_out_of_archive(|task_id| leaving.contains(task_id));
                state.bulk_delete_progress = Some(Shared::new(TaskBulkDeleteProgress {
                    completed: Number::ZERO,
                    total: Number::from(task_ids.len()),
                    failures: Vec::new(),
                }));
            });
            let window = board.window();
            let shows = board.clone();
            let progress = window.on_bulk_delete_progress(Box::new(move |progress| {
                shows.set(|state| state.bulk_delete_progress = Some(Shared::new(progress)));
            }));
            let project_id = window.current_project_id();
            match window
                .bulk_delete_tasks(&task_ids, project_id.as_deref())
                .await
            {
                Ok(result) => {
                    board.drop_sessions_of(|task_id| leaving.contains(task_id));
                    if !result.failures.is_empty() {
                        window.add_toast(Toast::new(
                            ToastVariant::Error,
                            t!("Some worktrees remain"),
                            t!(
                                "{worktreeCount, plural, one {{failedCount} of # worktree could not be cleaned up.} other {{failedCount} of # worktrees could not be cleaned up.}}",
                                worktreeCount = task_ids.len(),
                                failedCount = result.failures.len()
                            ),
                        ));
                    }
                }
                Err(error) => {
                    window.report_failure("board", "archived_bulk_delete", &error);
                    board.set(|state| state.restore_archive(&archive_before));
                    window.toast_failure(t!("Couldn't delete tasks"), &error, None);
                }
            }
            drop(progress);
            board.set(|state| state.bulk_delete_progress = None);
        })
    }

    pub fn bulk_unarchive_tasks(
        &self,
        task_ids: Vec<String>,
        target_swimlane_id: &str,
    ) -> Running<()> {
        let (board, target_id) = (self.clone(), target_swimlane_id.to_owned());
        self.start(async move {
            let before = board.get();
            let window = board.window();
            let target = board.swimlane(&target_id);
            let leaving: HashSet<&str> = task_ids.iter().map(String::as_str).collect();
            for record in before
                .archived_tasks
                .iter()
                .filter(|task| leaving.contains(task.id.as_str()))
            {
                if window.refuse_restore_if_locked(record, target.as_deref()) {
                    return;
                }
            }
            let archive_before = before.snapshot_archive();
            board.set(|state| state.take_out_of_archive(|task_id| leaving.contains(task_id)));
            let is_to_do = has_role(target.as_deref(), SwimlaneRole::Todo);
            if is_to_do {
                board.drop_sessions_of(|task_id| leaving.contains(task_id));
            }
            match board.save_bulk_unarchive(&task_ids, &target_id).await {
                Ok(()) => {
                    let target = board.swimlane(&target_id);
                    window.add_toast(Toast::new(
                        ToastVariant::Success,
                        t!("Tasks restored"),
                        restored_tasks_message(task_ids.len(), target.as_deref()),
                    ));
                }
                Err(error) => {
                    window.report_failure("board", "bulk_unarchive", &error);
                    board.set(|state| state.restore_archive(&archive_before));
                    board.load_board().await;
                    if is_to_do {
                        window.sync_sessions().await;
                    }
                    window.toast_failure(t!("Couldn't restore tasks"), &error, None);
                }
            }
        })
    }

    async fn save_bulk_unarchive(
        &self,
        task_ids: &[String],
        target_id: &str,
    ) -> Result<(), CaughtError> {
        let window = self.window();
        let project_id = window.current_project_id();
        window
            .bulk_unarchive_tasks(task_ids, target_id, project_id.as_deref())
            .await?;
        let tasks = window.list_tasks().await?;
        self.set(|state| state.apply_task_list(rows(tasks)));
        Ok(())
    }
}

fn whole_archive(tasks: Vec<Task>) -> BoardArchivedPreview {
    BoardArchivedPreview {
        total_count: Number::from(tasks.len()),
        tasks,
        older_label_counts: Vec::new(),
        older_count_by_board: IndexMap::new(),
    }
}

impl BoardState {
    /// Shows a task in the column it comes back to, before the database says so.
    fn show_restored(&mut self, record: &Shared<Task>, input: &TaskUnarchiveInput) {
        let mut lane: Vec<&Shared<Task>> = self
            .tasks
            .iter()
            .filter(|task| task.swimlane_id == input.target_swimlane_id)
            .collect();
        lane.sort_by(|left, right| by_position(left, right));
        let lane_ids: Vec<String> = lane.iter().map(|task| task.id.clone()).collect();
        let positions: HashMap<String, Number> =
            restored_lane_order(&lane_ids, &input.id, input.position)
                .into_iter()
                .enumerate()
                .map(|(index, task_id)| (task_id, Number::from(index)))
                .collect();
        let restored = record.with(|task| {
            task.archived_at = None;
            task.swimlane_id.clone_from(&input.target_swimlane_id);
            task.position = positions
                .get(&input.id)
                .copied()
                .unwrap_or_else(|| Number::from(lane_ids.len()));
        });
        self.tasks.change(|tasks| {
            for task in tasks.iter_mut() {
                if let Some(position) = positions
                    .get(&task.id)
                    .filter(|position| **position != task.position)
                {
                    *task = task.with(|task| task.position = *position);
                }
            }
            tasks.push(restored);
        });
        self.restore_from_archive(&input.id);
    }
}
