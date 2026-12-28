//! Which address a pane opens on.

use serde::Serialize;

/// Where the address comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UrlSource {
    Task,
    Project,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedBrowserUrl {
    /// `None` shows the empty state.
    pub effective_url: Option<String>,
    pub source: UrlSource,
}

/// The task's own address, else the project's.
///
/// An empty address of the task still wins, while `source` names the next one. The original does the same.
#[must_use]
pub fn resolve_browser_url(
    task_override: Option<&str>,
    project_default: Option<&str>,
) -> ResolvedBrowserUrl {
    let is_set = |url: Option<&str>| url.is_some_and(|url| !url.is_empty());
    let source = if is_set(task_override) {
        UrlSource::Task
    } else if is_set(project_default) {
        UrlSource::Project
    } else {
        UrlSource::None
    };
    ResolvedBrowserUrl {
        effective_url: task_override.or(project_default).map(str::to_owned),
        source,
    }
}
