//! A window with no app behind it: what the graph asks, a walk answers, and everything else fails.

use std::cell::Cell;
use std::future::ready;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_hooks::ipc_error::as_sentence;
use kangentic_ui_stores::Store;
use kangentic_ui_stores::config::ConfigWindow;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraphWindow;
use kangentic_ui_stores::open::ArtifactNotesDraft;
use kangentic_ui_stores::projects::{ProjectWindow, ProjectsState};
use kangentic_ui_stores::sessions::SessionReplicaWindow;
use kangentic_ui_stores::updater::UpdaterWindow;
use kangentic_ui_stores::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use serde_json::{Value, json};

use super::talk::Talk;

pub struct Quiet {
    screens: Screens,
    ids: Cell<u32>,
    projects: Store<ProjectsState>,
    pub talk: Rc<Talk>,
}

impl Quiet {
    pub fn new(projects: Store<ProjectsState>, talk: Rc<Talk>) -> Self {
        Self {
            screens: Screens::here(),
            ids: Cell::default(),
            projects,
            talk,
        }
    }
}

fn failed<T: 'static>() -> Answer<T> {
    let error = CaughtError {
        message: "nothing answers here".to_owned(),
        ..CaughtError::default()
    };
    Box::pin(ready(Err(error)))
}

/// Functions that do nothing, and ones that fail.
macro_rules! quiet {
    ($(fn $name:ident($($argument:ty),*) $(-> Answer<$answer:ty>)?;)*) => {
        $(quiet!(@ $name($($argument),*) $($answer)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { failed() }
    };
}

impl Window for Quiet {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn now(&self) -> i64 {
        0
    }

    fn current_project(&self) -> Option<OpenProject> {
        let project = self.projects.get().current_project.clone()?;
        Some(OpenProject {
            id: project.id.clone(),
            path: project.path.clone(),
        })
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.talk.note("report", json!([area, operation]));
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        error.message.clone()
    }

    fn failure_text(&self, error: &CaughtError, _: Option<&str>) -> FailureText {
        FailureText {
            message: as_sentence(&error.message),
            reported: false,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        as_sentence(reason)
    }

    fn add_toast(&self, toast: Toast) {
        self.talk
            .note("toast", json!([toast.title, toast.message, toast.variant]));
    }
}

impl IdWindow for Quiet {
    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("id-{}", self.ids.get())
    }
}

impl ConfigWindow for Quiet {
    quiet! {
        fn config() -> Answer<AppConfig>;
        fn global_config() -> Answer<AppConfig>;
        fn agents(Option<bool>) -> Answer<Vec<AgentDetectionInfo>>;
        fn set_project_overrides(&str, &ConfigPatch) -> Answer<ConfigSetResult>;
        fn leave_settings_field();
        fn set_config(&ConfigPatch) -> Answer<ConfigSetResult>;
        fn save_design_guide(&DesignGuideEdit) -> Answer<ConfigSetResult>;
        fn set_config_now(&ConfigPatch);
        fn project_overrides(&str) -> Answer<Option<ConfigPatch>>;
        fn app_version() -> Answer<String>;
        fn detect_git(Option<bool>) -> Answer<GitDetectResult>;
        fn remember_theme(&OrUnknown<ThemeMode>);
        fn paint_theme(&OrUnknown<ThemeMode>);
        fn turn_motion(bool);
    }
}

/// Only the leaks of the drawing contexts are looked for later, and here nothing is.
impl Timers for Quiet {
    fn now(&self) -> f64 {
        0.0
    }

    fn set_timeout(&self, _: f64, _: Box<dyn FnOnce()>) -> TimerId {
        0
    }

    fn clear_timeout(&self, _: TimerId) {}
}

impl KnowledgeGraphWindow for Quiet {
    fn graph_snapshot(
        &self,
        project_id: Option<&str>,
        known_key: Option<&str>,
    ) -> Answer<Option<KnowledgeGraphSnapshotWire>> {
        self.talk.ask(
            "knowledgeGraph.graphSnapshot",
            json!([project_id, known_key]),
        )
    }

    fn refresh_graph(&self, project_id: &str) -> Answer<Option<KnowledgeGraphBuildProgress>> {
        self.talk
            .ask("knowledgeGraph.refreshGraph", json!([project_id]))
    }

    fn graph_projects(&self) -> Answer<Vec<KnowledgeGraphProjectSummary>> {
        self.talk.ask("knowledgeGraph.graphProjects", json!([]))
    }

    fn answer_from_graph(
        &self,
        question: &str,
        project_id: Option<&str>,
        granularity: Option<&str>,
        request_id: &str,
        context: &KnowledgeGraphAnswerContext,
    ) -> Answer<KnowledgeGraphAnswerResult> {
        let asked = json!([question, project_id, granularity, request_id, context]);
        self.talk.ask("knowledgeGraph.answerFromGraph", asked)
    }

    fn prewarm_answer(&self, chat: &KnowledgeGraphAnswerPrewarm) {
        self.talk.note("knowledgeGraph.prewarm", json!([chat]));
    }

    fn end_answer_chat(&self, chat_id: &str) {
        self.talk.note("knowledgeGraph.endChat", json!([chat_id]));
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
        fn spawn_transient(SpawnTransientSessionInput) -> Answer<SpawnTransientSessionResult>;
        fn kill_transient(&str, bool) -> Answer<()>;
        fn set_transient_branch(&str, &str) -> Answer<()>;
        fn inject_settings(SessionInjectSettingsInput) -> Answer<SessionInjectSettingsResult>;
        fn start_shell(&str, &ShellPaneOwner) -> Answer<Session>;
        fn worktree_head(&str) -> Answer<GitWorktreeHeadResult>;
        fn save_detail_view_state(&str, &TaskDetailViewState, Option<&str>) -> Answer<()>;
        fn crashed_surfaces() -> Answer<IndexMap<String, BrowserCrashKind>>;
        fn offscreen_surfaces() -> Answer<Vec<BrowserOffscreenSurface>>;
        fn upsert_session(&Shared<Session>);
        fn claim_arrival_focus(&str);
        fn clear_timer(u64);
    }
}

impl SessionReplicaWindow for Quiet {
    quiet! {
        fn kill_session(&str) -> Answer<()>;
        fn suspend_session(&str, Option<&str>) -> Answer<()>;
        fn resume_session_on_open(&str, Option<&str>) -> Answer<()>;
        fn live_session(&str, Option<&str>) -> Answer<Option<Session>>;
        fn resume_session(&str, Option<&str>, Option<&str>) -> Answer<Option<Session>>;
        fn list_sessions() -> Answer<Vec<Session>>;
        fn session_usage(Option<&str>) -> Answer<IndexMap<String, SessionUsage>>;
        fn session_activity() -> Answer<IndexMap<String, ActivityState>>;
        fn session_activity_reasons() -> Answer<IndexMap<String, ActivityReason>>;
        fn session_events(Option<&str>) -> Answer<IndexMap<String, Vec<SessionEvent>>>;
        fn session_first_output() -> Answer<IndexMap<String, bool>>;
        fn spawn_progress() -> Answer<IndexMap<String, String>>;
        fn session_message_trails() -> Answer<IndexMap<String, Vec<AssistantMessageTrailEntry>>>;
        fn session_queue() -> Answer<QueueSnapshot>;
        fn spawn_session(&Value, Option<&str>) -> Answer<Session>;
        fn reset_session(&str, Option<&str>) -> Answer<()>;
        fn report_sync_failure(&'static str, &CaughtError);
        fn claim_terminal_focus(Option<&str>);
    }
}

impl ProjectWindow for Quiet {
    fn open_project(&self, id: &str) -> Answer<()> {
        self.talk.ask("projects.open", json!([id]))
    }

    quiet! {
        fn list_projects() -> Answer<Vec<Project>>;
        fn create_project(&ProjectCreateInput) -> Answer<Project>;
        fn delete_project(&str) -> Answer<ProjectDeleteResult>;
        fn open_project_row() -> Answer<Option<Project>>;
        fn open_project_by_path(&str, Option<&ProjectOpenByPathOverrides>) -> Answer<Project>;
        fn probe_project_path(&str) -> Answer<ProjectPathProbe>;
        fn ensure_git(&str) -> Answer<ProjectEnsureGitResult>;
        fn reorder_projects(&[String]) -> Answer<()>;
        fn rename_project(&str, &str) -> Answer<Project>;
        fn relocate_project(&str, &str, Option<ProjectRelocateOptions>) -> Answer<ProjectRelocateResult>;
        fn set_project_group(&str, Option<&str>) -> Answer<()>;
        fn set_project_agent(&str, &str) -> Answer<Option<Project>>;
        fn set_project_model(&str, Option<&str>) -> Answer<Option<Project>>;
        fn set_project_effort(&str, Option<&str>) -> Answer<Option<Project>>;
        fn paused_tasks() -> Answer<PausedTasksByProject>;
        fn list_boards() -> Answer<BoardsByProject>;
        fn create_board(&str, &ProjectBoardCreateInput) -> Answer<CreatedProjectBoard>;
        fn rename_board(&str, &str, &str) -> Answer<RenamedProjectBoard>;
        fn reorder_boards(&str, &[String]) -> Answer<ReorderedProjectBoards>;
        fn delete_board(&str, &str) -> Answer<ProjectBoardDeleteResult>;
        fn list_groups() -> Answer<Vec<ProjectGroup>>;
        fn create_group(&ProjectGroupCreateInput) -> Answer<ProjectGroup>;
        fn update_group(&str, &str) -> Answer<ProjectGroup>;
        fn delete_group(&str) -> Answer<()>;
        fn reorder_groups(&[String]) -> Answer<()>;
        fn set_group_collapsed(&str, bool) -> Answer<()>;
    }
}

impl UpdaterWindow for Quiet {
    quiet! {
        fn update_status() -> Answer<UpdateStatus>;
        fn release_history() -> Answer<ReleaseHistoryResult>;
        fn check_for_update() -> Answer<()>;
        fn install_update() -> Answer<UpdateInstallAnswer>;
        fn cancel_install() -> Answer<()>;
    }
}

pub struct StoppedClock;

impl kangentic_ui_utils_board::page::Clock for StoppedClock {
    fn now(&self) -> i64 {
        0
    }
}
