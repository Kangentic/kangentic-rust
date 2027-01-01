//! What belongs to a task beside its agent, what a message can say about it, and the counts, as the crates below
//! have them.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_launch::board_prompts::PromptVarsHost;
use kangentic_agent_launch::prompt::{
    TaskVarsInput, TemplateMove, TemplateVars, resolve_task_template_vars,
};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::{OnboardingMilestone, UsageAnalytics, UsageEvents};
use kangentic_app_traits::ProjectDatabases;
use kangentic_artifacts::artifacts::view_state::close_artifacts_view;
use kangentic_artifacts::outside::ProjectArtifactIndex;
use kangentic_artifacts::service::{LocalArtifacts, TaskArtifactIndex};
use kangentic_design_serve::DesignServes;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::DesignAgentEnds;
use kangentic_ipc_task_lifecycle::tasks::task_windows::TaskWindows;
use kangentic_pr::linking::PrLinks;
use kangentic_remote_hosts::disk::Disk;
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::files::host_attachments::with_attachments_on_host;
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_types::Task;
use tokio_util::sync::CancellationToken;

use super::outside::{MoveAnalytics, MoveVariables, TaskBelongings, Work};
use crate::app::{Failure, KeptRepos, ProjectRepos};
use crate::sessions::launches::TaskProject;

/// The real [`MoveVariables`]. `Host` says what the variables stand for, as it does for the starts of agents.
pub struct AppMoveVariables<Host> {
    pub host: Rc<Host>,
    pub repos: ProjectRepos,
    pub hosts: ProjectHosts,
    pub disk: Arc<dyn Disk>,
}

impl<Host: PromptVarsHost> MoveVariables for AppMoveVariables<Host> {
    fn default_base_branch(&self, project_path: Option<&str>) -> String {
        self.host.default_base_branch(project_path)
    }

    fn of_move(
        &self,
        project: &TaskProject,
        task: &Task,
        attachment_paths: &[String],
        base_branch: &str,
        task_move: Option<&TemplateMove>,
    ) -> Result<TemplateVars, Failure> {
        let name = self
            .repos
            .projects
            .get(&project.id)?
            .map(|project| project.name);
        let project_path = project.path.as_deref();
        let workflow = self.host.workflow_facts(task, &project.id);
        let design_guide = self.host.design_guide(project_path);
        let input = TaskVarsInput {
            task,
            default_base_branch: base_branch,
            attachment_paths,
            dev_port: self.host.dev_port(&task.id),
            project_path,
            project_name: name.as_deref(),
            task_move,
            agent_reply: None,
            workflow: workflow.as_ref(),
            design_guide: design_guide.as_deref(),
        };
        Ok(resolve_task_template_vars(&input, &*self.host))
    }

    fn with_attachments_on_host<'a>(
        &'a self,
        project_path: Option<&'a str>,
        attachment_paths: &'a [String],
        mut vars: TemplateVars,
        signal: &'a CancellationToken,
    ) -> Work<'a, TemplateVars> {
        Box::pin(async move {
            let called_off = || {
                let is_called_off = signal.is_cancelled();
                is_called_off.then(|| HostError::named("AbortError", "This operation was aborted"))
            };
            let text = vars.get("attachments").cloned();
            let copying = with_attachments_on_host(
                &self.hosts,
                &self.disk,
                project_path,
                attachment_paths,
                text,
                Some(&called_off),
            );
            if let Some(text) = copying.await? {
                vars.insert("attachments".to_owned(), text);
            }
            Ok(vars)
        })
    }
}

/// `endTaskShellPanes`, for the task with this id.
pub type ShellPaneEnds = Rc<dyn Fn(&str) -> LocalBoxFuture<'static, Result<(), Failure>>>;

/// The real [`TaskBelongings`].
#[derive(Clone)]
pub struct AppBelongings {
    pub repos: ProjectRepos,
    pub windows: TaskWindows,
    pub serves: DesignServes,
    pub designers: Rc<dyn DesignAgentEnds>,
    pub artifacts: LocalArtifacts,
    pub databases: Arc<dyn ProjectDatabases>,
    pub links: PrLinks,
    /// `abortBacklogPromotion`
    pub abort_promotion: Rc<dyn Fn(&str)>,
    pub shell_panes: ShellPaneEnds,
}

impl TaskBelongings for AppBelongings {
    fn abort_promotion(&self, task_id: &str) {
        (self.abort_promotion)(task_id);
    }

    fn forget_design_browser(&self, task_id: &str) {
        self.windows.browsers.forget_design_browser(task_id);
    }

    fn stop_design_serve(&self, task_id: &str, to_swimlane_id: &str) -> Work<'static, ()> {
        let serves = self.serves.clone();
        let (task_id, lane_id) = (task_id.to_owned(), to_swimlane_id.to_owned());
        Box::pin(async move {
            serves
                .stop_design_serve_if_left_column(&task_id, &lane_id)
                .await;
            Ok(())
        })
    }

    fn end_design_agent<'a>(&'a self, project_id: &'a str, task_id: &'a str) -> Work<'a, ()> {
        self.designers.end_for(Some(project_id), task_id)
    }

    fn close_windows(&self, project_id: &str, task_id: &str) {
        self.windows.close(Some(project_id), task_id);
    }

    fn end_shell_panes<'a>(&'a self, task_id: &'a str) -> Work<'a, ()> {
        (self.shell_panes)(task_id)
    }

    fn close_artifacts_view(&self, project_id: &str, task_id: &str) -> Result<(), Failure> {
        let mut closed = None;
        {
            let repos = self.repos.of(Some(project_id))?;
            close_artifacts_view(&repos.tasks(), project_id, task_id, |event| {
                closed = Some(event)
            })?;
        }
        // Told once the database is free, because a listener may read it.
        if let Some(event) = closed {
            self.artifacts.changed().emit(&event);
        }
        Ok(())
    }

    fn remove_artifacts(&self, project: &TaskProject, task_id: &str) {
        let artifacts = self.artifacts.clone();
        let index: Arc<dyn TaskArtifactIndex> = Arc::new(ProjectArtifactIndex {
            databases: self.databases.clone(),
            project_id: project.id.clone(),
        });
        let (project, task_id) = (project.clone(), task_id.to_owned());
        tokio::spawn(async move {
            let path = project.path.as_deref();
            artifacts
                .remove_task_artifacts_on_done(&project.id, path, &index, &task_id)
                .await;
        });
    }

    fn forget_pr_link(&self, project_id: &str, snapshot: &Task) -> Result<(), Failure> {
        let repos = self.repos.kept(project_id)?;
        self.links
            .forget_pr_link_on_todo_reset(&repos.tasks(), snapshot, project_id)?;
        Ok(())
    }

    fn auto_link_pr(&self, project_id: &str, task_id: &str) {
        self.links.auto_link_pr_for_task(task_id, Some(project_id));
    }
}

/// The real [`MoveAnalytics`].
#[derive(Clone)]
pub struct AppMoveAnalytics {
    pub events: Arc<dyn UsageEvents>,
    pub usage: Arc<UsageAnalytics>,
}

impl MoveAnalytics for AppMoveAnalytics {
    fn track_event(&self, name: &str, props: UmamiProps) {
        self.events.track_event(name, Some(props));
    }

    fn track_milestone(&self, step: OnboardingMilestone) {
        self.usage.track_milestone(step);
    }
}

impl<Host> fmt::Debug for AppMoveVariables<Host> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppMoveVariables")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppBelongings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppBelongings")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppMoveAnalytics {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppMoveAnalytics")
            .finish_non_exhaustive()
    }
}
