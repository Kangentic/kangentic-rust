//! What the board holds.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{
    BoardConfigGetShortcutsResultItem, BoardProfile, ColumnAutomation, Number, Swimlane, Task,
    TaskBulkDeleteProgress, TaskMoveInput,
};
use serde::{Deserialize, Serialize};

use super::completion_gate::CompletionGate;
use super::lane_pins::LanePin;
use super::open_board::OpenBoardLists;
use crate::store::state;
use crate::{Ids, Rows, Shared};

/// Which page of a project shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoardView {
    #[default]
    Board,
    Backlog,
}

/// Where a card was drawn, in CSS pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CardRect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// A card on its way into Done: it left the board, and flies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletingTask {
    pub task_id: String,
    pub target_swimlane_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_position: Option<Number>,
    pub origin_swimlane_id: String,
    pub task: Shared<Task>,
    pub start_rect: CardRect,
    /// The project it was dropped in, which may not be open any more when the flight ends.
    pub project_id: Option<String>,
}

/// What `git` says would be lost with a task's worktree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingChangesInfo {
    pub has_pending_changes: bool,
    pub uncommitted_file_count: Number,
    pub unpushed_commit_count: Number,
    pub current_branch: Option<String>,
}

/// How the card that waits for a yes was brought to Done.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DoneMove {
    /// It was dragged, so it flies.
    Animated { completing: Shared<CompletingTask> },
    /// It was sent by a menu.
    Direct { input: TaskMoveInput },
}

/// A move to Done that asks first, because work would be lost.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingDoneConfirm {
    pub task: Shared<Task>,
    #[serde(flatten)]
    pub how: DoneMove,
    #[serde(flatten)]
    pub changes: PendingChangesInfo,
}

/// A move to To Do that asks first, because work would be lost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingMoveConfirm {
    pub input: TaskMoveInput,
    pub uncommitted_file_count: Number,
    pub unpushed_commit_count: Number,
    pub task_title: String,
    pub has_worktree: bool,
}

state! {
    /// Everything the board shows, for the project that is open.
    BoardState,
    /// The parts of [`BoardState`].
    BoardField {
        tasks: Rows<Task> = Tasks "tasks",
        swimlanes: Rows<Swimlane> = Swimlanes "swimlanes",
        board_profiles: Shared<Vec<BoardProfile>> = BoardProfiles "boardProfiles",
        board_profiles_loaded: bool = BoardProfilesLoaded "boardProfilesLoaded",
        /// The newest tasks in Done, or all of them once [`Self::archived_fully_loaded`].
        archived_tasks: Rows<Task> = ArchivedTasks "archivedTasks",
        archived_total_count: Number = ArchivedTotalCount "archivedTotalCount",
        /// How often each label is on a task in Done that is not loaded.
        older_label_counts: Shared<Vec<(String, Number)>> = OlderLabelCounts "olderLabelCounts",
        /// How many tasks in Done each board has that are not loaded.
        older_count_by_board: Shared<IndexMap<String, Number>> = OlderCountByBoard "olderCountByBoard",
        archived_fully_loaded: bool = ArchivedFullyLoaded "archivedFullyLoaded",
        /// How many open screens show every task in Done.
        archive_viewers: u32 = ArchiveViewers "archiveViewers",
        bulk_delete_progress: Option<Shared<TaskBulkDeleteProgress>> = BulkDeleteProgress "bulkDeleteProgress",
        /// The one card that flies now.
        completing_task: Option<Shared<CompletingTask>> = CompletingTask "completingTask",
        recently_archived_id: Option<String> = RecentlyArchivedId "recentlyArchivedId",
        /// Every task on its way to Done. The board hides them, whatever list a refresh brings.
        completing_task_ids: Ids = CompletingTaskIds "completingTaskIds",
        completion_gates: Shared<IndexMap<String, CompletionGate>> = CompletionGates "completionGates",
        config_warnings: Shared<Vec<String>> = ConfigWarnings "configWarnings",
        /// The project whose `kangentic.json` changed on disk.
        pending_config_change: Option<String> = PendingConfigChange "pendingConfigChange",
        loading: bool = Loading "loading",
        hydrated: bool = Hydrated "hydrated",
        shortcuts: Shared<Vec<BoardConfigGetShortcutsResultItem>> = Shortcuts "shortcuts",
        pending_move_confirms: Rows<PendingMoveConfirm> = PendingMoveConfirms "pendingMoveConfirms",
        /// The first of [`Self::pending_move_confirms`], which is the one on screen.
        pending_move_confirm: Option<Shared<PendingMoveConfirm>> = PendingMoveConfirm "pendingMoveConfirm",
        pending_done_confirm: Option<Shared<PendingDoneConfirm>> = PendingDoneConfirm "pendingDoneConfirm",
        /// The ones that wait behind [`Self::pending_done_confirm`].
        pending_done_confirm_queue: Rows<PendingDoneConfirm> = PendingDoneConfirmQueue "pendingDoneConfirmQueue",
        active_view: BoardView = ActiveView "activeView",
        board_manager_open: bool = BoardManagerOpen "boardManagerOpen",
        /// The column the board manager opens on.
        board_manager_initial_id: Option<String> = BoardManagerInitialId "boardManagerInitialId",
        priority_filters: Shared<IndexSet<i64>> = PriorityFilters "priorityFilters",
        label_filters: Ids = LabelFilters "labelFilters",
        board_search_query: String = BoardSearchQuery "boardSearchQuery",
        /// Goes up each time the search field should take the focus.
        board_search_focus_nonce: u64 = BoardSearchFocusNonce "boardSearchFocusNonce",
        /// The New Task window is asked for while this is above [`Self::new_task_dismiss_nonce`].
        new_task_request_nonce: u64 = NewTaskRequestNonce "newTaskRequestNonce",
        new_task_dismiss_nonce: u64 = NewTaskDismissNonce "newTaskDismissNonce",
        /// The column each moved card shows in until the database says the same.
        lane_pins: Shared<IndexMap<String, LanePin>> = LanePins "lanePins",
        automations: Shared<Vec<ColumnAutomation>> = Automations "automations",
        automations_loaded: bool = AutomationsLoaded "automationsLoaded",
        /// The board last asked for, which may be gone. [`Self::open_board`] is the one on the screen.
        open_board_id: Option<String> = OpenBoardId "openBoardId",
        /// Never a change.
        #[serde(skip)]
        open_board_lists: OpenBoardLists = OpenBoardLists "openBoardLists",
    }
}
