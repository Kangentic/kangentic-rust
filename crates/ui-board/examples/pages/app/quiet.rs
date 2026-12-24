//! A window with no app behind it. It keeps what the page itself changed, and every question about the rest
//! fails.

use std::cell::RefCell;
use std::future::ready;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::session_update_coalescer::SessionBatches;
use kangentic_ui_hooks::window::WindowFocus;
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::backlog::BacklogWindow;
use kangentic_ui_stores::config::ConfigWindow;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::pop_out::PopOutWindow;
use kangentic_ui_stores::projects::ProjectWindow;
use kangentic_ui_stores::sessions::SessionReplicaWindow;
use kangentic_ui_stores::ssh::SshWindow;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::updater::UpdaterWindow;
use kangentic_ui_stores::workflows::{BlockerCard, TerminalGrid, WorkflowTaskEdit, WorkflowWindow};
use kangentic_ui_stores::workflows_page::WorkflowsPageWindow;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use serde_json::Value;

pub struct Quiet {
    screens: Screens,
    now: f64,
    /// The workflows a card's links can be read from.
    details: Vec<WorkflowDetail>,
    /// Set once the page is made, which needs the window first.
    pub page: RefCell<Option<BoardPage>>,
}

impl Quiet {
    pub fn here(now: f64, details: Vec<WorkflowDetail>) -> Self {
        Self {
            screens: Screens::here(),
            now,
            details,
            page: RefCell::default(),
        }
    }

    fn with_page<T: 'static>(&self, read: impl FnOnce(&BoardPage) -> T) -> Answer<T> {
        let read = self.page.borrow().as_ref().map(read);
        read.map_or_else(failed, |read| Box::pin(ready(Ok(read))))
    }
}

fn failed<T: 'static>() -> Answer<T> {
    let error = CaughtError {
        message: "Nothing answers here".to_owned(),
        ..CaughtError::default()
    };
    Box::pin(ready(Err(error)))
}

fn done() -> Answer<()> {
    Box::pin(ready(Ok(())))
}

/// Functions that do nothing, ones that take a change as made, and ones that fail.
macro_rules! quiet {
    ($(fn $name:ident($($argument:ty),*) $(-> Answer<$answer:tt>)? $(-> No<$none:ty>)?;)*) => {
        $(quiet!(@ $name($($argument),*) $(done $answer)? $(no $none)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) done $answer:tt) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { done() }
    };
    (@ $name:ident($($argument:ty),*) no $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { failed() }
    };
}

impl Window for Quiet {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    #[expect(clippy::cast_possible_truncation, reason = "a time in whole milliseconds")]
    fn now(&self) -> i64 {
        self.now as i64
    }

    fn current_project(&self) -> Option<OpenProject> {
        let page = self.page.borrow();
        let state = page.as_ref()?.projects.get();
        state.current_project.as_ref().map(|project| OpenProject {
            id: project.id.clone(),
            path: project.path.clone(),
        })
    }

    fn add_toast(&self, toast: Toast) {
        let page = self.page.borrow().clone();
        if let Some(page) = page {
            page.toasts
                .add_toast(NewToast::timed(toast.variant, toast.title, toast.message));
        }
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn failure_text(&self, error: &CaughtError, fallback: Option<&str>) -> FailureText {
        FailureText {
            message: ipc_error::describe_ipc_error(error, fallback),
            reported: false,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }

    quiet! {
        fn report_failure(&'static str, &'static str, &CaughtError);
    }
}

impl SessionWindow for Quiet {
    fn is_task_popped_out(&self, _: &str, _: &str) -> bool {
        false
    }

    fn read_notes_draft(&self, _: &Value) -> ArtifactNotesDraft {
        ArtifactNotesDraft {
            notes: Vec::new(),
            pending: None,
        }
    }

    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        0
    }

    quiet! {
        fn spawn_transient(SpawnTransientSessionInput) -> No<SpawnTransientSessionResult>;
        fn kill_transient(&str, bool) -> Answer<()>;
        fn set_transient_branch(&str, &str) -> Answer<()>;
        fn inject_settings(SessionInjectSettingsInput) -> No<SessionInjectSettingsResult>;
        fn start_shell(&str, &ShellPaneOwner) -> No<Session>;
        fn worktree_head(&str) -> No<GitWorktreeHeadResult>;
        fn save_detail_view_state(&str, &TaskDetailViewState, Option<&str>) -> Answer<()>;
        fn crashed_surfaces() -> No<IndexMap<String, BrowserCrashKind>>;
        fn offscreen_surfaces() -> No<Vec<BrowserOffscreenSurface>>;
        fn upsert_session(&Shared<Session>);
        fn claim_arrival_focus(&str);
        fn clear_timer(u64);
    }
}

/// Every worktree is clean, as in the demo.
pub fn clean_worktree() -> GitPendingChangesResult {
    GitPendingChangesResult {
        has_pending_changes: false,
        uncommitted_file_count: Number::ZERO,
        unpushed_commit_count: Number::ZERO,
        current_branch: None,
    }
}

impl BoardWindow for Quiet {
    fn list_tasks(&self) -> Answer<Vec<Task>> {
        self.with_page(|page| {
            page.board
                .get()
                .tasks
                .iter()
                .map(|task| (**task).clone())
                .collect()
        })
    }

    fn list_swimlanes(&self) -> Answer<Vec<Swimlane>> {
        self.with_page(|page| {
            let lanes = page.board.get();
            lanes.swimlanes.iter().map(|lane| (**lane).clone()).collect()
        })
    }

    fn list_automations(&self, _: Option<&str>) -> Answer<Vec<ColumnAutomation>> {
        self.with_page(|page| page.board.get().automations.to_vec())
    }

    fn on_bulk_delete_progress(&self, _: Box<dyn Fn(TaskBulkDeleteProgress)>) -> Subscription {
        Subscription::new(|| {})
    }

    fn open_project(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(false))
    }

    fn is_first_run_over(&self) -> bool {
        true
    }

    fn ensure_icons(&self, _: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        None
    }

    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(ready(()))
    }

    fn refused_board_move(&self, _: &Task, _: &str, _: &[Shared<Swimlane>]) -> Option<String> {
        None
    }

    fn refuse_restore_if_locked(&self, _: &Task, _: Option<&Swimlane>) -> bool {
        false
    }

    fn is_workflow_lock_message(&self, _: &str, _: &Task) -> bool {
        false
    }

    fn check_pending_changes(&self, _: &GitPendingChangesInput) -> Answer<GitPendingChangesResult> {
        Box::pin(ready(Ok(clean_worktree())))
    }

    quiet! {
        fn list_archived_tasks() -> No<Vec<Task>>;
        fn list_archived_preview(u32) -> No<BoardArchivedPreview>;
        fn create_task(&TaskCreateInput, Option<&str>) -> No<Task>;
        fn update_task(&TaskUpdateInput, Option<&str>) -> No<Task>;
        fn delete_task(&str, Option<&str>) -> Answer<()>;
        fn move_task(&TaskMoveInput, Option<&str>) -> Answer<()>;
        fn set_runtime_override(&TaskSetRuntimeOverrideInput, Option<&str>) -> No<TaskSetRuntimeOverrideResult>;
        fn unarchive_task(&TaskUnarchiveInput, Option<&str>) -> No<Task>;
        fn bulk_delete_tasks(&[String], Option<&str>) -> No<TaskBulkDeleteResult>;
        fn bulk_unarchive_tasks(&[String], &str, Option<&str>) -> Answer<()>;
        fn create_swimlane(&SwimlaneCreateInput, Option<&str>) -> No<Swimlane>;
        fn update_swimlane(&SwimlaneUpdateInput, Option<&str>) -> No<Swimlane>;
        fn delete_swimlane(&str, Option<&str>) -> Answer<()>;
        fn reorder_swimlanes(&[String], Option<&str>) -> Answer<()>;
        fn replace_automations_for_column(&str, &[AutomationWriteInput], Option<&str>) -> Answer<()>;
        fn run_automation_again(&str, &str, Option<&str>) -> No<AutomationRunAgainResult>;
        fn board_profiles(Option<&str>) -> No<Vec<BoardProfile>>;
        fn set_board_profiles(&[BoardProfile], Option<&str>) -> Answer<()>;
        fn shortcuts() -> No<Vec<BoardConfigGetShortcutsResultItem>>;
        fn last_config_warnings(&str) -> No<Vec<String>>;
        fn apply_board_config(&str) -> No<Vec<String>>;
        fn track_feature_used(&'static str);
        fn invalidate_project(&str);
        fn end_first_run();
        fn set_spawn_progress(&str, Option<&str>);
        fn set_pending_command_label(&str, &str);
        fn clear_pending_command_label(&str);
        fn show_workflow_refusal(&Task, &str);
    }
}

impl ConfigWindow for Quiet {
    fn config(&self) -> Answer<AppConfig> {
        self.with_page(|page| (*page.configs.get().config).clone())
    }

    fn global_config(&self) -> Answer<AppConfig> {
        self.with_page(|page| (*page.configs.get().global_config).clone())
    }

    quiet! {
        fn set_config(&ConfigPatch) -> No<ConfigSetResult>;
        fn set_config_now(&ConfigPatch);
        fn project_overrides(&str) -> No<Option<ConfigPatch>>;
        fn set_project_overrides(&str, &ConfigPatch) -> No<ConfigSetResult>;
        fn save_design_guide(&DesignGuideEdit) -> No<ConfigSetResult>;
        fn app_version() -> No<String>;
        fn detect_git(Option<bool>) -> No<GitDetectResult>;
        fn agents(Option<bool>) -> No<Vec<AgentDetectionInfo>>;
        fn leave_settings_field();
        fn remember_theme(&OrUnknown<ThemeMode>);
        fn paint_theme(&OrUnknown<ThemeMode>);
        fn turn_motion(bool);
    }
}

impl SessionReplicaWindow for Quiet {
    quiet! {
        fn list_sessions() -> No<Vec<Session>>;
        fn session_usage(Option<&str>) -> No<IndexMap<String, SessionUsage>>;
        fn session_activity() -> No<IndexMap<String, ActivityState>>;
        fn session_activity_reasons() -> No<IndexMap<String, ActivityReason>>;
        fn session_events(Option<&str>) -> No<IndexMap<String, Vec<SessionEvent>>>;
        fn session_first_output() -> No<IndexMap<String, bool>>;
        fn spawn_progress() -> No<IndexMap<String, String>>;
        fn session_message_trails() -> No<IndexMap<String, Vec<AssistantMessageTrailEntry>>>;
        fn session_queue() -> No<QueueSnapshot>;
        fn spawn_session(&Value, Option<&str>) -> No<Session>;
        fn kill_session(&str) -> Answer<()>;
        fn reset_session(&str, Option<&str>) -> Answer<()>;
        fn suspend_session(&str, Option<&str>) -> Answer<()>;
        fn resume_session(&str, Option<&str>, Option<&str>) -> No<Option<Session>>;
        fn resume_session_on_open(&str, Option<&str>) -> Answer<()>;
        fn live_session(&str, Option<&str>) -> No<Option<Session>>;
        fn report_sync_failure(&'static str, &CaughtError);
        fn claim_terminal_focus(Option<&str>);
    }
}

impl ProjectWindow for Quiet {
    quiet! {
        fn list_projects() -> No<Vec<Project>>;
        fn create_project(&ProjectCreateInput) -> No<Project>;
        fn delete_project(&str) -> No<ProjectDeleteResult>;
        fn open_project(&str) -> Answer<()>;
        fn open_project_row() -> No<Option<Project>>;
        fn open_project_by_path(&str, Option<&ProjectOpenByPathOverrides>) -> No<Project>;
        fn probe_project_path(&str) -> No<ProjectPathProbe>;
        fn ensure_git(&str) -> No<ProjectEnsureGitResult>;
        fn reorder_projects(&[String]) -> Answer<()>;
        fn rename_project(&str, &str) -> No<Project>;
        fn relocate_project(&str, &str, Option<ProjectRelocateOptions>) -> No<ProjectRelocateResult>;
        fn set_project_group(&str, Option<&str>) -> Answer<()>;
        fn set_project_agent(&str, &str) -> No<Option<Project>>;
        fn set_project_model(&str, Option<&str>) -> No<Option<Project>>;
        fn set_project_effort(&str, Option<&str>) -> No<Option<Project>>;
        fn paused_tasks() -> No<PausedTasksByProject>;
        fn list_groups() -> No<Vec<ProjectGroup>>;
        fn create_group(&ProjectGroupCreateInput) -> No<ProjectGroup>;
        fn update_group(&str, &str) -> No<ProjectGroup>;
        fn delete_group(&str) -> Answer<()>;
        fn reorder_groups(&[String]) -> Answer<()>;
        fn set_group_collapsed(&str, bool) -> Answer<()>;
    }
}

impl SshWindow for Quiet {
    quiet! {
        fn detect_ssh_client(Option<SshDetectClientOptions>) -> No<SshClientStatus>;
        fn list_ssh_hosts() -> No<Vec<SshHostStatus>>;
        fn probe_host_key(&str) -> No<SshHostKeyProbe>;
        fn list_ssh_config_hosts() -> No<Vec<SshConfigHost>>;
        fn add_ssh_host(&SshHostAddInput) -> No<SshHostStatus>;
        fn remove_ssh_host(&str) -> Answer<()>;
        fn clear_ssh_host_data(&str) -> No<SshClearHostDataResult>;
        fn update_ssh_host(&str, &SshHostUpdateInput) -> No<SshHostStatus>;
        fn reconnect_ssh_host(&str) -> No<SshHostStatus>;
        fn ssh_host_program(&str) -> No<SshHostProgram>;
        fn check_key_file(&str) -> Answer<()>;
        fn probe_changed_key(&str) -> No<SshHostKeyProbe>;
        fn trust_new_key(&str, &str) -> No<SshHostStatus>;
        fn probe_remote_folder(&str, &str) -> No<SshRemoteFolderProbe>;
        fn list_remote_directories(&str, &str) -> No<SshDirectoryListing>;
    }
}

impl BacklogWindow for Quiet {
    quiet! {
        fn list_backlog() -> No<Vec<BacklogTask>>;
        fn create_backlog_task(&BacklogTaskCreateInput) -> No<BacklogTask>;
        fn update_backlog_task(&BacklogTaskUpdateInput) -> No<BacklogTask>;
        fn delete_backlog_task(&str) -> Answer<()>;
        fn reorder_backlog(&[String], Option<&str>) -> Answer<()>;
        fn delete_backlog_tasks(&[String]) -> Answer<()>;
        fn promote_backlog_tasks(&BacklogPromoteInput) -> No<Vec<Task>>;
        fn demote_task(&BacklogDemoteInput, Option<&str>) -> No<BacklogTask>;
        fn rename_label(&str, &str) -> No<Number>;
        fn delete_label(&str) -> No<Number>;
    }
}

impl IdWindow for Quiet {
    /// The toasts of a page here are few, and each is shown by its own words.
    fn new_id(&self) -> String {
        let page = self.page.borrow();
        let shown = page.as_ref().map_or(0, |page| page.toasts.get().toasts.len());
        format!("toast-{shown}")
    }
}

impl WorkflowWindow for Quiet {
    fn workflow_detail(&self, _: &str, workflow_id: &str) -> Answer<WorkflowDetail> {
        let known = self
            .details
            .iter()
            .find(|detail| detail.workflow.id == workflow_id);
        known.map_or_else(failed, |detail| Box::pin(ready(Ok(detail.clone()))))
    }

    quiet! {
        fn list_workflows(&str) -> No<Vec<WorkflowSummary>>;
        fn list_all_workflows() -> No<Vec<WorkflowListEntry>>;
        fn list_supersessions(&str) -> No<Vec<WorkflowSupersession>>;
        fn create_workflow(&str, Option<&str>) -> No<Workflow>;
        fn rename_workflow(&str, &str, &str) -> No<Workflow>;
        fn delete_workflow(&str, &str, Option<&WorkflowDeleteOptions>) -> No<WorkflowDeleteReport>;
        fn start_workflow(&str, &str, &[String]) -> No<WorkflowStartReport>;
        fn pause_workflow(&str, &str) -> No<WorkflowPauseReport>;
        fn resume_workflow(&str, &str) -> No<WorkflowResumeReport>;
        fn add_workflow_task(&str, &str, &WorkflowTaskInput) -> No<String>;
        fn update_workflow_task(&str, &str, &str, &WorkflowTaskEdit) -> Answer<()>;
        fn remove_workflow_task(&str, &str, &str) -> Answer<()>;
        fn set_workflow_link(&str, &str, &str, &str, bool) -> Answer<()>;
        fn list_join_candidates(&str, &str, &str) -> No<Vec<WorkflowJoinCandidate>>;
        fn add_card_blocker(&str, &str, &str, &BlockerCard) -> Answer<()>;
        fn set_workflow_route(&str, &str, &str, &[String]) -> Answer<()>;
        fn set_workflow_wait(&str, &str, &str, &[String]) -> Answer<()>;
        fn set_task_plan_approval(&str, &str, &str, Option<PlanApproval>) -> Answer<()>;
        fn set_workflow_positions(&str, &str, Option<&[WorkflowCanvasPosition]>) -> Answer<()>;
        fn open_workflow_agent(&str, &str, Option<TerminalGrid>) -> No<WorkflowAgentStatus>;
        fn resume_workflow_agent(&str, &str, Option<TerminalGrid>) -> No<WorkflowAgentStatus>;
        fn pause_workflow_agent(&str, &str) -> Answer<()>;
    }
}

impl WorkflowsPageWindow for Quiet {
    quiet! {
        fn close_workflow_windows();
        fn focus_workflows_pop_out() -> Answer<()>;
    }
}

impl PopOutWindow for Quiet {
    quiet! {
        fn open_pop_outs() -> No<Vec<String>>;
    }
}

impl UpdaterWindow for Quiet {
    quiet! {
        fn update_status() -> No<UpdateStatus>;
        fn release_history() -> No<ReleaseHistoryResult>;
        fn check_for_update() -> Answer<()>;
        fn install_update() -> Answer<()>;
        fn cancel_install() -> Answer<()>;
    }
}

impl SessionBatches for Quiet {
    quiet! {
        fn batch_update_usage(IndexMap<String, SessionUsage>);
        fn batch_add_events(Vec<(String, SessionEvent)>);
    }
}

/// A window that never loses the person. A test has no page to ask.
pub struct AlwaysHere;

impl WindowFocus for AlwaysHere {
    fn on_blur(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }

    fn on_focus(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }
}
