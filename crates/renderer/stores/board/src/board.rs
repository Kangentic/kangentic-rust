//! The board of the open project.
//!
//! [`BoardState`] is the state, with the changes that touch nothing else as its own functions. An action
//! that also calls the main process or another store is a function of [`Board`].

mod archived_tasks;
mod automations;
mod columns;
mod completion_gate;
mod config;
mod done_confirm;
mod filter;
mod hydration;
mod lane_pins;
mod move_confirm;
mod move_targets;
mod open_board;
mod state;
mod structural_sharing;
mod task_completion;
mod tasks;

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{
    AutomationRunAgainResult, AutomationWriteInput, BoardArchivedPreview,
    BoardConfigGetShortcutsResultItem, BoardProfile, ColumnAutomation, GitPendingChangesInput,
    GitPendingChangesResult, Swimlane, SwimlaneCreateInput, SwimlaneUpdateInput, Task,
    TaskBulkDeleteProgress, TaskBulkDeleteResult, TaskCreateInput, TaskMoveInput,
    TaskSetRuntimeOverrideInput, TaskSetRuntimeOverrideResult, TaskUnarchiveInput, TaskUpdateInput,
};

pub use archived_tasks::*;
pub use automations::*;
pub use completion_gate::*;
pub use lane_pins::*;
pub use move_targets::*;
pub use open_board::{OpenBoardLists, lanes_on_same_board};
pub use state::*;
pub use structural_sharing::*;

use crate::Shared;
use crate::flow::{Running, start};
use crate::sessions::SessionState;
use crate::store::{Store, Subscription};
use crate::window::{Answer, InProject, Window};

/// What the board actions need besides [`Window`]. The calls to the main process name their function in
/// `window.electronAPI`.
///
/// A `project_id` of `None` is no project, which the main process reads as the one it has open.
pub trait BoardWindow: Window {
    /// `tasks.list`
    fn list_tasks(&self) -> Answer<Vec<Task>>;
    /// `tasks.listArchived`
    fn list_archived_tasks(&self) -> Answer<Vec<Task>>;
    /// `tasks.listArchivedPreview`
    fn list_archived_preview(&self, limit: u32) -> Answer<BoardArchivedPreview>;
    /// `tasks.create`
    fn create_task(&self, input: &TaskCreateInput, project_id: Option<&str>) -> Answer<Task>;
    /// `tasks.update`
    fn update_task(&self, input: &TaskUpdateInput, project_id: Option<&str>) -> Answer<Task>;
    /// `tasks.delete`
    fn delete_task(&self, task_id: &str, project_id: Option<&str>) -> Answer<()>;
    /// `tasks.move`
    fn move_task(&self, input: &TaskMoveInput, project_id: Option<&str>) -> Answer<()>;
    /// `tasks.setRuntimeOverride`
    fn set_runtime_override(
        &self,
        input: &TaskSetRuntimeOverrideInput,
        project_id: Option<&str>,
    ) -> Answer<TaskSetRuntimeOverrideResult>;
    /// `tasks.unarchive`
    fn unarchive_task(&self, input: &TaskUnarchiveInput, project_id: Option<&str>) -> Answer<Task>;
    /// `tasks.bulkDelete`
    fn bulk_delete_tasks(
        &self,
        task_ids: &[String],
        project_id: Option<&str>,
    ) -> Answer<TaskBulkDeleteResult>;
    /// `tasks.onBulkDeleteProgress`
    fn on_bulk_delete_progress(
        &self,
        listener: Box<dyn Fn(TaskBulkDeleteProgress)>,
    ) -> Subscription;
    /// `tasks.bulkUnarchive`
    fn bulk_unarchive_tasks(
        &self,
        task_ids: &[String],
        target_swimlane_id: &str,
        project_id: Option<&str>,
    ) -> Answer<()>;

    /// `swimlanes.list`
    fn list_swimlanes(&self) -> Answer<Vec<Swimlane>>;
    /// `swimlanes.create`
    fn create_swimlane(
        &self,
        input: &SwimlaneCreateInput,
        project_id: Option<&str>,
    ) -> Answer<Swimlane>;
    /// `swimlanes.update`
    fn update_swimlane(
        &self,
        input: &SwimlaneUpdateInput,
        project_id: Option<&str>,
    ) -> Answer<Swimlane>;
    /// `swimlanes.delete`
    fn delete_swimlane(&self, swimlane_id: &str, project_id: Option<&str>) -> Answer<()>;
    /// `swimlanes.reorder`
    fn reorder_swimlanes(&self, swimlane_ids: &[String], project_id: Option<&str>) -> Answer<()>;

    /// `automations.list`
    fn list_automations(&self, project_id: Option<&str>) -> Answer<Vec<ColumnAutomation>>;
    /// `automations.replaceForColumn`
    fn replace_automations_for_column(
        &self,
        swimlane_id: &str,
        automations: &[AutomationWriteInput],
        project_id: Option<&str>,
    ) -> Answer<()>;
    /// `automations.runAgain`
    fn run_automation_again(
        &self,
        automation_id: &str,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Answer<AutomationRunAgainResult>;

    /// `boardConfig.getBoardProfiles`
    fn board_profiles(&self, project_id: Option<&str>) -> Answer<Vec<BoardProfile>>;
    /// `boardConfig.setBoardProfiles`
    fn set_board_profiles(&self, profiles: &[BoardProfile], project_id: Option<&str>)
    -> Answer<()>;
    /// `boardConfig.getShortcuts`
    fn shortcuts(&self) -> Answer<Vec<BoardConfigGetShortcutsResultItem>>;
    /// `boardConfig.getLastWarnings`
    fn last_config_warnings(&self, project_id: &str) -> Answer<Vec<String>>;
    /// `boardConfig.apply`
    fn apply_board_config(&self, project_id: &str) -> Answer<Vec<String>>;

    /// `git.checkPendingChanges`
    fn check_pending_changes(
        &self,
        input: &GitPendingChangesInput,
    ) -> Answer<GitPendingChangesResult>;
    /// `analytics.trackFeatureUsed`
    fn track_feature_used(&self, feature: &'static str);

    /// `openProject` of the project store, and whether it answered `opened`. It tells the user itself why it
    /// did not.
    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool>;
    /// `invalidateProject`: what is kept of a project that is not open is out of date.
    fn invalidate_project(&self, project_id: &str);
    /// `hasCompletedFirstRun` of the settings.
    fn is_first_run_over(&self) -> bool;
    /// Saves that the first run is over.
    fn end_first_run(&self);
    /// `savedOpenBoardId`: the board this project was last left on.
    fn saved_open_board(&self, project_id: &str) -> Option<String>;
    /// `setOpenBoard` of the settings.
    fn save_open_board(&self, project_id: &str, board_id: &str);
    /// `ensureIcons`: loads what is needed to draw these icons, or `None` when they can be drawn already.
    fn ensure_icons(&self, names: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>>;

    /// `setSpawnProgress` of the session store. `None` ends it.
    fn set_spawn_progress(&self, task_id: &str, label: Option<&str>);
    /// `setPendingCommandLabel` of the session store.
    fn set_pending_command_label(&self, task_id: &str, label: &str);
    /// `clearPendingCommandLabel` of the session store.
    fn clear_pending_command_label(&self, task_id: &str);
    /// `syncSessions` of the session store.
    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()>;

    /// `refusedBoardMove`: why the task's workflow does not let it move there.
    fn refused_board_move(
        &self,
        task: &Task,
        target_swimlane_id: &str,
        swimlanes: &[Shared<Swimlane>],
    ) -> Option<String>;
    /// `refuseRestoreIfLocked`: shows why the task's workflow does not let it come back, and says whether it
    /// did.
    fn refuse_restore_if_locked(&self, task: &Task, target: Option<&Swimlane>) -> bool;
    /// `isWorkflowLockMessage` for the workflow the task is in now (`boardWorkflowNow`).
    fn is_workflow_lock_message(&self, message: &str, task: &Task) -> bool;
    /// `showWorkflowRefusal`
    fn show_workflow_refusal(&self, task: &Task, refusal: &str);
}

struct Inner {
    store: Store<BoardState>,
    sessions: Store<SessionState>,
    window: Rc<dyn BoardWindow>,
    moves: tasks::MoveGenerations,
    archive_load: archived_tasks::ArchiveLoad,
}

/// The board of a window, and what can be done with it. A clone is the same one.
#[derive(Clone)]
pub struct Board(Rc<Inner>);

impl Board {
    /// `sessions` is the store of the window's [`crate::Sessions`]: a task that moves or goes takes its
    /// sessions along.
    #[must_use]
    pub fn new(
        store: Store<BoardState>,
        sessions: Store<SessionState>,
        window: Rc<dyn BoardWindow>,
    ) -> Self {
        Self(Rc::new(Inner {
            store,
            sessions,
            window,
            moves: tasks::MoveGenerations::default(),
            archive_load: archived_tasks::ArchiveLoad::default(),
        }))
    }

    #[must_use]
    pub fn store(&self) -> &Store<BoardState> {
        &self.0.store
    }

    /// The state as it is now.
    #[must_use]
    pub fn get(&self) -> Rc<BoardState> {
        self.0.store.get()
    }

    /// Changes the state, and gives back what changed.
    pub fn set(&self, change: impl FnOnce(&mut BoardState)) -> Vec<BoardField> {
        self.0.store.set(change)
    }

    fn sessions(&self) -> &Store<SessionState> {
        &self.0.sessions
    }

    fn window(&self) -> &dyn BoardWindow {
        &*self.0.window
    }

    fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.window().spawn(rest), work)
    }

    fn project_id(&self, project: InProject) -> Option<String> {
        match project {
            InProject::Open => self.window().current_project_id(),
            InProject::Named(project_id) => project_id,
        }
    }

    fn is_open(&self, project_id: Option<&str>) -> bool {
        self.window().current_project_id().as_deref() == project_id
    }

    /// Marks what is kept of a project that is not open as out of date.
    fn invalidate(&self, project_id: Option<&str>) {
        if let Some(project_id) = project_id.filter(|id| !id.is_empty()) {
            self.window().invalidate_project(project_id);
        }
    }

    fn swimlane(&self, swimlane_id: &str) -> Option<Shared<Swimlane>> {
        let state = self.get();
        state
            .swimlanes
            .iter()
            .find(|lane| lane.id == swimlane_id)
            .cloned()
    }
}
