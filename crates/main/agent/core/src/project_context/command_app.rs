//! The app as the commands of one project see it: what the project's context answers itself, and what every project
//! shares.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_commands::CommandError;
use kangentic_agent_commands::app::{
    Accounts, App, ArtifactTools, Automations, Branches, CommandReports, DesignGuide, IssueLinks,
    MovedSettings, RunGroupOf, RunningWork, SessionFiles, TaskAgents, TaskChanges, TaskMoveOptions,
    TaskRemoval, TaskReportOptions, TaskReports, TaskRunningWork, TaskWorkflows, Usage,
    WorkflowCalls, WorkflowChecks,
};
use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval};
use kangentic_artifacts::artifacts::outside::ProjectDatabases;
use kangentic_artifacts::outside::ProjectArtifactIndex;
use kangentic_automations::turn_app::TaskAgentState;
use kangentic_database::Stamps;
use kangentic_db_repositories::{AttachmentFiles, FailureLog};
use kangentic_pty_host::dev_ports::{DevPortLedger, PortProbe};
use kangentic_shared_types::{
    AutomationRunAgainResult, GitTaskChangesResult, Swimlane, SwimlaneRole, Task, TaskMoveInput,
    TaskReport,
};
use kangentic_workflows::app::Databases;

use super::{AppAgents, AppOfProject, ProjectContext};

impl TaskChanges for ProjectContext {
    fn created(&self, task: &Task, column_name: &str, column_id: &str) {
        self.task_created(task, column_name, column_id);
    }

    fn updated(&self, task: &Task) {
        self.task_updated(task);
    }

    fn pull_request_changed(&self, task: &Task) {
        self.task_pr_link_changed(task);
    }

    fn settings_changed(&self, task: &Task, moved: MovedSettings) {
        self.task_settings_changed(task, moved);
    }

    fn deleted(&self, task: &Task, session_ids: &[String]) {
        self.task_deleted(task, session_ids);
    }

    fn reordered(&self, column: &Swimlane, task_ids: &[String]) {
        self.tasks_reordered(column, task_ids);
    }

    fn move_task(
        &self,
        input: TaskMoveInput,
        options: TaskMoveOptions,
    ) -> LocalBoxFuture<'static, Result<(), CommandError>> {
        let moving = Self::move_task(self, input, options);
        Box::pin(async move { Ok(moving.await?) })
    }

    fn backlog_changed(&self) {
        Self::backlog_changed(self);
    }

    fn label_colors_changed(&self, colors: &IndexMap<String, String>) {
        Self::label_colors_changed(self, colors);
    }

    fn remove_artifacts(&self, project_path: &str, task_id: &str) -> LocalBoxFuture<'static, ()> {
        self.app.task_artifacts.remove(Some(project_path), task_id)
    }
}

impl Automations for ProjectContext {
    fn run_again<'a>(
        &'a self,
        automation_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<AutomationRunAgainResult, CommandError>> {
        Box::pin(async move { Ok(self.run_automation(automation_id, task_id).await?) })
    }
}

impl RunningWork for ProjectContext {
    fn read<'a>(
        &'a self,
        task: &'a Task,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<TaskRunningWork, CommandError>> {
        Box::pin(async move { Ok(self.task_running_work(task, project_id).await?) })
    }

    fn approval<'a>(
        &'a self,
        caller_session_id: &'a str,
        tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, Result<OwnerApproval, CommandError>> {
        Box::pin(async move { Ok(self.owner_approval(caller_session_id, tasks).await) })
    }
}

impl TaskReports for ProjectContext {
    fn read<'a>(
        &'a self,
        task_id: &'a str,
        options: TaskReportOptions,
    ) -> LocalBoxFuture<'a, Result<TaskReport, CommandError>> {
        Box::pin(async move { Ok(self.task_report(task_id, options).await?) })
    }

    fn changes<'a>(
        &'a self,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<GitTaskChangesResult, CommandError>> {
        Box::pin(async move { Ok(self.task_changes(task_id).await?) })
    }
}

/// The agents of one project's tasks, with the names the registry has for them.
struct ProjectAgents {
    project: Rc<ProjectContext>,
    agents: AppAgents,
}

impl TaskAgents for ProjectAgents {
    fn run_groups(&self) -> RunGroupOf {
        self.project.task_run_groups()
    }

    /// In the original a session that cannot be read fails the whole command. The commands have no error for it
    /// here, so the task reads as one without an agent.
    fn state(&self, task: &Task, role: Option<SwimlaneRole>) -> TaskAgentState {
        let state = self.project.task_agent_state(task, role);
        state.unwrap_or_else(|error| {
            tracing::error!("[MCP] could not read the state of a task's agent: {error}");
            TaskAgentState::None
        })
    }

    fn display_name(&self, agent: &str) -> Option<String> {
        let adapter = self.agents.0.get(agent)?;
        Some(adapter.facts().display_name.to_owned())
    }

    fn note_edit(&self, task: &Task, note: &str) -> Result<TaskAgentState, CommandError> {
        Ok(self.project.note_task_edit(task, note)?)
    }

    fn turn_started_at(&self, session_id: &str) -> Option<i64> {
        self.project.session_turn_started_at(session_id)
    }
}

/// What the commands of one project ask about its tasks' agents.
#[must_use]
pub fn task_agents(project: Rc<ProjectContext>, agents: AppAgents) -> Rc<dyn TaskAgents> {
    Rc::new(ProjectAgents { project, agents })
}

/// What the commands of every project share. The names are those of [`App`].
#[derive(Clone)]
pub struct CommandParts {
    pub stamps: Rc<dyn Stamps>,
    pub failure_log: Rc<dyn FailureLog>,
    pub databases: Rc<dyn Databases>,
    pub agents: AppAgents,
    pub accounts: Rc<dyn Accounts>,
    pub dev_ports: Rc<dyn DevPortLedger>,
    pub port_probe: Rc<dyn PortProbe>,
    pub files: Rc<dyn AttachmentFiles>,
    pub task_removal: TaskRemoval,
    pub workflows: Rc<dyn TaskWorkflows>,
    pub workflow_calls: Rc<dyn WorkflowCalls>,
    pub workflow_checks: Rc<dyn WorkflowChecks>,
    pub branches: Rc<dyn Branches>,
    pub issue_links: Rc<dyn IssueLinks>,
    pub session_files: Rc<dyn SessionFiles>,
    pub usage: Rc<dyn Usage>,
    /// Each project gets an index of its own in place of this one's, over `artifact_rows`.
    pub artifacts: ArtifactTools,
    pub artifact_rows: Arc<dyn ProjectDatabases>,
    pub design_guide: Rc<dyn DesignGuide>,
    pub reports: Rc<dyn CommandReports>,
}

impl fmt::Debug for CommandParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandParts")
            .finish_non_exhaustive()
    }
}

impl CommandParts {
    /// The app for the commands of one project.
    #[must_use]
    pub fn app_of(&self, project: ProjectContext) -> App {
        let parts = self.clone();
        let project = Rc::new(project);
        let agents = Rc::new(parts.agents.clone());
        App {
            stamps: parts.stamps,
            failure_log: parts.failure_log,
            databases: parts.databases,
            platform: project.app.platform,
            paths: project.paths.clone(),
            remote: project.clone(),
            settings: project.clone(),
            prompts: project.clone(),
            columns: project.clone(),
            automations: project.clone(),
            accounts: parts.accounts,
            dev_ports: parts.dev_ports,
            port_probe: parts.port_probe,
            agents: task_agents(project.clone(), parts.agents.clone()),
            running_work: project.clone(),
            knowledge: project.clone(),
            files: parts.files,
            task_changes: project.clone(),
            task_removal: parts.task_removal,
            workflows: parts.workflows,
            workflow_calls: parts.workflow_calls,
            workflow_checks: parts.workflow_checks,
            branches: parts.branches,
            issue_links: parts.issue_links,
            pull_requests: project.clone(),
            agent_registry: Arc::new(parts.agents),
            remote_agents: agents.clone(),
            histories: agents,
            session_files: parts.session_files,
            retrieval: project.app.retrieval.clone(),
            usage: parts.usage,
            agent_slots: project.clone(),
            task_reports: project.clone(),
            artifacts: ArtifactTools {
                index: Arc::new(ProjectArtifactIndex {
                    databases: parts.artifact_rows,
                    project_id: project.project_id.clone(),
                }),
                ..parts.artifacts
            },
            design_guide: parts.design_guide,
            reports: parts.reports,
        }
    }

    /// What [`AppCommands`](super::AppCommands) asks for each call.
    #[must_use]
    pub fn into_app_of_project(self) -> AppOfProject {
        Rc::new(move |project| Rc::new(self.app_of(project)))
    }
}
