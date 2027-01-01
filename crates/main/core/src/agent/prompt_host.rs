//! What the variables of a prompt stand for, such as `{{title}}` or `{{port}}`.

use std::sync::Arc;

use kangentic_agent_launch::board_prompts::{PromptProject, PromptVarsHost, VarsFailure};
use kangentic_agent_launch::prompt::{
    RemoteAgentPaths, TaskVarsHost, WorkflowLines, WorkflowXmlInput,
};
use kangentic_artifacts::artifacts::design_guide_delivery::configured_design_guide;
use kangentic_boards_gitlab::GitLabAccounts;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{AttachmentRepository, DevPortRepository, LocalAttachmentFiles};
use kangentic_dev_ports::get_dev_port_for_task;
use kangentic_ipc_handlers::tasks::git_stats_capture::resolve_default_base_branch;
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_shared_content::artifacts::design_guide_block::design_guide_block;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::Task;
use kangentic_workflows::app::{Databases, Projects};
use kangentic_workflows::{WORKFLOW_NEEDS_OWNER_LINE, WORKFLOW_NO_CHANGES_LINE};

use crate::outside::Log;
use crate::remote::hosts::HostsLater;
use crate::shared::{AppProjects, AppSettings};
use crate::workflows::WorkflowsLater;
use kangentic_pty_session_access::typing::Later;

/// See the module.
#[derive(Clone)]
pub struct PromptHost {
    pub projects: AppProjects,
    pub settings: AppSettings,
    pub workflows: WorkflowsLater,
    /// Made after the first who asks.
    pub gitlab: Later<GitLabAccounts>,
    pub hosts: HostsLater,
}

/// The paths of a project on a host.
struct PathsThere(AgentPaths);

impl RemoteAgentPaths for PathsThere {
    fn project_folder(&self) -> String {
        self.0.project_folder.clone()
    }

    fn to_agent(&self, path: &str) -> String {
        self.0.to_agent(path)
    }
}

impl TaskVarsHost for PromptHost {
    /// The original throws when the projects cannot be read. This cannot, so the log says it.
    fn remote_paths(&self, project_path: &str) -> Option<Box<dyn RemoteAgentPaths + '_>> {
        match self.hosts.project_hosts().paths_of(project_path) {
            Ok(paths) => paths
                .host_id
                .is_some()
                .then(|| Box::new(PathsThere(paths)) as Box<dyn RemoteAgentPaths>),
            Err(error) => {
                tracing::error!("[remote] a prompt cannot tell where its project is: {error}");
                None
            }
        }
    }

    fn issue_link_servers(&self) -> IssueLinkServers {
        let sites = self.gitlab.get().map(GitLabAccounts::connected_sites);
        IssueLinkServers {
            gitlab: sites.unwrap_or_default().into_iter().collect(),
        }
    }

    fn design_guide_block(&self, guide: &str) -> String {
        design_guide_block(guide)
    }

    fn workflow_lines(&self) -> WorkflowLines<'_> {
        WorkflowLines {
            needs_owner: WORKFLOW_NEEDS_OWNER_LINE,
            no_changes: WORKFLOW_NO_CHANGES_LINE,
        }
    }
}

impl PromptVarsHost for PromptHost {
    fn project(&self, project_id: &str) -> Result<Option<PromptProject>, VarsFailure> {
        let project = Projects::get(&self.projects, project_id)?;
        Ok(project.map(|project| PromptProject {
            name: project.name,
            path: project.path,
        }))
    }

    fn default_base_branch(&self, project_path: Option<&str>) -> String {
        resolve_default_base_branch(&self.settings, &self.settings, project_path)
    }

    fn attachment_paths(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Vec<String>, VarsFailure> {
        let database = Databases::get(&self.projects, project_id)?;
        let attachments =
            AttachmentRepository::new(&database, &SystemStamps, &LocalAttachmentFiles);
        Ok(attachments.get_paths_for_task(task_id)?)
    }

    fn dev_port(&self, task_id: &str) -> Option<u16> {
        let global = Arc::clone(&self.projects.databases);
        let global = global.global_when_needed();
        let ports = DevPortRepository::new(&global, &SystemStamps, &self.projects.dev_ports, &Log);
        get_dev_port_for_task(&ports, task_id)
    }

    fn workflow_facts(&self, task: &Task, project_id: &str) -> Option<WorkflowXmlInput> {
        self.workflows.made()?.prompt_facts(task, Some(project_id))
    }

    fn design_guide(&self, project_path: Option<&str>) -> Option<String> {
        Some(configured_design_guide(&self.settings, project_path))
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_agent_common::Platform;
    use kangentic_automations::turn_end::turn_app::CommentHost as _;
    use kangentic_ipc_handlers::browser::captures::Captures;
    use kangentic_run_guard::RunGuard;
    use kangentic_shared_types::ProjectRemote;
    use tokio::runtime::Handle;
    use tokio::task::LocalSet;

    use super::*;
    use crate::desk::Desk;

    #[tokio::test]
    async fn an_agent_on_a_host_is_told_the_paths_there_and_gets_a_long_diff_in_the_message() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
        let desk = LocalSet::new()
            .run_until(async { Desk::new(&guard, Handle::current(), timers) })
            .await
            .unwrap();
        let project = desk.first_project().unwrap().unwrap();
        let prompts = PromptHost {
            projects: AppProjects::new(&desk),
            settings: AppSettings::new(&desk),
            workflows: desk.workflows.clone(),
            gitlab: Later::default(),
            hosts: desk.hosts.clone(),
        };
        let captures = Captures::new(desk.hosts.git());
        assert!(prompts.remote_paths(&project.path).is_none());
        assert!(!captures.is_remote_project(&project.path));

        let remote = ProjectRemote {
            host_id: "host".to_owned(),
            path: "/home/dev/app".to_owned(),
        };
        desk.projects(|projects| projects.set_remote(&project.id, Some(&remote)))
            .unwrap();
        let there = prompts.remote_paths(&project.path).unwrap();
        let picture = Platform::current().join(&[&project.path, ".kangentic", "tasks", "a.png"]);
        assert_eq!(there.project_folder(), "/home/dev/app");
        assert_eq!(
            there.to_agent(&picture),
            "/home/dev/app/.kangentic/tasks/a.png"
        );
        assert!(captures.is_remote_project(&project.path));
    }
}
