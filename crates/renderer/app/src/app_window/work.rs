//! What the stores of the sessions, the workflows and the artifacts ask of the app.
//!
//! Each function has the name of its call to the main process in the store's own trait.

use super::AppWindow;
use indexmap::IndexMap;
use kangentic_artifact_viewer::bridge::messages::{
    backlog, knowledge_graph, local_artifacts, monitor, pop_out, sessions, tasks, usage, workflows,
};
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_shared_types::{
    ActivityReason, ActivityState, ArtifactImportFileInput, ArtifactLinkCopy, ArtifactPublishing,
    ArtifactSendInput, ArtifactSendResult, AssistantMessageTrailEntry, BacklogDemoteInput,
    BacklogPromoteInput, BacklogTask, BacklogTaskCreateInput, BacklogTaskUpdateInput,
    KnowledgeGraphAnswerContext, KnowledgeGraphAnswerPrewarm, KnowledgeGraphAnswerResult,
    KnowledgeGraphBuildProgress, KnowledgeGraphProjectSummary, KnowledgeGraphSnapshotWire,
    LocalArtifact, MonitorSnapshot, Number, OrUnknown, PlanApproval, PopOutDescriptor,
    PopOutWorkflowsParams, QueueSnapshot, Session, SessionEvent, SessionUsage, Task,
    UsageCustomWindow, UsageDashboardStats, UsageDayDrill, UsageStatsScope, UsageTimePeriod,
    ViewerVersionRef, Workflow, WorkflowAgentStatus, WorkflowCanvasPosition, WorkflowDeleteOptions,
    WorkflowDeleteReport, WorkflowDetail, WorkflowJoinCandidate, WorkflowListEntry,
    WorkflowPauseReport, WorkflowResumeReport, WorkflowStartReport, WorkflowSummary,
    WorkflowSupersession, WorkflowTaskInput,
};
use kangentic_ui_stores::backlog::BacklogWindow;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraphWindow;
use kangentic_ui_stores::local_artifacts::LocalArtifactsWindow;
use kangentic_ui_stores::monitor::MonitorWindow;
use kangentic_ui_stores::sessions::SessionReplicaWindow;
use kangentic_ui_stores::usage_dashboard::UsageDashboardWindow;
use kangentic_ui_stores::workflows::{BlockerCard, TerminalGrid, WorkflowTaskEdit, WorkflowWindow};
use kangentic_ui_stores::workflows_page::WorkflowsPageWindow;
use kangentic_ui_stores_board::window::Answer;
use serde_json::{Value, json};

impl BacklogWindow for AppWindow {
    fn list_backlog(&self) -> Answer<Vec<BacklogTask>> {
        self.ask(backlog::List {})
    }

    fn create_backlog_task(&self, input: &BacklogTaskCreateInput) -> Answer<BacklogTask> {
        self.ask(backlog::Create {
            input: input.clone(),
        })
    }

    fn update_backlog_task(&self, input: &BacklogTaskUpdateInput) -> Answer<BacklogTask> {
        self.ask(backlog::Update {
            input: input.clone(),
        })
    }

    fn delete_backlog_task(&self, id: &str) -> Answer<()> {
        self.ask(backlog::Delete { id: id.to_owned() })
    }

    fn reorder_backlog(&self, ids: &[String], moved_id: Option<&str>) -> Answer<()> {
        self.ask(backlog::Reorder {
            ids: ids.to_vec(),
            moved_id: moved_id.map(str::to_owned),
        })
    }

    fn delete_backlog_tasks(&self, ids: &[String]) -> Answer<()> {
        self.ask(backlog::BulkDelete { ids: ids.to_vec() })
    }

    fn promote_backlog_tasks(&self, input: &BacklogPromoteInput) -> Answer<Vec<Task>> {
        self.ask(backlog::Promote {
            input: input.clone(),
        })
    }

    fn demote_task(
        &self,
        input: &BacklogDemoteInput,
        project_id: Option<&str>,
    ) -> Answer<BacklogTask> {
        self.ask(backlog::Demote {
            input: input.clone(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn rename_label(&self, old_name: &str, new_name: &str) -> Answer<Number> {
        self.ask(backlog::RenameLabel {
            old_name: old_name.to_owned(),
            new_name: new_name.to_owned(),
        })
    }

    fn delete_label(&self, name: &str) -> Answer<Number> {
        self.ask(backlog::DeleteLabel {
            name: name.to_owned(),
        })
    }
}

impl KnowledgeGraphWindow for AppWindow {
    fn graph_snapshot(
        &self,
        project_id: Option<&str>,
        known_key: Option<&str>,
    ) -> Answer<Option<KnowledgeGraphSnapshotWire>> {
        self.ask(knowledge_graph::GraphSnapshot {
            project_id: project_id.map(str::to_owned),
            known_projection_key: known_key.map(str::to_owned),
        })
    }

    fn refresh_graph(&self, project_id: &str) -> Answer<Option<KnowledgeGraphBuildProgress>> {
        self.ask(knowledge_graph::RefreshGraph {
            project_id: Some(project_id.to_owned()),
        })
    }

    fn graph_projects(&self) -> Answer<Vec<KnowledgeGraphProjectSummary>> {
        self.ask(knowledge_graph::GraphProjects {})
    }

    fn answer_from_graph(
        &self,
        question: &str,
        project_id: Option<&str>,
        granularity: Option<&str>,
        request_id: &str,
        context: &KnowledgeGraphAnswerContext,
    ) -> Answer<KnowledgeGraphAnswerResult> {
        self.ask(knowledge_graph::AnswerFromGraph {
            question: question.to_owned(),
            project_id: project_id.map(str::to_owned),
            granularity: granularity.map(str::to_owned),
            request_id: Some(request_id.to_owned()),
            context: Some(context.clone()),
        })
    }

    fn prewarm_answer(&self, chat: &KnowledgeGraphAnswerPrewarm) {
        self.tell(knowledge_graph::Prewarm {
            chat: Some(chat.clone()),
        });
    }

    fn end_answer_chat(&self, chat_id: &str) {
        self.tell(knowledge_graph::EndChat {
            chat_id: chat_id.to_owned(),
        });
    }
}

impl LocalArtifactsWindow for AppWindow {
    fn list_artifacts(&self, task_id: &str, project_id: &str) -> Answer<Vec<LocalArtifact>> {
        self.ask(local_artifacts::List {
            task_id: task_id.to_owned(),
            project_id: project_id.to_owned(),
        })
    }

    fn publishing_artifacts(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> Answer<Vec<ArtifactPublishing>> {
        self.ask(local_artifacts::Publishing {
            task_id: task_id.to_owned(),
            project_id: project_id.to_owned(),
        })
    }

    fn delete_artifact_version(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Answer<()> {
        self.ask(local_artifacts::DeleteVersion {
            task_id: task_id.to_owned(),
            artifact_id: artifact_id.to_owned(),
            version,
            project_id: project_id.to_owned(),
        })
    }

    fn delete_previous_artifact_versions(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Answer<()> {
        self.ask(local_artifacts::DeletePreviousVersions {
            task_id: task_id.to_owned(),
            artifact_id: artifact_id.to_owned(),
            version,
            project_id: project_id.to_owned(),
        })
    }

    fn delete_artifact(&self, task_id: &str, artifact_id: &str, project_id: &str) -> Answer<()> {
        self.ask(local_artifacts::Delete {
            task_id: task_id.to_owned(),
            artifact_id: artifact_id.to_owned(),
            project_id: project_id.to_owned(),
        })
    }

    fn new_canvas(&self, task_id: &str, project_id: &str) -> Answer<LocalArtifact> {
        self.ask(local_artifacts::NewCanvas {
            task_id: task_id.to_owned(),
            project_id: project_id.to_owned(),
        })
    }

    fn artifact_still(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
        version: Option<&ViewerVersionRef>,
    ) -> Answer<Option<String>> {
        self.ask(local_artifacts::Still {
            task_id: task_id.to_owned(),
            artifact_id: artifact_id.to_owned(),
            project_id: project_id.to_owned(),
            version: version.cloned(),
        })
    }

    fn send_artifact_notes(
        &self,
        task_id: &str,
        input: &ArtifactSendInput,
        project_id: &str,
    ) -> Answer<ArtifactSendResult> {
        self.ask(local_artifacts::Send {
            task_id: task_id.to_owned(),
            input: input.clone(),
            project_id: project_id.to_owned(),
        })
    }

    fn import_artifact(
        &self,
        task_id: &str,
        input: &ArtifactImportFileInput,
        project_id: &str,
    ) -> Answer<LocalArtifact> {
        self.ask(local_artifacts::ImportFile {
            task_id: task_id.to_owned(),
            input: input.clone(),
            project_id: project_id.to_owned(),
        })
    }

    fn cancel_artifact_import(&self, import_id: &str, project_id: &str) -> Answer<()> {
        self.ask(local_artifacts::CancelImport {
            import_id: import_id.to_owned(),
            project_id: project_id.to_owned(),
        })
    }

    fn copy_artifact_link(
        &self,
        task_id: &str,
        url: &str,
        project_id: &str,
    ) -> Answer<ArtifactLinkCopy> {
        self.ask(local_artifacts::SnapshotOriginal {
            task_id: task_id.to_owned(),
            url: url.to_owned(),
            project_id: project_id.to_owned(),
        })
    }

    fn retake_artifact_original(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
    ) -> Answer<()> {
        self.ask_only(local_artifacts::RetakeOriginal {
            task_id: task_id.to_owned(),
            artifact_id: artifact_id.to_owned(),
            project_id: project_id.to_owned(),
        })
    }

    fn publish_artifact(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Answer<()> {
        self.ask(local_artifacts::Publish {
            task_id: task_id.to_owned(),
            artifact_id: artifact_id.to_owned(),
            version,
            project_id: project_id.to_owned(),
        })
    }
}

impl MonitorWindow for AppWindow {
    fn monitor_snapshot(&self) -> Answer<MonitorSnapshot> {
        self.ask(monitor::GetSnapshot {})
    }

    fn subscribe_monitor(&self) -> Answer<MonitorSnapshot> {
        self.ask(monitor::Subscribe {})
    }

    fn unsubscribe_monitor(&self) -> Answer<()> {
        self.ask(monitor::Unsubscribe {})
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

impl SessionReplicaWindow for AppWindow {
    fn list_sessions(&self) -> Answer<Vec<Session>> {
        self.ask(sessions::List {})
    }

    fn session_usage(&self, project_id: Option<&str>) -> Answer<IndexMap<String, SessionUsage>> {
        self.ask(sessions::GetUsage {
            project_id: project_id.map(str::to_owned),
        })
    }

    fn session_activity(&self) -> Answer<IndexMap<String, ActivityState>> {
        self.ask(sessions::GetActivity { project_id: None })
    }

    fn session_activity_reasons(&self) -> Answer<IndexMap<String, ActivityReason>> {
        self.ask(sessions::GetActivityReasons { project_id: None })
    }

    fn session_events(
        &self,
        project_id: Option<&str>,
    ) -> Answer<IndexMap<String, Vec<SessionEvent>>> {
        self.ask(sessions::GetEventsCache {
            project_id: project_id.map(str::to_owned),
        })
    }

    fn session_first_output(&self) -> Answer<IndexMap<String, bool>> {
        self.ask(sessions::GetFirstOutput {})
    }

    fn spawn_progress(&self) -> Answer<IndexMap<String, String>> {
        self.ask(tasks::GetSpawnProgress {})
    }

    fn session_message_trails(&self) -> Answer<IndexMap<String, Vec<AssistantMessageTrailEntry>>> {
        self.ask(sessions::GetMessageTrails {})
    }

    fn session_queue(&self) -> Answer<QueueSnapshot> {
        self.ask(sessions::GetQueueSnapshot {})
    }

    fn spawn_session(&self, input: &Value, project_id: Option<&str>) -> Answer<Session> {
        self.ask_json::<sessions::Spawn>(json!({ "input": input, "projectId": project_id }))
    }

    fn kill_session(&self, session_id: &str) -> Answer<()> {
        self.ask(sessions::Kill {
            session_id: session_id.to_owned(),
        })
    }

    fn reset_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.ask(sessions::Reset {
            task_id: task_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn suspend_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.ask(sessions::Suspend {
            task_id: task_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn resume_session(
        &self,
        task_id: &str,
        resume_prompt: Option<&str>,
        project_id: Option<&str>,
    ) -> Answer<Option<Session>> {
        self.ask(sessions::Resume {
            task_id: task_id.to_owned(),
            resume_prompt: resume_prompt.map(str::to_owned),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn resume_session_on_open(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.ask(sessions::ResumeOnOpen {
            task_id: task_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn live_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<Option<Session>> {
        self.ask(sessions::Reconcile {
            task_id: task_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn report_sync_failure(&self, fetch: &'static str, error: &CaughtError) {
        let part = IndexMap::from([("fetch".to_owned(), fetch.into())]);
        let contexts = HandledErrorContexts::from([("session_sync".to_owned(), part)]);
        self.parts
            .failures
            .report_renderer_failure("session_sync", "fetch", error, contexts);
    }

    fn claim_terminal_focus(&self, session_id: Option<&str>) {
        self.claim_focus(session_id);
    }
}

impl UsageDashboardWindow for AppWindow {
    fn dashboard_stats(
        &self,
        scope: &UsageStatsScope,
        period: &OrUnknown<UsageTimePeriod>,
        drill: Option<UsageDayDrill>,
        custom_window: Option<UsageCustomWindow>,
    ) -> Answer<UsageDashboardStats> {
        self.ask_json::<usage::GetDashboardStats>(json!({
            "scope": scope,
            "period": period,
            "drill": drill,
            "customWindow": custom_window,
        }))
    }
}

impl WorkflowWindow for AppWindow {
    fn list_workflows(&self, project_id: &str) -> Answer<Vec<WorkflowSummary>> {
        self.ask(workflows::List {
            project_id: project_id.to_owned(),
        })
    }

    fn list_all_workflows(&self) -> Answer<Vec<WorkflowListEntry>> {
        self.ask(workflows::ListAll {})
    }

    fn list_supersessions(&self, project_id: &str) -> Answer<Vec<WorkflowSupersession>> {
        self.ask(workflows::ListSupersessions {
            project_id: project_id.to_owned(),
        })
    }

    fn workflow_detail(&self, project_id: &str, workflow_id: &str) -> Answer<WorkflowDetail> {
        self.ask(workflows::Get {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
        })
    }

    fn create_workflow(&self, project_id: &str, source_task_id: Option<&str>) -> Answer<Workflow> {
        self.ask(workflows::Create {
            project_id: project_id.to_owned(),
            source_task_id: source_task_id.map(str::to_owned),
        })
    }

    fn rename_workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
        title: &str,
    ) -> Answer<Workflow> {
        self.ask(workflows::Rename {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            title: title.to_owned(),
        })
    }

    fn delete_workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
        options: Option<&WorkflowDeleteOptions>,
    ) -> Answer<WorkflowDeleteReport> {
        self.ask(workflows::Delete {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            options: options.cloned(),
        })
    }

    fn start_workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
        reset_task_ids: &[String],
    ) -> Answer<WorkflowStartReport> {
        self.ask(workflows::Start {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            reset_task_ids: reset_task_ids.to_vec(),
        })
    }

    fn pause_workflow(&self, project_id: &str, workflow_id: &str) -> Answer<WorkflowPauseReport> {
        self.ask(workflows::Pause {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
        })
    }

    fn resume_workflow(&self, project_id: &str, workflow_id: &str) -> Answer<WorkflowResumeReport> {
        self.ask(workflows::Resume {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
        })
    }

    fn add_workflow_task(
        &self,
        project_id: &str,
        workflow_id: &str,
        input: &WorkflowTaskInput,
    ) -> Answer<String> {
        self.ask(workflows::AddTask {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            input: input.clone(),
        })
    }

    fn update_workflow_task(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        edit: &WorkflowTaskEdit,
    ) -> Answer<()> {
        self.ask_json::<workflows::UpdateTask>(json!({
            "projectId": project_id,
            "workflowId": workflow_id,
            "key": key,
            "input": edit,
        }))
    }

    fn remove_workflow_task(&self, project_id: &str, workflow_id: &str, key: &str) -> Answer<()> {
        self.ask(workflows::RemoveTask {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            key: key.to_owned(),
        })
    }

    fn set_workflow_link(
        &self,
        project_id: &str,
        workflow_id: &str,
        blocker_key: &str,
        blocked_key: &str,
        linked: bool,
    ) -> Answer<()> {
        self.ask(workflows::SetLink {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            blocker_key: blocker_key.to_owned(),
            blocked_key: blocked_key.to_owned(),
            linked,
        })
    }

    fn list_join_candidates(
        &self,
        project_id: &str,
        workflow_id: &str,
        board_project_id: &str,
    ) -> Answer<Vec<WorkflowJoinCandidate>> {
        self.ask(workflows::ListJoinCandidates {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            board_project_id: board_project_id.to_owned(),
        })
    }

    fn add_card_blocker(
        &self,
        project_id: &str,
        workflow_id: &str,
        blocked_key: &str,
        card: &BlockerCard,
    ) -> Answer<()> {
        self.ask(workflows::AddCardBlocker {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            blocked_key: blocked_key.to_owned(),
            card_project_id: card.project_id.clone(),
            card_task_id: card.task_id.clone(),
        })
    }

    fn set_workflow_route(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        swimlane_ids: &[String],
    ) -> Answer<()> {
        self.ask(workflows::SetRoute {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            key: key.to_owned(),
            swimlane_ids: swimlane_ids.to_vec(),
        })
    }

    fn set_workflow_wait(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        swimlane_ids: &[String],
    ) -> Answer<()> {
        self.ask(workflows::SetWait {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            key: key.to_owned(),
            swimlane_ids: swimlane_ids.to_vec(),
        })
    }

    fn set_task_plan_approval(
        &self,
        project_id: &str,
        workflow_id: &str,
        key: &str,
        plan_approval: Option<PlanApproval>,
    ) -> Answer<()> {
        self.ask(workflows::SetTaskPlanApproval {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            key: key.to_owned(),
            plan_approval,
        })
    }

    fn set_workflow_positions(
        &self,
        project_id: &str,
        workflow_id: &str,
        positions: Option<&[WorkflowCanvasPosition]>,
    ) -> Answer<()> {
        self.ask(workflows::SetPositions {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            positions: positions.map(<[_]>::to_vec),
        })
    }

    fn open_workflow_agent(
        &self,
        project_id: &str,
        workflow_id: &str,
        grid: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus> {
        self.ask(workflows::AgentOpen {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            cols: grid.map(|grid| grid.cols.into()),
            rows: grid.map(|grid| grid.rows.into()),
        })
    }

    fn resume_workflow_agent(
        &self,
        project_id: &str,
        workflow_id: &str,
        grid: Option<TerminalGrid>,
    ) -> Answer<WorkflowAgentStatus> {
        self.ask(workflows::AgentResume {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
            cols: grid.map(|grid| grid.cols.into()),
            rows: grid.map(|grid| grid.rows.into()),
        })
    }

    fn pause_workflow_agent(&self, project_id: &str, workflow_id: &str) -> Answer<()> {
        self.ask(workflows::AgentPause {
            project_id: project_id.to_owned(),
            workflow_id: workflow_id.to_owned(),
        })
    }
}

impl WorkflowsPageWindow for AppWindow {
    fn close_workflow_windows(&self) {
        let layer = &self.parts.windows.workflows;
        let open: Vec<String> = layer.get().windows.keys().cloned().collect();
        for window_id in open {
            layer.close_window(&window_id);
        }
    }

    fn focus_workflows_pop_out(&self) -> Answer<()> {
        self.ask_only(pop_out::Focus {
            descriptor: PopOutDescriptor::Workflows(PopOutWorkflowsParams::default()),
        })
    }
}
