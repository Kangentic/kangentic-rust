//! What the stores of the workflows ask the main process. A walk answers it all, by the names of
//! `window.electronAPI`. The rest goes to the window of the board's example.

use std::cell::{Cell, RefCell};
use std::future::ready;
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, pending};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_stores::config::{ConfigWindow, Configs};
use kangentic_ui_stores::features::FeatureWindow;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraphWindow;
use kangentic_ui_stores::monitor::MonitorWindow;
use kangentic_ui_stores::projects::ProjectWindow;
use kangentic_ui_stores::updater::UpdaterWindow;
use kangentic_ui_stores::usage_dashboard::UsageDashboardWindow;
use kangentic_ui_stores::workflows::{BlockerCard, TerminalGrid, WorkflowTaskEdit, WorkflowWindow};
use kangentic_ui_stores::workflows_page::WorkflowsPageWindow;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_window_manager::WindowManager;
use serde_json::{Value, json};

use super::app::main_process::MainProcess;

pub struct WalkWindow {
    pub under: Rc<dyn Window>,
    pub main: Rc<MainProcess>,
    /// The task windows over the page.
    pub windows: WindowManager,
    pub configs: RefCell<Option<Configs>>,
    pub next_id: Cell<u32>,
}

impl WalkWindow {
    fn ask<T: serde::de::DeserializeOwned + 'static>(
        &self,
        name: &'static str,
        asked: Value,
    ) -> Answer<T> {
        let answer = self.main.answer(name, asked);
        answer.unwrap_or_else(|| Box::pin(pending()))
    }
}

impl Window for WalkWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.under.spawn(work);
    }

    fn now(&self) -> i64 {
        self.under.now()
    }

    fn current_project(&self) -> Option<OpenProject> {
        self.under.current_project()
    }

    fn add_toast(&self, toast: Toast) {
        self.under.add_toast(toast);
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        self.under.describe_error(error)
    }

    fn failure_text(&self, error: &CaughtError, fallback: Option<&str>) -> FailureText {
        self.under.failure_text(error, fallback)
    }

    fn as_sentence(&self, reason: &str) -> String {
        self.under.as_sentence(reason)
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        self.under.report_failure(area, operation, error);
    }
}

/// Functions a walk answers.
macro_rules! asks {
    ($(fn $name:ident($($argument:ident: $kind:ty),*) $call:literal -> $answer:ty;)*) => {
        $(fn $name(&self, $($argument: $kind),*) -> Answer<$answer> {
            self.ask($call, json!([$($argument),*]))
        })*
    };
}

fn grid(grid: Option<TerminalGrid>) -> [Option<u16>; 2] {
    [grid.map(|grid| grid.cols), grid.map(|grid| grid.rows)]
}

impl WorkflowWindow for WalkWindow {
    asks! {
        fn list_workflows(project: &str) "workflows.list" -> Vec<WorkflowSummary>;
        fn list_all_workflows() "workflows.listAll" -> Vec<WorkflowListEntry>;
        fn list_supersessions(project: &str) "workflows.listSupersessions" -> Vec<WorkflowSupersession>;
        fn workflow_detail(project: &str, workflow: &str) "workflows.get" -> WorkflowDetail;
        fn create_workflow(project: &str, source_task: Option<&str>) "workflows.create" -> Workflow;
        fn rename_workflow(project: &str, workflow: &str, title: &str) "workflows.rename" -> Workflow;
        fn delete_workflow(project: &str, workflow: &str, options: Option<&WorkflowDeleteOptions>) "workflows.delete"
            -> WorkflowDeleteReport;
        fn start_workflow(project: &str, workflow: &str, reset: &[String]) "workflows.start" -> WorkflowStartReport;
        fn pause_workflow(project: &str, workflow: &str) "workflows.pause" -> WorkflowPauseReport;
        fn resume_workflow(project: &str, workflow: &str) "workflows.resume" -> WorkflowResumeReport;
        fn add_workflow_task(project: &str, workflow: &str, input: &WorkflowTaskInput) "workflows.addTask" -> String;
        fn update_workflow_task(project: &str, workflow: &str, key: &str, edit: &WorkflowTaskEdit)
            "workflows.updateTask" -> ();
        fn remove_workflow_task(project: &str, workflow: &str, key: &str) "workflows.removeTask" -> ();
        fn set_workflow_link(project: &str, workflow: &str, blocker: &str, blocked: &str, linked: bool)
            "workflows.setLink" -> ();
        fn list_join_candidates(project: &str, workflow: &str, board: &str) "workflows.listJoinCandidates"
            -> Vec<WorkflowJoinCandidate>;
        fn set_workflow_route(project: &str, workflow: &str, key: &str, lanes: &[String]) "workflows.setRoute" -> ();
        fn set_workflow_wait(project: &str, workflow: &str, key: &str, lanes: &[String]) "workflows.setWait" -> ();
        fn set_task_plan_approval(project: &str, workflow: &str, key: &str, approval: Option<PlanApproval>)
            "workflows.setTaskPlanApproval" -> ();
        fn set_workflow_positions(project: &str, workflow: &str, positions: Option<&[WorkflowCanvasPosition]>)
            "workflows.setPositions" -> ();
        fn pause_workflow_agent(project: &str, workflow: &str) "workflows.agentPause" -> ();
    }

    fn add_card_blocker(
        &self,
        project: &str,
        workflow: &str,
        blocked: &str,
        card: &BlockerCard,
    ) -> Answer<()> {
        self.ask(
            "workflows.addCardBlocker",
            json!([project, workflow, blocked, card.project_id, card.task_id]),
        )
    }

    fn open_workflow_agent(
        &self,
        project: &str,
        workflow: &str,
        size: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus> {
        let [cols, rows] = grid(size);
        self.ask(
            "workflows.agentOpen",
            json!([project, workflow, cols, rows]),
        )
    }

    fn resume_workflow_agent(
        &self,
        project: &str,
        workflow: &str,
        size: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus> {
        let [cols, rows] = grid(size);
        self.ask(
            "workflows.agentResume",
            json!([project, workflow, cols, rows]),
        )
    }
}

impl WorkflowsPageWindow for WalkWindow {
    fn close_workflow_windows(&self) {
        let open: Vec<String> = self.windows.get().windows.keys().cloned().collect();
        for id in open {
            self.windows.close_window(&id);
        }
    }

    fn focus_workflows_pop_out(&self) -> Answer<()> {
        self.ask("popOut.focus", json!(["workflows", {}]))
    }
}

impl ProjectWindow for WalkWindow {
    asks! {
        fn list_projects() "projects.list" -> Vec<Project>;
        fn create_project(input: &ProjectCreateInput) "projects.create" -> Project;
        fn delete_project(id: &str) "projects.delete" -> ProjectDeleteResult;
        fn open_project(id: &str) "projects.open" -> ();
        fn open_project_row() "projects.getCurrent" -> Option<Project>;
        fn open_project_by_path(path: &str, overrides: Option<&ProjectOpenByPathOverrides>) "projects.openByPath" -> Project;
        fn probe_project_path(path: &str) "projects.probePath" -> ProjectPathProbe;
        fn ensure_git(path: &str) "projects.ensureGit" -> ProjectEnsureGitResult;
        fn reorder_projects(ids: &[String]) "projects.reorder" -> ();
        fn rename_project(id: &str, name: &str) "projects.rename" -> Project;
        fn relocate_project(id: &str, path: &str, options: Option<ProjectRelocateOptions>) "projects.relocate"
            -> ProjectRelocateResult;
        fn set_project_group(id: &str, group: Option<&str>) "projects.setGroup" -> ();
        fn set_project_agent(id: &str, agent: &str) "projects.setDefaultAgent" -> Option<Project>;
        fn set_project_model(id: &str, model: Option<&str>) "projects.setDefaultModel" -> Option<Project>;
        fn set_project_effort(id: &str, effort: Option<&str>) "projects.setDefaultEffort" -> Option<Project>;
        fn paused_tasks() "projects.pausedTasks" -> PausedTasksByProject;
        fn list_boards() "projectBoards.list" -> BoardsByProject;
        fn create_board(project_id: &str, input: &ProjectBoardCreateInput) "projectBoards.create" -> CreatedProjectBoard;
        fn rename_board(project_id: &str, board_id: &str, name: &str) "projectBoards.rename" -> RenamedProjectBoard;
        fn reorder_boards(project_id: &str, ids: &[String]) "projectBoards.reorder" -> ReorderedProjectBoards;
        fn delete_board(project_id: &str, board_id: &str) "projectBoards.delete" -> ProjectBoardDeleteResult;
        fn list_groups() "projectGroups.list" -> Vec<ProjectGroup>;
        fn create_group(input: &ProjectGroupCreateInput) "projectGroups.create" -> ProjectGroup;
        fn update_group(id: &str, name: &str) "projectGroups.update" -> ProjectGroup;
        fn delete_group(id: &str) "projectGroups.delete" -> ();
        fn reorder_groups(ids: &[String]) "projectGroups.reorder" -> ();
        fn set_group_collapsed(id: &str, collapsed: bool) "projectGroups.setCollapsed" -> ();
    }
}

impl UpdaterWindow for WalkWindow {
    asks! {
        fn update_status() "updater.getStatus" -> UpdateStatus;
        fn release_history() "updater.getReleaseHistory" -> ReleaseHistoryResult;
        fn check_for_update() "updater.checkForUpdate" -> ();
        fn install_update() "updater.installUpdate" -> UpdateInstallAnswer;
        fn cancel_install() "updater.cancelInstall" -> ();
    }
}

impl FeatureWindow for WalkWindow {
    fn track_feature_used(&self, _: &'static str) {}
}

impl MonitorWindow for WalkWindow {
    asks! {
        fn monitor_snapshot() "monitor.getSnapshot" -> MonitorSnapshot;
        fn subscribe_monitor() "monitor.subscribe" -> MonitorSnapshot;
        fn unsubscribe_monitor() "monitor.unsubscribe" -> ();
    }

    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        0
    }

    fn clear_timer(&self, _: u64) {}
}

impl IdWindow for WalkWindow {
    fn new_id(&self) -> String {
        self.next_id.set(self.next_id.get() + 1);
        format!("id-{}", self.next_id.get())
    }
}

/// A walk only closes the graph and the charts.
impl KnowledgeGraphWindow for WalkWindow {
    asks! {
        fn graph_snapshot(project: Option<&str>, known: Option<&str>) "knowledgeGraph.graphSnapshot"
            -> Option<KnowledgeGraphSnapshotWire>;
        fn refresh_graph(project: &str) "knowledgeGraph.refreshGraph" -> Option<KnowledgeGraphBuildProgress>;
        fn graph_projects() "knowledgeGraph.graphProjects" -> Vec<KnowledgeGraphProjectSummary>;
        fn answer_from_graph(
            question: &str, project: Option<&str>, granularity: Option<&str>, request: &str, context: &KnowledgeGraphAnswerContext
        ) "knowledgeGraph.answerFromGraph" -> KnowledgeGraphAnswerResult;
    }

    fn prewarm_answer(&self, _: &KnowledgeGraphAnswerPrewarm) {}

    fn end_answer_chat(&self, _: &str) {}
}

impl UsageDashboardWindow for WalkWindow {
    asks! {
        fn dashboard_stats(
            scope: &UsageStatsScope, period: &OrUnknown<UsageTimePeriod>, drill: Option<UsageDayDrill>, window: Option<UsageCustomWindow>
        ) "usage.getDashboardStats" -> UsageDashboardStats;
    }
}

/// The monitor writes its view to the settings, which no walk does.
impl ConfigWindow for WalkWindow {
    asks! {
        fn set_config(patch: &ConfigPatch) "config.set" -> ConfigSetResult;
        fn project_overrides(path: &str) "config.getProjectOverridesByPath" -> Option<ConfigPatch>;
        fn set_project_overrides(path: &str, patch: &ConfigPatch) "config.setProjectOverridesByPath" -> ConfigSetResult;
        fn save_design_guide(edit: &DesignGuideEdit) "config.saveDesignGuide" -> ConfigSetResult;
        fn app_version() "app.getVersion" -> String;
        fn detect_git(again: Option<bool>) "git.detect" -> GitDetectResult;
        fn agents(again: Option<bool>) "agents.list" -> Vec<AgentDetectionInfo>;
    }

    fn config(&self) -> Answer<AppConfig> {
        let configs = self.configs.borrow().clone();
        configs.map_or_else(
            || self.ask("config.get", json!([])),
            |configs| Box::pin(ready(Ok((*configs.get().config).clone()))) as Answer<AppConfig>,
        )
    }

    fn global_config(&self) -> Answer<AppConfig> {
        self.config()
    }

    fn set_config_now(&self, _: &ConfigPatch) {}

    fn leave_settings_field(&self) {}

    fn remember_theme(&self, _: &OrUnknown<ThemeMode>) {}

    fn paint_theme(&self, _: &OrUnknown<ThemeMode>) {}

    fn turn_motion(&self, _: bool) {}
}
