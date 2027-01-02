//! What the board and the panels of a task ask of the app.
//!
//! Each function has the name of its call to the main process in the store's own trait.

use super::AppWindow;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_shared_domain::pop_out::task_detail_pop_out_key;
use kangentic_shared_types::{
    AutomationRunAgainResult, AutomationWriteInput, BoardArchivedPreview,
    BoardConfigGetShortcutsResultItem, BoardProfile, BrowserCrashKind, BrowserOffscreenSurface,
    ColumnAutomation, ConfigPatch, GitPendingChangesInput, GitPendingChangesResult,
    GitWorktreeHeadInput, GitWorktreeHeadResult, Number, Session, SessionInjectSettingsInput,
    SessionInjectSettingsResult, SessionsKillTransientOptions, ShellPaneOwner,
    SpawnTransientSessionInput, SpawnTransientSessionResult, Swimlane, SwimlaneCreateInput,
    SwimlaneUpdateInput, Task, TaskBulkDeleteProgress, TaskBulkDeleteResult, TaskCreateInput,
    TaskDetailViewState, TaskMoveInput, TaskSetRuntimeOverrideInput, TaskSetRuntimeOverrideResult,
    TaskUnarchiveInput, TaskUpdateInput,
};
use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::Answer;
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::board::board_workflow;
use kangentic_ui_utils_text::tasks::workflow_refusal;
use kangentic_window_api::messages::{
    analytics, automations, board_config, browser, git, sessions, swimlanes, tasks,
};
use serde_json::{Map, Value};

impl BoardWindow for AppWindow {
    fn list_tasks(&self) -> Answer<Vec<Task>> {
        self.ask(tasks::List { swimlane_id: None })
    }

    fn list_archived_tasks(&self) -> Answer<Vec<Task>> {
        self.ask(tasks::ListArchived {})
    }

    fn list_archived_preview(&self, limit: u32) -> Answer<BoardArchivedPreview> {
        self.ask(tasks::ListArchivedPreview {
            limit: Number::from(limit),
        })
    }

    fn create_task(&self, input: &TaskCreateInput, project_id: Option<&str>) -> Answer<Task> {
        self.ask(tasks::Create {
            input: input.clone(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn update_task(&self, input: &TaskUpdateInput, project_id: Option<&str>) -> Answer<Task> {
        self.ask(tasks::Update {
            input: input.clone(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn delete_task(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.ask(tasks::Delete {
            id: task_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn move_task(&self, input: &TaskMoveInput, project_id: Option<&str>) -> Answer<()> {
        self.ask(tasks::Move {
            input: input.clone(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn set_runtime_override(
        &self,
        input: &TaskSetRuntimeOverrideInput,
        project_id: Option<&str>,
    ) -> Answer<TaskSetRuntimeOverrideResult> {
        self.ask(tasks::SetRuntimeOverride {
            input: input.clone(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn unarchive_task(&self, input: &TaskUnarchiveInput, project_id: Option<&str>) -> Answer<Task> {
        self.ask(tasks::Unarchive {
            input: input.clone(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn bulk_delete_tasks(
        &self,
        task_ids: &[String],
        project_id: Option<&str>,
    ) -> Answer<TaskBulkDeleteResult> {
        self.ask(tasks::BulkDelete {
            ids: task_ids.to_vec(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn on_bulk_delete_progress(
        &self,
        listener: Box<dyn Fn(TaskBulkDeleteProgress)>,
    ) -> Subscription {
        self.hear(move |push: tasks::OnBulkDeleteProgress| listener(push.progress))
    }

    fn bulk_unarchive_tasks(
        &self,
        task_ids: &[String],
        target_swimlane_id: &str,
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.ask(tasks::BulkUnarchive {
            ids: task_ids.to_vec(),
            target_swimlane_id: target_swimlane_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn list_swimlanes(&self) -> Answer<Vec<Swimlane>> {
        self.ask(swimlanes::List { project_id: None })
    }

    fn create_swimlane(
        &self,
        input: &SwimlaneCreateInput,
        project_id: Option<&str>,
    ) -> Answer<Swimlane> {
        self.ask(swimlanes::Create {
            input: input.clone(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn update_swimlane(
        &self,
        input: &SwimlaneUpdateInput,
        project_id: Option<&str>,
    ) -> Answer<Swimlane> {
        self.ask(swimlanes::Update {
            input: input.clone(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn delete_swimlane(&self, swimlane_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.ask(swimlanes::Delete {
            id: swimlane_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn reorder_swimlanes(&self, swimlane_ids: &[String], project_id: Option<&str>) -> Answer<()> {
        self.ask(swimlanes::Reorder {
            ids: swimlane_ids.to_vec(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn list_automations(&self, project_id: Option<&str>) -> Answer<Vec<ColumnAutomation>> {
        self.ask(automations::List {
            project_id: project_id.map(str::to_owned),
        })
    }

    fn replace_automations_for_column(
        &self,
        swimlane_id: &str,
        automations: &[AutomationWriteInput],
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.ask_only(automations::ReplaceForColumn {
            swimlane_id: swimlane_id.to_owned(),
            rows: automations.to_vec(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn run_automation_again(
        &self,
        automation_id: &str,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Answer<AutomationRunAgainResult> {
        self.ask(automations::RunAgain {
            automation_id: automation_id.to_owned(),
            task_id: task_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn board_profiles(&self, project_id: Option<&str>) -> Answer<Vec<BoardProfile>> {
        self.ask(board_config::GetBoardProfiles {
            project_id: project_id.map(str::to_owned),
        })
    }

    fn set_board_profiles(
        &self,
        profiles: &[BoardProfile],
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.ask(board_config::SetBoardProfiles {
            profiles: profiles.to_vec(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn shortcuts(&self) -> Answer<Vec<BoardConfigGetShortcutsResultItem>> {
        self.ask(board_config::GetShortcuts {})
    }

    fn last_config_warnings(&self, project_id: &str) -> Answer<Vec<String>> {
        self.ask(board_config::GetLastWarnings {
            project_id: project_id.to_owned(),
        })
    }

    fn apply_board_config(&self, project_id: &str) -> Answer<Vec<String>> {
        self.ask(board_config::Apply {
            project_id: project_id.to_owned(),
        })
    }

    fn check_pending_changes(
        &self,
        input: &GitPendingChangesInput,
    ) -> Answer<GitPendingChangesResult> {
        self.ask(git::CheckPendingChanges {
            input: input.clone(),
        })
    }

    fn track_feature_used(&self, feature: &'static str) {
        self.tell(analytics::TrackFeatureUsed {
            feature: feature.to_owned(),
        });
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool> {
        let opening = self.stores().projects.open_project(project_id);
        Box::pin(async move { opening.await == OpenProjectOutcome::Opened })
    }

    fn invalidate_project(&self, project_id: &str) {
        self.stores().configs.project_cache().invalidate(project_id);
    }

    fn is_first_run_over(&self) -> bool {
        self.stores().configs.get().config.has_completed_first_run
    }

    fn end_first_run(&self) {
        let patch = ConfigPatch(Map::from_iter([(
            "hasCompletedFirstRun".to_owned(),
            true.into(),
        )]));
        self.run_unhandled(self.stores().configs.update_config(patch));
    }

    fn saved_open_board(&self, project_id: &str) -> Option<String> {
        let configs = self.stores().configs.get();
        let boards = configs.global_config.open_board_by_project.as_ref()?;
        boards.get(project_id).cloned()
    }

    fn save_open_board(&self, project_id: &str, board_id: &str) {
        self.stores().configs.set_open_board(project_id, board_id);
    }

    fn ensure_icons(&self, names: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        self.parts.icons.ensure(names.iter().map(Option::as_deref))
    }

    fn set_spawn_progress(&self, task_id: &str, label: Option<&str>) {
        self.stores().replica.set_spawn_progress(task_id, label);
    }

    fn set_pending_command_label(&self, task_id: &str, label: &str) {
        self.stores()
            .replica
            .set_pending_command_label(task_id, label);
    }

    fn clear_pending_command_label(&self, task_id: &str) {
        self.stores().replica.clear_pending_command_label(task_id);
    }

    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()> {
        let sync = self.stores().replica.sync_sessions();
        Box::pin(async move {
            sync.await;
        })
    }

    fn refused_board_move(
        &self,
        task: &Task,
        target_swimlane_id: &str,
        swimlanes: &[Shared<Swimlane>],
    ) -> Option<String> {
        let swimlanes: Vec<Swimlane> = swimlanes.iter().map(|lane| Swimlane::clone(lane)).collect();
        workflow_refusal::refused_board_move(task, target_swimlane_id, &swimlanes, self.stores())
    }

    fn refuse_restore_if_locked(&self, task: &Task, target: Option<&Swimlane>) -> bool {
        let stores = self.stores();
        workflow_refusal::refuse_restore_if_locked(task, target, &stores.as_workflows(), stores)
    }

    fn is_workflow_lock_message(&self, message: &str, task: &Task) -> bool {
        let workflow = workflow_refusal::board_workflow_now(task, self.stores());
        board_workflow::is_workflow_lock_message(message, task.display_id, workflow.as_ref())
    }

    fn show_workflow_refusal(&self, task: &Task, refusal: &str) {
        let stores = self.stores();
        workflow_refusal::show_workflow_refusal(
            task,
            refusal.to_owned(),
            &stores.as_workflows(),
            stores,
        );
    }
}

impl SessionWindow for AppWindow {
    fn spawn_transient(
        &self,
        input: SpawnTransientSessionInput,
    ) -> Answer<SpawnTransientSessionResult> {
        self.ask(sessions::SpawnTransient { input })
    }

    fn kill_transient(&self, session_id: &str, respawn: bool) -> Answer<()> {
        self.ask(sessions::KillTransient {
            session_id: session_id.to_owned(),
            options: respawn.then_some(SessionsKillTransientOptions {
                respawn: Some(true),
            }),
        })
    }

    fn set_transient_branch(&self, session_id: &str, branch: &str) -> Answer<()> {
        self.ask(sessions::SetTransientBranch {
            session_id: session_id.to_owned(),
            branch: branch.to_owned(),
        })
    }

    fn inject_settings(
        &self,
        input: SessionInjectSettingsInput,
    ) -> Answer<SessionInjectSettingsResult> {
        self.ask(sessions::InjectSettings { input })
    }

    fn start_shell(&self, project_id: &str, owner: &ShellPaneOwner) -> Answer<Session> {
        self.ask(sessions::StartShell {
            project_id: project_id.to_owned(),
            owner: owner.clone(),
        })
    }

    fn worktree_head(&self, path: &str) -> Answer<GitWorktreeHeadResult> {
        self.ask(git::WorktreeHead {
            input: GitWorktreeHeadInput {
                path: path.to_owned(),
            },
        })
    }

    fn save_detail_view_state(
        &self,
        task_id: &str,
        state: &TaskDetailViewState,
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.ask(tasks::SetDetailViewState {
            task_id: task_id.to_owned(),
            state: Some(state.clone()),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn crashed_surfaces(&self) -> Answer<IndexMap<String, BrowserCrashKind>> {
        self.ask(browser::GetCrashedSurfaces {})
    }

    fn offscreen_surfaces(&self) -> Answer<Vec<BrowserOffscreenSurface>> {
        self.ask(browser::GetOffscreenSurfaces {})
    }

    fn upsert_session(&self, session: &Shared<Session>) {
        self.stores().replica.upsert_session(session);
    }

    fn claim_arrival_focus(&self, session_id: &str) {
        self.claim_focus(Some(session_id));
    }

    fn is_task_popped_out(&self, project_id: &str, task_id: &str) -> bool {
        let key = task_detail_pop_out_key(project_id, task_id);
        self.stores()
            .pop_outs
            .get()
            .open_instance_keys
            .contains(&key)
    }

    fn read_notes_draft(&self, saved: &Value) -> ArtifactNotesDraft {
        (self.parts.read_notes_draft)(saved)
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        self.parts.timers.set_timeout(delay_ms.into(), ring).into()
    }

    fn clear_timer(&self, timer: u64) {
        if let Ok(timer) = timer.try_into() {
            self.parts.timers.clear_timeout(timer);
        }
    }
}
