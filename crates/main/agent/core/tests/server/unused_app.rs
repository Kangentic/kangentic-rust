//! The parts of the app that the tools are given, and that no test here gets to.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_launch::running_work::ApprovalDeed;
use kangentic_agent_mcp_http::request::board_changes::{
    BoardAsked, BoardChanges, BoardPlace, BoardToDelete, BoardUpdate, DeletedBoard, NewBoard,
    UpdatedBoard,
};
use kangentic_agent_mcp_http::request::delete_project::{
    DeletedProject, ProjectDeletes, ProjectToDelete,
};
use kangentic_agent_mcp_http::request::left_panel::LeftPanel;
use kangentic_agent_mcp_http::request::owner_deed::Acted;
use kangentic_agent_mcp_http::request::project_resolver::ToolApp;
use kangentic_agent_mcp_http::request::register_project::{RegistrationApp, RegistrationHosts};
use kangentic_agent_mcp_http::tools::browser_tools::{HistoryDirection, PageHistory};
use kangentic_agent_mcp_http::tools::diagnostics_tools::{BaseRefs, RunningApp};
use kangentic_agent_mcp_http::{CommandContext, ToolError};
use kangentic_browser_sessions::registry::guests::Guest;
use kangentic_config::config::{BoardApplied, BoardContentApplied, Values};
use kangentic_project_boards::NamedBoard;
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_types::{
    AppConfig, ProcessMetrics, Project, ProjectBoard, ProjectGroup, ProjectRemote, ProjectWorktrees,
};
use rusqlite::Connection;

pub struct Unused;

fn unused() -> ! {
    panic!("no test gets here")
}

impl PageHistory for Unused {
    fn can_go(&self, _: &Guest, _: HistoryDirection) -> bool {
        unused()
    }
    fn go(&self, _: &Guest, _: HistoryDirection) {
        unused()
    }
}

impl RunningApp for Unused {
    fn process_metrics(&self) -> ProcessMetrics {
        unused()
    }
    fn worktrees(
        &self,
        _: Option<&str>,
        _: BaseRefs,
    ) -> BoxFuture<'static, Result<Vec<ProjectWorktrees>, ToolError>> {
        unused()
    }
}

impl ProjectDeletes for Unused {
    fn describe(&self, _: &ProjectToDelete) -> BoxFuture<'static, Result<ApprovalDeed, ToolError>> {
        unused()
    }
    fn delete(
        &self,
        _: &ProjectToDelete,
        _: &str,
    ) -> BoxFuture<'static, Result<Acted<DeletedProject>, ToolError>> {
        unused()
    }
}

impl BoardChanges for Unused {
    fn find(&self, _: BoardAsked) -> BoxFuture<'static, Result<ProjectBoard, ToolError>> {
        unused()
    }
    fn create(
        &self,
        _: String,
        _: String,
        _: Option<BoardPlace>,
    ) -> BoxFuture<'static, Result<NewBoard, ToolError>> {
        unused()
    }
    fn update(
        &self,
        _: BoardPlace,
        _: BoardUpdate,
    ) -> BoxFuture<'static, Result<UpdatedBoard, ToolError>> {
        unused()
    }
    fn describe_delete(
        &self,
        _: BoardToDelete,
    ) -> BoxFuture<'static, Result<ApprovalDeed, ToolError>> {
        unused()
    }
    fn delete(
        &self,
        _: BoardToDelete,
        _: String,
    ) -> BoxFuture<'static, Result<Acted<DeletedBoard>, ToolError>> {
        unused()
    }
}

impl LeftPanel for Unused {
    fn create_group(&self, _: &str) -> Result<ProjectGroup, ToolError> {
        unused()
    }
    fn rename_group(&self, _: &str, _: &str) -> Result<(), ToolError> {
        unused()
    }
    fn delete_group(&self, _: &str) -> Result<(), ToolError> {
        unused()
    }
    fn reorder_groups(&self, _: &[String]) -> Result<(), ToolError> {
        unused()
    }
    fn set_group(&self, _: &str, _: Option<&str>) -> Result<(), ToolError> {
        unused()
    }
    fn rename_project(&self, _: &str, _: &str) -> Result<(), ToolError> {
        unused()
    }
    fn reorder_projects(&self, _: &[String]) -> Result<(), ToolError> {
        unused()
    }
}

impl ToolApp for Unused {
    fn projects(&self) -> Result<Vec<Project>, ToolError> {
        unused()
    }
    fn groups(&self) -> Result<Vec<ProjectGroup>, ToolError> {
        unused()
    }
    fn named_boards(&self, _: &str) -> Result<Vec<NamedBoard>, ToolError> {
        unused()
    }
    fn config(&self) -> Result<AppConfig, ToolError> {
        unused()
    }
    fn command_context(&self, _: &str) -> Result<Option<Arc<dyn CommandContext>>, ToolError> {
        unused()
    }
    fn with_project_database(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection),
    ) -> Result<(), ToolError> {
        unused()
    }
    fn default_base_branch(&self, _: &str) -> Result<String, ToolError> {
        unused()
    }
    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        unused()
    }
}

impl RegistrationApp for Unused {
    fn project(&self, _: &str) -> Result<Option<Project>, ToolError> {
        unused()
    }
    fn projects_with_hidden(&self) -> Result<Vec<Project>, ToolError> {
        unused()
    }
    fn projects_on_host(&self, _: &str) -> Result<Vec<Project>, ToolError> {
        unused()
    }
    fn hosts(&self) -> Option<Arc<dyn RegistrationHosts>> {
        unused()
    }
    fn is_git_repo<'a>(&'a self, _: &'a str) -> BoxFuture<'a, bool> {
        unused()
    }
    fn git_output<'a>(
        &'a self,
        _: &'a str,
        _: &'a [&'a str],
        _: Duration,
    ) -> BoxFuture<'a, Option<String>> {
        unused()
    }
    fn create_here<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Project, ToolError>> {
        unused()
    }
    fn create_on_host<'a>(
        &'a self,
        _: &'a str,
        _: ProjectRemote,
    ) -> BoxFuture<'a, Result<Project, ToolError>> {
        unused()
    }
    fn ensure_local_ignores<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        unused()
    }
    fn apply_board(&self, _: &str, _: &str) -> Result<BoardApplied, ToolError> {
        unused()
    }
    fn apply_board_content(&self, _: &str, _: &str) -> Result<BoardContentApplied, ToolError> {
        unused()
    }
    fn board_base_branch(&self, _: &str) -> Option<String> {
        unused()
    }
    fn remember_host_team_file(&self, _: &str, _: Option<String>) {
        unused()
    }
    fn project_overrides(&self, _: &str) -> Option<Values> {
        unused()
    }
    fn save_project_overrides(&self, _: &str, _: Values) {
        unused()
    }
    fn project_overrides_written<'a>(&'a self, _: &'a str) -> BoxFuture<'a, bool> {
        unused()
    }
    fn sync_mcp_config(&self, _: &str, _: &str) {
        unused()
    }
    fn project_list_changed(&self) {
        unused()
    }
}
