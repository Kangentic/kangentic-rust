//! What the parts of the app ask of the rest of it, as `registerAllIpc` answers them.

mod notices;
mod projects;
mod terminals;

use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agents_opencode_goose::task_detail::is_task_left_open_in_background;
use kangentic_app_config::config::Values;
use kangentic_app_services::task_windows::PopOutWindows;
use kangentic_remote_hosts::remote_hosting::RemoteHosting;
use kangentic_shared_domain::pop_out::task_detail_pop_out_key;
use kangentic_shared_types::ipc;
use kangentic_workflow_core::app::Projects;
use serde_json::Value;

pub use notices::{AppNotices, NoticeAnswers, NoticeSources};
pub use projects::{ClosedProjects, OpenRecords, RecordsInApp};
pub use terminals::{
    HistoryAnswers, HistoryPlaces, LeftoverAnswers, TaskReaps, TerminalIndex, TerminalReaps, TerminalTags,
};

use crate::app::{Failure, HANDLER_STEP, OpenProject, Reports};
use crate::send_to_renderer::Renderer;
use crate::task_detail_ownership::TaskDetails;

/// The names of a project's priority levels, from its settings (`setBoardPriorityLevelLookup`). `None` for a project
/// that is gone, and for settings that say nothing of them.
#[must_use]
pub fn priority_levels(
    project_path: Option<&str>,
    effective: impl FnOnce(&Path) -> Arc<Values>,
) -> Option<Vec<String>> {
    let path = project_path.filter(|path| !path.is_empty())?;
    let settings = effective(Path::new(path));
    let levels = settings.get("backlog")?.get("priorities")?.as_array()?;
    let label = |level: &Value| level.get("label").and_then(Value::as_str).map(str::to_owned);
    Some(levels.iter().filter_map(label).collect())
}

/// The folder of the project whose Automation agent names a Command Terminal (`resolveNamingAgent`).
///
/// # Errors
/// When the projects cannot be read.
pub fn naming_project_path(
    projects: &dyn Projects,
    project_id: Option<&str>,
) -> Result<Option<String>, Failure> {
    let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    Ok(projects.get(project_id)?.map(|project| project.path))
}

/// How many names an hour the user allows (`readRateLimit`). 0 allows none.
#[must_use]
pub fn name_rate_limit(settings: &Values) -> f64 {
    let limit = settings.get("autoNameRateLimitPerHour").and_then(Value::as_f64);
    limit.unwrap_or(60.0)
}

/// Which tasks have a window open, so nothing pauses them for being idle (`setTaskWindowLookup`).
pub struct OpenTaskWindows {
    pub details: Rc<TaskDetails>,
    pub pop_outs: Rc<dyn PopOutWindows>,
    /// `configManager.load()`, for the windows each project had open when the user left it.
    pub settings: Rc<dyn Fn() -> Arc<Values>>,
    pub open: Rc<dyn OpenProject>,
}

impl OpenTaskWindows {
    #[must_use]
    pub fn is_open(&self, project_id: &str, task_id: &str) -> bool {
        if self.details.owner_of(project_id, task_id).is_some() {
            return true;
        }
        // A window of its own counts from when it opens, which is before it says what it shows.
        let key = task_detail_pop_out_key(project_id, task_id);
        self.pop_outs.open_keys().contains(&key)
            || is_task_left_open_in_background(
                (self.settings)()
                    .get("workspaceByProject")
                    .and_then(Value::as_object),
                self.open.id().as_deref(),
                project_id,
                task_id,
            )
    }
}

impl fmt::Debug for OpenTaskWindows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("OpenTaskWindows").finish_non_exhaustive()
    }
}

/// `onHostsChanged`: tells the main window that the list of SSH hosts is another one. Unlike `sendToRenderer`, the log
/// of messages hears nothing of it.
///
/// # Errors
/// When the page is gone.
pub fn hosts_changed(window: &dyn Renderer) -> Result<(), Failure> {
    if window.is_destroyed() {
        return Ok(());
    }
    window.send(ipc::SSH_HOSTS_CHANGED, &[])
}

/// Connects every SSH host, and reports when that itself fails. A host that is down is no failure.
pub async fn connect_hosts<Fault: Into<Failure>>(
    connecting: impl Future<Output = Result<(), Fault>>,
    reports: &dyn Reports,
) {
    if let Err(error) = connecting.await {
        let error = error.into();
        let tags = [("area", "ssh_connect"), ("step", "connect_all")];
        reports.report(HANDLER_STEP, &*error, &tags, &[]);
        tracing::warn!("[remote] connecting the hosts failed: {error}");
    }
}

/// [`connect_hosts`] with the hosts of the app.
pub async fn connect_all(hosting: &RemoteHosting, reports: &dyn Reports) {
    connect_hosts(hosting.connect_all(), reports).await;
}
