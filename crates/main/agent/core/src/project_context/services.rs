//! What a project's tools start and read of its tasks: their agents, automations, reports and running work.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::app::{RunGroupOf, TaskReportOptions, TaskRunningWork};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{AutoSpawnOptions, AutoSpawns};
use kangentic_ipc_task_lifecycle::agents::column_run_groups::RunGroups;
use kangentic_ipc_task_lifecycle::app::ColumnSlots;
use kangentic_ipc_task_lifecycle::automations::automation_run_again::AutomationsAgain;
use kangentic_ipc_task_lifecycle::tasks::task_report::{
    TaskReportReadOptions, TaskReports as AppTaskReports,
};
use kangentic_ipc_task_lifecycle::tasks::task_running_work::{
    WorktreeLook, read_task_running_work,
};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_types::ipc::{TASK_CREATED_BY_AGENT, TASK_SESSION_RESYNC};
use kangentic_shared_types::{AutomationRunAgainResult, Task, TaskReport};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_workflows::app::Sessions;

use super::{ContextError, ProjectContext, started};

/// What the app does for its tasks, of every project.
pub trait TaskServices {
    /// `autoSpawnForTask`: starts the task's agent, when its column runs one.
    ///
    /// # Errors
    /// When it did not start.
    fn start_agent(
        &self,
        project_id: &str,
        task: &Task,
        column_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), ContextError>>;

    /// `runAutomationAgain`
    ///
    /// # Errors
    /// When it could not be started. One that ran and failed is an answer.
    fn run_automation<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        automation_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<AutomationRunAgainResult, ContextError>>;

    /// `readRunGroups`: as they are now.
    fn run_groups(&self, project_id: &str) -> RunGroupOf;

    /// `readTaskReport`
    ///
    /// # Errors
    /// When the project's database cannot be read.
    fn report<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        options: TaskReportOptions,
    ) -> LocalBoxFuture<'a, Result<TaskReport, ContextError>>;

    /// `readTaskRunningWork`, of a task whose project is in this folder.
    fn running_work<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, TaskRunningWork>;

    /// `hasLiveOrStartingSession`
    fn is_live_or_starting(&self, task_id: &str) -> bool;
}

impl ProjectContext {
    /// `onTaskCreated`. The start of the task's agent is under way when it answers, and nobody waits for it.
    pub fn task_created(&self, task: &Task, column_name: &str, column_id: &str) {
        self.push(TASK_CREATED_BY_AGENT, &[&task.id, &task.title, column_name]);
        self.board_changed(BoardChange::TaskCreated, vec![task.id.clone()]);
        self.report_agent_links(task);
        let services = &self.app.task_services;
        let starting = started(services.start_agent(&self.project_id, task, column_id));
        let context = self.clone();
        self.app.background.spawn(Box::pin(async move {
            if let Err(error) = starting.await {
                tracing::error!("[mcp-http auto-spawn] Failed: {error}");
            }
            // The push above made the board read itself before the start wrote the agent, worktree and session.
            context.push(TASK_SESSION_RESYNC, &[]);
        }));
    }

    /// `onRunAutomation`
    ///
    /// # Errors
    /// When it could not be started. One that ran and failed is an answer.
    pub async fn run_automation(
        &self,
        automation_id: &str,
        task_id: &str,
    ) -> Result<AutomationRunAgainResult, ContextError> {
        let services = &self.app.task_services;
        services
            .run_automation(&self.project_id, task_id, automation_id)
            .await
    }

    /// `readRunGroups`
    #[must_use]
    pub fn task_run_groups(&self) -> RunGroupOf {
        self.app.task_services.run_groups(&self.project_id)
    }

    /// `readTaskReport`
    ///
    /// # Errors
    /// When the project's database cannot be read.
    pub async fn task_report(
        &self,
        task_id: &str,
        options: TaskReportOptions,
    ) -> Result<TaskReport, ContextError> {
        let services = &self.app.task_services;
        services.report(&self.project_id, task_id, options).await
    }

    /// `readTaskRunningWork`. A task of a project that is gone is read in the folder of this one.
    ///
    /// # Errors
    /// When the app's projects cannot be read.
    pub async fn task_running_work(
        &self,
        task: &Task,
        owner_project_id: &str,
    ) -> Result<TaskRunningWork, ContextError> {
        let has_worktree = task
            .worktree_path
            .as_deref()
            .is_some_and(|path| !path.is_empty());
        let has_base = task
            .resolved_base_branch
            .as_deref()
            .is_some_and(|base| !base.is_empty());
        // Only the search for the base of a worktree needs the folder.
        let owner = if owner_project_id == self.project_id || !has_worktree || has_base {
            None
        } else {
            self.app.projects.get(owner_project_id)?
        };
        let project_path = owner.map_or_else(|| self.project_path.clone(), |owner| owner.path);
        Ok(self
            .app
            .task_services
            .running_work(task, &project_path)
            .await)
    }
}

/// The app's own services.
#[derive(Clone)]
pub struct AppTaskServices {
    pub starts: AutoSpawns,
    pub automations: AutomationsAgain,
    pub slots: Rc<dyn ColumnSlots>,
    pub sessions: Rc<dyn Sessions>,
    pub progress: Rc<SpawnProgress>,
    pub reports: AppTaskReports,
    /// Git, as it looks at a worktree.
    pub worktrees: Rc<dyn WorktreeLook>,
}

fn read_options(options: TaskReportOptions) -> TaskReportReadOptions {
    let usual = TaskReportReadOptions::default();
    let limit = options.commit_limit;
    TaskReportReadOptions {
        commit_limit: limit.map_or(usual.commit_limit, |limit| {
            // More commits than that are all of them.
            u32::try_from(limit).unwrap_or(u32::MAX).into()
        }),
        include_ledger: !options.without_ledger,
        include_index: !options.without_index,
    }
}

/// The report, read as the command asks for it.
async fn read_report(
    reports: &AppTaskReports,
    project_id: &str,
    task_id: &str,
    options: TaskReportOptions,
) -> Result<TaskReport, ContextError> {
    let reading = reports.read(project_id, task_id, read_options(options));
    reading.await.map_err(ContextError::App)
}

impl TaskServices for AppTaskServices {
    fn start_agent(
        &self,
        project_id: &str,
        task: &Task,
        column_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), ContextError>> {
        let (starts, project_id) = (self.starts.clone(), project_id.to_owned());
        let (task_id, title, column_id) =
            (task.id.clone(), task.title.clone(), column_id.to_owned());
        Box::pin(async move {
            let options = AutoSpawnOptions::default();
            let starting = starts.start(&project_id, &task_id, &title, &column_id, options);
            starting.await.map_err(ContextError::App)
        })
    }

    fn run_automation<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        automation_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<AutomationRunAgainResult, ContextError>> {
        Box::pin(async move {
            let running = self.automations.run(project_id, task_id, automation_id);
            running.await.map_err(ContextError::App)
        })
    }

    fn run_groups(&self, project_id: &str) -> RunGroupOf {
        let groups = RunGroups::read(&*self.slots, &self.progress, project_id);
        Box::new(move |task_id| groups.of(task_id))
    }

    fn report<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        options: TaskReportOptions,
    ) -> LocalBoxFuture<'a, Result<TaskReport, ContextError>> {
        Box::pin(read_report(&self.reports, project_id, task_id, options))
    }

    fn running_work<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, TaskRunningWork> {
        let git = &self.starts.git;
        Box::pin(read_task_running_work(
            &*self.worktrees,
            task,
            |task| git.effective_base_branch(task, project_path),
            |task_id| self.is_live_or_starting(task_id),
        ))
    }

    fn is_live_or_starting(&self, task_id: &str) -> bool {
        self.sessions.has_live_or_starting(task_id)
    }
}

#[cfg(test)]
mod report_tests;

#[cfg(test)]
mod tests {
    use kangentic_shared_types::Number;

    use super::*;

    #[test]
    fn a_report_is_read_whole_unless_the_command_says_otherwise() {
        assert_eq!(
            read_options(TaskReportOptions::default()),
            TaskReportReadOptions::default()
        );
        let options = TaskReportOptions {
            commit_limit: Some(5),
            without_ledger: true,
            without_index: false,
        };
        let expected = TaskReportReadOptions {
            commit_limit: Number::new(5.0),
            include_ledger: false,
            include_index: true,
        };
        assert_eq!(read_options(options), expected);
    }
}
