//! `shell-pane.ts`: starts a plain shell beside a task or a Command Terminal.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_retrieval_index::shell_pane_service::ShellPaneService;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::{Session, ShellPaneOwner};
use serde_json::Value;

use crate::app::Failure;

/// `startShellPane`
pub trait ShellStarts {
    fn start(
        &self,
        project_id: &str,
        owner: &ShellPaneOwner,
    ) -> LocalBoxFuture<'static, Result<Session, Failure>>;
}

impl ShellStarts for ShellPaneService {
    fn start(
        &self,
        project_id: &str,
        owner: &ShellPaneOwner,
    ) -> LocalBoxFuture<'static, Result<Session, Failure>> {
        let started = Self::start(self, project_id, owner);
        Box::pin(async move { Ok(started.await?) })
    }
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

/// `parseShellPaneOwner`: what a page says it wants a shell beside.
///
/// # Errors
/// When it is neither a task nor a Command Terminal.
pub fn parse_shell_pane_owner(value: &Value) -> Result<ShellPaneOwner, RefusalError> {
    match value["kind"].as_str() {
        Some("task") => text(&value["taskId"]).map(|task_id| ShellPaneOwner::Task {
            task_id: task_id.to_owned(),
        }),
        Some("command-terminal") => {
            text(&value["slot"]).map(|slot| ShellPaneOwner::CommandTerminal {
                slot: slot.to_owned(),
            })
        }
        _ => None,
    }
    .ok_or_else(|| RefusalError::new("A shell needs a task or a Command Terminal to start beside."))
}

/// `registerShellPaneHandlers`
#[derive(Clone)]
pub struct ShellPaneMessages {
    pub shells: Rc<dyn ShellStarts>,
}

impl ShellPaneMessages {
    /// `IPC.SESSION_SHELL_START`
    ///
    /// # Errors
    /// A refusal when the page names no project or no place. Otherwise why there is no shell.
    pub async fn start(&self, project_id: &Value, owner: &Value) -> Result<Session, Failure> {
        let Some(project_id) = text(project_id) else {
            return Err(RefusalError::new("A shell needs a project to start in.").into());
        };
        let owner = parse_shell_pane_owner(owner)?;
        self.shells.start(project_id, &owner).await
    }
}

impl fmt::Debug for ShellPaneMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ShellPaneMessages")
            .finish_non_exhaustive()
    }
}
