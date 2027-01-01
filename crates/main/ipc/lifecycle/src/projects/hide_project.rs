//! `hide-project.ts`: a project whose SSH host is removed stops, and leaves the running app.

use std::fmt;
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, join_all};
use indexmap::IndexSet;
use kangentic_pr::refresh_scheduler::PrRefreshScheduler;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::{is_design_agent_session, is_shell_pane_session};
use kangentic_shared_types::{Project, Session};

use crate::app::{Failure, HANDLER_STEP, OpenProject, Reports, Sessions};
use crate::projects::pending_conversation_expired::PendingConversationExpired;
use crate::tasks::task_windows::TaskWindows;

/// The parts of the app that work on a project by themselves.
pub trait ProjectWork {
    /// `pauseWorkflowsOfProject`
    fn pause_workflows<'a>(&'a self, project_id: &'a str) -> LocalBoxFuture<'a, ()>;

    /// `endWorkflowAgentsOfProject`
    fn end_workflow_agents<'a>(&'a self, project_id: &'a str) -> LocalBoxFuture<'a, ()>;

    /// `endDesignAgentsOfProject`
    fn end_design_agents<'a>(
        &'a self,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>>;

    /// `pauseTaskSession(context, taskId, { projectId, suspendedBy: 'system' })`
    fn pause_task<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>>;

    /// `gitFetchScheduler.stop`
    fn stop_fetches(&self, project_id: &str);

    /// `retrievalService.stop`
    fn stop_retrieval(&self, project_id: &str);

    /// `retrievalService.reconcileEmbedWorker`
    fn reconcile_embed_worker(&self);

    /// `boardConfigManager.detach`
    fn detach_board_config(&self);

    /// Takes the project out of `recoveredProjects` and `snapshottedProjects`.
    fn forget_that_it_was_opened(&self, project_id: &str);

    /// `forgetCommandTerminalRestore`
    fn forget_command_terminal_restore(&self, project_id: &str);
}

/// `prRefreshScheduler`
pub trait PullRequestRefresh {
    /// Stops looking at the pull requests of the project, when it is the one that is looked at.
    fn stop(&self, project_id: &str);
}

impl PullRequestRefresh for PrRefreshScheduler {
    fn stop(&self, project_id: &str) {
        Self::stop(self, Some(project_id));
    }
}

#[derive(Clone)]
pub struct HideProject {
    pub work: Rc<dyn ProjectWork>,
    pub pull_requests: Rc<dyn PullRequestRefresh>,
    pub sessions: Rc<dyn Sessions>,
    pub open: Rc<dyn OpenProject>,
    pub windows: TaskWindows,
    pub expired: Rc<PendingConversationExpired>,
    pub reports: Rc<dyn Reports>,
}

impl HideProject {
    /// `suspendProjectForHiding`: pauses and ends whatever runs in the project.
    ///
    /// # Errors
    /// When the board cannot be read, or a shell or a Design agent does not end. A task that does not pause is
    /// reported, and the others go on.
    pub async fn suspend(
        &self,
        project: &Project,
        list_task_ids: impl FnOnce() -> Result<Vec<String>, Failure>,
    ) -> Result<(), Failure> {
        self.work.pause_workflows(&project.id).await;
        let sessions: Vec<Session> = self
            .sessions
            .list()
            .into_iter()
            .filter(|session| session.project_id == project.id)
            .collect();
        let is_transient = |session: &Session| session.transient == Some(true);
        let mut task_ids: IndexSet<String> = list_task_ids()?.into_iter().collect();
        let of_tasks = sessions.iter().filter(|session| !is_transient(session));
        task_ids.extend(of_tasks.map(|session| session.task_id.clone()));
        let pauses: Vec<_> = task_ids
            .iter()
            .map(|task_id| (task_id, self.work.pause_task(&project.id, task_id)))
            .collect();
        join_all(pauses.into_iter().map(async |(task_id, pause)| {
            if let Err(error) = pause.await {
                let tags = [("area", "projects"), ("step", "hide_suspend")];
                self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
                tracing::warn!(
                    "[remote] could not suspend task {} of {}: {error}",
                    js::first_units(task_id, 8),
                    project.name
                );
            }
        }))
        .await;
        for session in &sessions {
            if is_transient(session)
                && !is_shell_pane_session(session)
                && !is_design_agent_session(session)
            {
                self.sessions.end_command_terminal(&session.id);
            }
        }
        let shells = sessions
            .iter()
            .filter(|session| is_shell_pane_session(*session));
        // The original goes on as soon as one fails, while the others still end. Here they all end first.
        let ended = join_all(shells.map(|session| self.sessions.end_shell_pane(&session.id))).await;
        ended.into_iter().collect::<Result<(), Failure>>()?;
        self.work.end_workflow_agents(&project.id).await;
        self.work.end_design_agents(&project.id).await
    }

    /// `takeHiddenProjectOutOfApp`
    pub fn take_out_of_app(&self, project: &Project) {
        let project_id = project.id.as_str();
        self.pull_requests.stop(project_id);
        self.work.stop_fetches(project_id);
        self.work.stop_retrieval(project_id);
        self.expired.clear(project_id);
        self.windows.close_of_project(project_id);
        if self.open.id().as_deref() == Some(project_id) {
            self.work.detach_board_config();
            self.open.close();
            self.work.reconcile_embed_worker();
        }
        self.work.forget_that_it_was_opened(project_id);
        self.work.forget_command_terminal_restore(project_id);
    }
}

impl fmt::Debug for HideProject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HideProject")
            .finish_non_exhaustive()
    }
}
