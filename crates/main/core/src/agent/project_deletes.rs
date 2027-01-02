//! Deleting a project for an agent, on the desk's thread. No session starts there between the last check and the delete.

use std::rc::Rc;

use futures_util::future::BoxFuture;
use kangentic_agent_launch::running_work::ApprovalDeed;
use kangentic_agent_mcp_http::ToolError;
use kangentic_agent_mcp_http::request::delete_project::{
    DeletedProject, ProjectDeletes, ProjectToDelete, delete_as_agreed, describe_project_delete,
};
use kangentic_agent_mcp_http::request::owner_deed::Acted;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_session_handlers::app_thread::{AppThread, app_thread};
use kangentic_ipc_task_handlers::projects::AppProjectDeletes;
use tokio::sync::oneshot;

use super::tools::SharedParts;
use super::tools_here::closing;
use crate::desk::Desk;

/// The way there from a thread of the tool server.
pub struct DeletesHere(AppThread<AppProjectDeletes>);

impl DeletesHere {
    /// Has to be called on the desk's thread.
    pub fn new(desk: &Desk, parts: &SharedParts<'_>) -> Self {
        let app = Rc::new(AppProjectDeletes {
            messages: (*parts.projects.messages).clone(),
            databases: desk.databases.clone(),
            worktrees: parts.sides.git.worktrees.clone(),
            workflows: parts.sides.workflows.workflows.clone(),
            caught,
        });
        let (thread, jobs) = app_thread();
        let serving = jobs.serve(&app);
        tokio::task::spawn_local(async move {
            serving.await;
            // It is served as long as somebody has it.
            drop(app);
        });
        Self(thread)
    }

    /// Goes on there when nobody waits any more, so a delete never stops halfway.
    fn ask<Answer: Send + 'static>(
        &self,
        work: impl AsyncFnOnce(&AppProjectDeletes) -> Result<Answer, ToolError> + Send + 'static,
    ) -> BoxFuture<'static, Result<Answer, ToolError>> {
        let (tell, told) = oneshot::channel();
        self.0.tell(move |app| {
            let app = Rc::clone(app);
            tokio::task::spawn_local(async move {
                // It fails only when the agent took its call back.
                let _ = tell.send(work(&app).await);
            });
        });
        Box::pin(async move { told.await.unwrap_or_else(|_| Err(closing())) })
    }
}

impl ProjectDeletes for DeletesHere {
    fn describe(
        &self,
        asked: &ProjectToDelete,
    ) -> BoxFuture<'static, Result<ApprovalDeed, ToolError>> {
        let asked = asked.clone();
        self.ask(async move |app| describe_project_delete(app, &asked).await)
    }

    fn delete(
        &self,
        asked: &ProjectToDelete,
        agreed_key: &str,
    ) -> BoxFuture<'static, Result<Acted<DeletedProject>, ToolError>> {
        let (asked, agreed_key) = (asked.clone(), agreed_key.to_owned());
        self.ask(async move |app| delete_as_agreed(app, &asked, &agreed_key).await)
    }
}
