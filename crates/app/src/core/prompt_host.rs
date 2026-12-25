//! What the variables of a prompt stand for, such as `{{title}}` or `{{port}}`.

use std::sync::Arc;

use kangentic_agent_launch::board_prompts::{PromptProject, PromptVarsHost};
use kangentic_agent_launch::prompt::{RemoteAgentPaths, TaskVarsHost, WorkflowLines, WorkflowXmlInput};
use kangentic_app_messages::git_stats_capture::resolve_default_base_branch;
use kangentic_boards_jira_gitlab_azure::gitlab::GitLabAccounts;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{AttachmentRepository, DevPortRepository, LocalAttachmentFiles};
use kangentic_diagnostics::artifacts::design_guide_block::design_guide_block;
use kangentic_diagnostics::artifacts::design_guide_delivery::configured_design_guide;
use kangentic_pty_host::dev_ports::get_dev_port_for_task;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::Task;
use kangentic_workflow_core::app::{Databases, Projects};
use kangentic_workflow_core::{WORKFLOW_NEEDS_OWNER_LINE, WORKFLOW_NO_CHANGES_LINE};

use super::live_typing::Later;
use super::outside::Log;
use super::shared::{AppProjects, AppSettings};
use super::workflows::WorkflowsLater;

/// See the module. What cannot be read is left empty, as the prompt goes to an agent all the same.
#[derive(Clone)]
pub struct PromptHost {
    pub projects: AppProjects,
    pub settings: AppSettings,
    pub workflows: WorkflowsLater,
    /// Made after the first who asks.
    pub gitlab: Later<GitLabAccounts>,
}

impl TaskVarsHost for PromptHost {
    /// No project is on another computer here.
    fn remote_paths(&self, _project_path: &str) -> Option<Box<dyn RemoteAgentPaths + '_>> {
        None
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
    fn project(&self, project_id: &str) -> Option<PromptProject> {
        let project = Projects::get(&self.projects, project_id).ok()??;
        Some(PromptProject {
            name: project.name,
            path: project.path,
        })
    }

    fn default_base_branch(&self, project_path: Option<&str>) -> String {
        resolve_default_base_branch(&self.settings, &self.settings, project_path)
    }

    fn attachment_paths(&self, project_id: &str, task_id: &str) -> Vec<String> {
        let Ok(database) = Databases::get(&self.projects, project_id) else {
            return Vec::new();
        };
        let attachments = AttachmentRepository::new(&database, &SystemStamps, &LocalAttachmentFiles);
        attachments.get_paths_for_task(task_id).unwrap_or_default()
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
