//! What the tool server asks of the app outside a project: its projects, how one is added, its worktrees and what it
//! uses.
//!
//! The server answers on threads of its own. What needs the desk's thread goes there and back.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::project_context::AppTools;
use kangentic_agent_mcp_http::request::left_panel::LeftPanel;
use kangentic_agent_mcp_http::request::paths_of_agents::PathsOfAgents;
use kangentic_agent_mcp_http::request::project_resolver::ToolApp;
use kangentic_agent_mcp_http::request::register_project::{RegistrationApp, RegistrationHosts};
use kangentic_agent_mcp_http::tools::diagnostics_tools::{BaseRefs, RunningApp};
use kangentic_agent_mcp_http::{CommandContext, ToolError};
use kangentic_config::config::{BoardApplied, BoardContentApplied, Values};
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::memory::descriptor_table::DescriptorTable;
use kangentic_diagnostics::memory::process_list::ProcessesOfTheApp;
use kangentic_diagnostics::memory::process_metrics::get_process_metrics;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::state::worktree_list::{AgentPaths, projects_to_list};
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_session_handlers::app_thread::AppThread;
use kangentic_ipc_task_handlers::projects::ProjectRows;
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_ipc_task_lifecycle::projects::project_create::{ProjectCreation, ProjectMcpConfig};
use kangentic_ipc_task_lifecycle::projects::project_setup::ensure_local_ignores;
use kangentic_project_boards::NamedBoard;
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_types::{
    AppConfig, ProcessMetrics, ProcessMetricsVersions, Project, ProjectCreateInput, ProjectGroup,
    ProjectOpenByPathOverrides, ProjectRemote, ProjectWorktrees, ipc,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Projects as _;
use rusqlite::Connection;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::remote::hosts::HostsLater;
use crate::shared::AppProjects;
use kangentic_window::pushes::Pushes;

/// What adds a project, on the desk's thread.
pub struct NewProjectsHere {
    pub creation: ProjectCreation,
    pub config: ProjectMcpConfig,
}

/// The app for the tools that add projects and list them.
pub struct ToolsHere {
    pub tools: AppTools,
    pub projects: AppProjects,
    pub worktrees: Worktrees,
    pub new_projects: AppThread<NewProjectsHere>,
    pub hosts: HostsLater,
    pub pushes: Pushes,
}

fn tool_error(error: &WorkflowError) -> ToolError {
    ToolError(caught(error))
}

pub(super) fn closing() -> ToolError {
    ToolError::refused("Kangentic is closing.".to_owned())
}

impl ToolsHere {
    /// Adds a project on the desk's thread.
    fn add(
        &self,
        make: impl AsyncFnOnce(&ProjectCreation) -> Result<Project, Failure> + Send + 'static,
    ) -> BoxFuture<'static, Result<Project, ToolError>> {
        let (tell, told) = oneshot::channel();
        self.new_projects.tell(move |here: &Rc<NewProjectsHere>| {
            let here = Rc::clone(here);
            tokio::task::spawn_local(async move {
                let made = make(&here.creation).await;
                // Nobody waits any more when this fails.
                let _ = tell.send(made.map_err(|error| ToolError(caught(&*error))));
            });
        });
        Box::pin(async move { told.await.unwrap_or_else(|_| Err(closing())) })
    }
}

impl ToolApp for ToolsHere {
    fn projects(&self) -> Result<Vec<Project>, ToolError> {
        self.tools.projects()
    }

    fn groups(&self) -> Result<Vec<ProjectGroup>, ToolError> {
        self.tools.groups()
    }

    fn named_boards(&self, project_id: &str) -> Result<Vec<NamedBoard>, ToolError> {
        self.tools.named_boards(project_id)
    }

    fn config(&self) -> Result<AppConfig, ToolError> {
        self.tools.config()
    }

    fn command_context(
        &self,
        project_id: &str,
    ) -> Result<Option<Arc<dyn CommandContext>>, ToolError> {
        self.tools.command_context(project_id)
    }

    fn with_project_database(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), ToolError> {
        self.tools.with_project_database(project_id, work)
    }

    fn default_base_branch(&self, project_path: &str) -> Result<String, ToolError> {
        self.tools.default_base_branch(project_path)
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        self.tools.embedder()
    }
}

impl LeftPanel for ToolsHere {
    fn create_group(&self, name: &str) -> Result<ProjectGroup, ToolError> {
        let made = self.projects.create_group(name);
        made.map_err(|error| tool_error(&error))
    }

    fn rename_group(&self, group_id: &str, name: &str) -> Result<(), ToolError> {
        let renamed = self.projects.update_group(group_id, name);
        renamed.map(drop).map_err(|error| tool_error(&error))
    }

    fn delete_group(&self, group_id: &str) -> Result<(), ToolError> {
        let deleted = self.projects.delete_group(group_id);
        deleted.map_err(|error| tool_error(&error))
    }

    fn reorder_groups(&self, group_ids: &[String]) -> Result<(), ToolError> {
        let ordered = self.projects.reorder_groups(group_ids);
        ordered.map_err(|error| tool_error(&error))
    }

    fn set_group(&self, project_id: &str, group_id: Option<&str>) -> Result<(), ToolError> {
        let put = self.projects.set_group(project_id, group_id);
        put.map_err(|error| tool_error(&error))
    }

    fn rename_project(&self, project_id: &str, name: &str) -> Result<(), ToolError> {
        let renamed = self.projects.rename(project_id, name);
        renamed.map(drop).map_err(|error| tool_error(&error))
    }

    fn reorder_projects(&self, project_ids: &[String]) -> Result<(), ToolError> {
        let ordered = self.projects.reorder(project_ids);
        ordered.map_err(|error| tool_error(&error))
    }
}

impl RegistrationApp for ToolsHere {
    fn project(&self, project_id: &str) -> Result<Option<Project>, ToolError> {
        self.projects
            .get(project_id)
            .map_err(|error| tool_error(&error))
    }

    fn projects_with_hidden(&self) -> Result<Vec<Project>, ToolError> {
        self.projects
            .list_including_hidden()
            .map_err(|error| tool_error(&error))
    }

    fn projects_on_host(&self, host_id: &str) -> Result<Vec<Project>, ToolError> {
        let listed = self
            .projects
            .rows(|projects| projects.list_on_host(host_id));
        listed.map_err(|error| tool_error(&error))
    }

    fn hosts(&self) -> Option<Arc<dyn RegistrationHosts>> {
        self.hosts.get()?;
        Some(Arc::new(self.hosts.clone()))
    }

    fn is_git_repo<'a>(&'a self, folder: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(self.worktrees.git().is_git_repo(folder))
    }

    fn git_output<'a>(
        &'a self,
        folder: &'a str,
        arguments: &'a [&'a str],
        timeout: Duration,
    ) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            let asked = async {
                self.worktrees
                    .git()
                    .git_at(folder)
                    .await
                    .ok()?
                    .raw(arguments)
                    .await
                    .ok()
            };
            tokio::time::timeout(timeout, asked).await.ok().flatten()
        })
    }

    /// Refuses a folder outside the test projects, as every way to a new project does.
    fn create_here<'a>(
        &'a self,
        folder: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Project, ToolError>> {
        // Asked first, because adding one writes in its folder before it knows the project.
        if let Err(refused) = self.projects.check_folder(folder) {
            return Box::pin(std::future::ready(Err(tool_error(&refused))));
        }
        let (path, name) = (folder.to_owned(), name.to_owned());
        self.add(async move |creation| {
            let named = ProjectOpenByPathOverrides {
                name: Some(name),
                default_agent: None,
            };
            creation.register_local(&path, Some(&named)).await
        })
    }

    fn create_on_host<'a>(
        &'a self,
        name: &'a str,
        remote: ProjectRemote,
    ) -> BoxFuture<'a, Result<Project, ToolError>> {
        let asked = ProjectCreateInput {
            name: name.to_owned(),
            path: String::new(),
            remote: Some(Some(remote)),
            github_url: None,
            default_agent: None,
            default_model: None,
            default_effort: None,
        };
        self.add(async move |creation| creation.create(&asked).await)
    }

    fn ensure_local_ignores<'a>(&'a self, folder: &'a str) -> BoxFuture<'a, ()> {
        let folder = folder.to_owned();
        Box::pin(async move {
            let writing = tokio::task::spawn_blocking(move || {
                ensure_local_ignores(&SystemFiles, Platform::current(), &folder);
            });
            // What fails is written to the log there.
            let _ = writing.await;
        })
    }

    fn apply_board(&self, project_id: &str, folder: &str) -> Result<BoardApplied, ToolError> {
        let applied = self
            .tools
            .boards
            .apply_config_for_agent(project_id, Path::new(folder));
        Ok(applied?)
    }

    fn apply_board_content(
        &self,
        project_id: &str,
        content: &str,
    ) -> Result<BoardContentApplied, ToolError> {
        let applied = self
            .tools
            .boards
            .apply_config_from_content(project_id, Some(content));
        Ok(applied?)
    }

    fn board_base_branch(&self, folder: &str) -> Option<String> {
        self.tools
            .boards
            .default_base_branch_for_path(Path::new(folder))
    }

    fn remember_host_team_file(&self, folder: &str, content: Option<String>) {
        self.tools
            .boards
            .remember_host_team_file(Path::new(folder), content);
    }

    fn project_overrides(&self, folder: &str) -> Option<Values> {
        self.tools
            .settings
            .load_project_overrides(Path::new(folder))
    }

    fn save_project_overrides(&self, folder: &str, overrides: Values) {
        // `project_overrides_written` says whether it reached the disk.
        self.tools
            .settings
            .save_project_overrides_later(Path::new(folder), overrides);
    }

    fn project_overrides_written<'a>(&'a self, folder: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(
            self.tools
                .settings
                .project_overrides_written(Path::new(folder)),
        )
    }

    fn sync_mcp_config(&self, project_id: &str, folder: &str) {
        let (project_id, folder) = (project_id.to_owned(), folder.to_owned());
        self.new_projects
            .tell(move |here| here.config.sync(&project_id, &folder));
    }

    fn project_list_changed(&self) {
        self.pushes.send_on(ipc::PROJECT_LIST_CHANGED, &[]);
    }
}

/// What the core knows about itself.
pub struct CoreItself {
    pub projects: AppProjects,
    pub worktrees: Worktrees,
    pub descriptors: Arc<DescriptorTable>,
    pub clock: SystemMeasuringClock,
    pub started: Instant,
    pub processes: ProcessesOfTheApp,
}

impl RunningApp for CoreItself {
    fn process_metrics(&self) -> ProcessMetrics {
        let versions = ProcessMetricsVersions {
            kangentic: env!("CARGO_PKG_VERSION").to_owned(),
            // The app has none of these three.
            electron: String::new(),
            node: String::new(),
            chrome: String::new(),
        };
        let uptime = self.started.elapsed().as_secs_f64();
        get_process_metrics(
            &self.processes,
            &self.descriptors,
            &self.clock,
            uptime,
            versions,
        )
    }

    fn worktrees(
        &self,
        project_id: Option<&str>,
        base_refs: BaseRefs,
    ) -> BoxFuture<'static, Result<Vec<ProjectWorktrees>, ToolError>> {
        let listed = self
            .projects
            .rows(|projects| projects_to_list(projects, project_id));
        let listed = listed.map_err(|error| tool_error(&error));
        let worktrees = self.worktrees.clone();
        Box::pin(async move {
            let projects = listed?;
            let paths = |path: &str, remote: Option<&ProjectRemote>| {
                Box::new(PathsOfAgents::new(path, remote, Platform::current()))
                    as Box<dyn AgentPaths>
            };
            Ok(worktrees
                .enumerate_worktrees(&projects, &paths, Some(&*base_refs))
                .await)
        })
    }
}
