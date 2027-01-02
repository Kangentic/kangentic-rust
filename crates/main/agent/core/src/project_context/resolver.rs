//! The projects a request to the server can work on.

use std::sync::Arc;

use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::reports::ToolReports;
use kangentic_agent_mcp_http::request::context::CommandContext;
use kangentic_agent_mcp_http::request::project_resolver::{RequestResolver, ToolApp};
use kangentic_config::config::{BoardConfigManager, ConfigManager, app_config};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    DevPortListeners, FailureLog, ProjectGroupRepository, ProjectRepository, ProjectRoots,
    RepositoryError,
};
use kangentic_ipc_task_lifecycle::worktrees::default_base_branch::resolve_project_default_base_branch;
use kangentic_project_boards::{NamedBoard, named_boards};
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_types::{AppConfig, Project, ProjectGroup};
use rusqlite::Connection;

use super::ToolContexts;

/// `retrievalService.getEmbedder()`, asked at each search.
pub type EmbedderNow = Arc<dyn Fn() -> Option<Arc<dyn Embedder>> + Send + Sync>;

/// The app, as the tools need it beside one project's commands. It answers on the thread that asks.
#[derive(Clone)]
pub struct AppTools {
    pub contexts: ToolContexts,
    pub settings: ConfigManager,
    pub boards: BoardConfigManager,
    pub roots: Arc<dyn ProjectRoots + Send + Sync>,
    pub failure_log: Arc<dyn FailureLog + Send + Sync>,
    pub embedder: EmbedderNow,
}

impl ToolApp for AppTools {
    fn projects(&self) -> Result<Vec<Project>, ToolError> {
        let global = self.contexts.databases.global_when_needed();
        // Only a delete tells these, and this only reads.
        let dev_ports = DevPortListeners::default();
        let projects = ProjectRepository::new(
            &global,
            &SystemStamps,
            &dev_ports,
            &*self.roots,
            &*self.failure_log,
        );
        Ok(projects.list()?)
    }

    fn groups(&self) -> Result<Vec<ProjectGroup>, ToolError> {
        let global = self.contexts.databases.global_when_needed();
        Ok(ProjectGroupRepository::new(&global, &SystemStamps).list()?)
    }

    fn named_boards(&self, project_id: &str) -> Result<Vec<NamedBoard>, ToolError> {
        let databases = &self.contexts.databases;
        let boards = match databases.open_project(project_id) {
            Some(database) => named_boards(&database),
            None => databases
                .peek_project(project_id, named_boards)
                .map(Option::unwrap_or_default),
        };
        Ok(boards.map_err(RepositoryError::from)?)
    }

    fn config(&self) -> Result<AppConfig, ToolError> {
        Ok(app_config(&self.settings.load()))
    }

    fn command_context(
        &self,
        project_id: &str,
    ) -> Result<Option<Arc<dyn CommandContext>>, ToolError> {
        self.contexts.of(project_id)
    }

    fn with_project_database(
        &self,
        project_id: &str,
        work: &mut dyn FnMut(&Connection),
    ) -> Result<(), ToolError> {
        let database = self.contexts.databases.project(project_id);
        let database = database.map_err(RepositoryError::from)?;
        work(&database);
        Ok(())
    }

    fn default_base_branch(&self, project_path: &str) -> Result<String, ToolError> {
        Ok(resolve_project_default_base_branch(
            &self.boards,
            &self.settings,
            project_path,
        ))
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        (self.embedder)()
    }
}

/// Makes the resolver of each request.
#[derive(Clone)]
pub struct RequestResolvers {
    pub contexts: ToolContexts,
    pub app: Arc<dyn ToolApp>,
    /// The server's own.
    pub reports: Arc<ToolReports>,
}

impl RequestResolvers {
    /// `createRequestResolver`. `None` when the app does not know the project, also when it goes meanwhile.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn of(&self, project_id: &str) -> Result<Option<Arc<RequestResolver>>, ToolError> {
        let Some(project) = self.contexts.projects.get(project_id)? else {
            return Ok(None);
        };
        let context = self.contexts.of(project_id)?;
        Ok(context.map(|context| {
            Arc::new(RequestResolver::new(
                self.app.clone(),
                self.reports.clone(),
                context,
                project_id,
                &project.name,
            ))
        }))
    }
}
