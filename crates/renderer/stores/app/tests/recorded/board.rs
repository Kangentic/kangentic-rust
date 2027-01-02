//! What the board asks the window for when another store has it read again.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{
    AutomationRunAgainResult, AutomationWriteInput, BoardArchivedPreview,
    BoardConfigGetShortcutsResultItem, BoardProfile, ColumnAutomation, GitPendingChangesInput,
    GitPendingChangesResult, Swimlane, SwimlaneCreateInput, SwimlaneUpdateInput, Task,
    TaskBulkDeleteProgress, TaskBulkDeleteResult, TaskCreateInput, TaskMoveInput,
    TaskSetRuntimeOverrideInput, TaskSetRuntimeOverrideResult, TaskUnarchiveInput, TaskUpdateInput,
};
use kangentic_ui_stores::window::Answer;
use kangentic_ui_stores::{Shared, Subscription};
use kangentic_ui_stores_board::board::BoardWindow;
use serde_json::json;

use crate::fake_window::FakeWindow;
use crate::sessions::not_asked;

/// Only what starts a read. The board stores' crate tests the rest.
impl BoardWindow for FakeWindow {
    fn list_tasks(&self) -> Answer<Vec<Task>> {
        self.call("tasks.list", Vec::new())
    }

    fn list_archived_tasks(&self) -> Answer<Vec<Task>> {
        not_asked()
    }

    fn list_archived_preview(&self, limit: u32) -> Answer<BoardArchivedPreview> {
        self.call("tasks.listArchivedPreview", vec![json!(limit)])
    }

    fn create_task(&self, _: &TaskCreateInput, _: Option<&str>) -> Answer<Task> {
        not_asked()
    }

    fn update_task(&self, _: &TaskUpdateInput, _: Option<&str>) -> Answer<Task> {
        not_asked()
    }

    fn delete_task(&self, _: &str, _: Option<&str>) -> Answer<()> {
        not_asked()
    }

    fn move_task(&self, _: &TaskMoveInput, _: Option<&str>) -> Answer<()> {
        not_asked()
    }

    fn set_runtime_override(
        &self,
        _: &TaskSetRuntimeOverrideInput,
        _: Option<&str>,
    ) -> Answer<TaskSetRuntimeOverrideResult> {
        not_asked()
    }

    fn unarchive_task(&self, _: &TaskUnarchiveInput, _: Option<&str>) -> Answer<Task> {
        not_asked()
    }

    fn bulk_delete_tasks(&self, _: &[String], _: Option<&str>) -> Answer<TaskBulkDeleteResult> {
        not_asked()
    }

    fn on_bulk_delete_progress(&self, _: Box<dyn Fn(TaskBulkDeleteProgress)>) -> Subscription {
        not_asked()
    }

    fn bulk_unarchive_tasks(&self, _: &[String], _: &str, _: Option<&str>) -> Answer<()> {
        not_asked()
    }

    fn list_swimlanes(&self) -> Answer<Vec<Swimlane>> {
        self.call("swimlanes.list", Vec::new())
    }

    fn create_swimlane(&self, _: &SwimlaneCreateInput, _: Option<&str>) -> Answer<Swimlane> {
        not_asked()
    }

    fn update_swimlane(&self, _: &SwimlaneUpdateInput, _: Option<&str>) -> Answer<Swimlane> {
        not_asked()
    }

    fn delete_swimlane(&self, _: &str, _: Option<&str>) -> Answer<()> {
        not_asked()
    }

    fn reorder_swimlanes(&self, _: &[String], _: Option<&str>) -> Answer<()> {
        not_asked()
    }

    fn list_automations(&self, _: Option<&str>) -> Answer<Vec<ColumnAutomation>> {
        not_asked()
    }

    fn replace_automations_for_column(
        &self,
        _: &str,
        _: &[AutomationWriteInput],
        _: Option<&str>,
    ) -> Answer<()> {
        not_asked()
    }

    fn run_automation_again(
        &self,
        _: &str,
        _: &str,
        _: Option<&str>,
    ) -> Answer<AutomationRunAgainResult> {
        not_asked()
    }

    fn board_profiles(&self, _: Option<&str>) -> Answer<Vec<BoardProfile>> {
        not_asked()
    }

    fn set_board_profiles(&self, _: &[BoardProfile], _: Option<&str>) -> Answer<()> {
        not_asked()
    }

    fn shortcuts(&self) -> Answer<Vec<BoardConfigGetShortcutsResultItem>> {
        not_asked()
    }

    fn last_config_warnings(&self, _: &str) -> Answer<Vec<String>> {
        not_asked()
    }

    fn apply_board_config(&self, _: &str) -> Answer<Vec<String>> {
        not_asked()
    }

    fn check_pending_changes(&self, _: &GitPendingChangesInput) -> Answer<GitPendingChangesResult> {
        not_asked()
    }

    fn track_feature_used(&self, _: &'static str) {
        not_asked()
    }

    fn open_project(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        not_asked()
    }

    fn invalidate_project(&self, _: &str) {
        not_asked()
    }

    fn is_first_run_over(&self) -> bool {
        not_asked()
    }

    fn end_first_run(&self) {
        not_asked()
    }

    fn saved_open_board(&self, _: &str) -> Option<String> {
        not_asked()
    }

    fn save_open_board(&self, _: &str, _: &str) {
        not_asked()
    }

    fn ensure_icons(&self, _: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        not_asked()
    }

    fn set_spawn_progress(&self, _: &str, _: Option<&str>) {
        not_asked()
    }

    fn set_pending_command_label(&self, _: &str, _: &str) {
        not_asked()
    }

    fn clear_pending_command_label(&self, _: &str) {
        not_asked()
    }

    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()> {
        not_asked()
    }

    fn refused_board_move(&self, _: &Task, _: &str, _: &[Shared<Swimlane>]) -> Option<String> {
        not_asked()
    }

    fn refuse_restore_if_locked(&self, _: &Task, _: Option<&Swimlane>) -> bool {
        not_asked()
    }

    fn is_workflow_lock_message(&self, _: &str, _: &Task) -> bool {
        not_asked()
    }

    fn show_workflow_refusal(&self, _: &Task, _: &str) {
        not_asked()
    }
}
