//! What each kind of window does. In the original each kind registers itself in a map, and a kind with none is an
//! error. Here the kinds are an enum.

use dioxus::prelude::*;
use kangentic_shared_types::{PopOutDescriptor, PopOutKind};
use serde_json::Value;

use super::app::PopOutApp;
use super::roots;
use super::surfaces::{
    browser_surface, changes_surface, command_terminal_surface, knowledge_graph_surface, monitor_surface,
    shell_surface, stats_surface, task_detail_surface, workflows_surface,
};
use crate::screen::Life;

/// Where the main window shows the same thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InAppSurface {
    StatsOverlay,
    TaskChanges,
    BrowserPane,
    MonitorOverlay,
    KnowledgeGraphOverlay,
    CommandTerminalPanel,
    WorkflowsOverlay,
    ShellPane,
    TaskDetailWindow,
}

impl InAppSurface {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StatsOverlay => "stats-overlay",
            Self::TaskChanges => "task-changes",
            Self::BrowserPane => "browser-pane",
            Self::MonitorOverlay => "monitor-overlay",
            Self::KnowledgeGraphOverlay => "knowledge-graph-overlay",
            Self::CommandTerminalPanel => "command-terminal-panel",
            Self::WorkflowsOverlay => "workflows-overlay",
            Self::ShellPane => "shell-pane",
            Self::TaskDetailWindow => "task-detail-window",
        }
    }
}

/// What a kind of window has of its own.
#[derive(Debug, Clone, Copy)]
pub struct Surface {
    pub in_app_surface: Option<InAppSurface>,
    /// It draws the title bar itself.
    pub owns_title_bar: bool,
    /// What Escape does, when it is not to close the window at once.
    pub request_close: Option<fn(&PopOutApp)>,
    /// A window of this kind that is built ahead draws a diff nobody sees.
    pub warms_diff_editor: bool,
}

#[must_use]
pub const fn get_surface(kind: PopOutKind) -> Surface {
    let in_app_surface = match kind {
        PopOutKind::Stats => Some(InAppSurface::StatsOverlay),
        PopOutKind::Changes => Some(InAppSurface::TaskChanges),
        PopOutKind::Browser => Some(InAppSurface::BrowserPane),
        PopOutKind::Monitor => Some(InAppSurface::MonitorOverlay),
        PopOutKind::ChangesFile => None,
        PopOutKind::KnowledgeGraph => Some(InAppSurface::KnowledgeGraphOverlay),
        PopOutKind::CommandTerminal => Some(InAppSurface::CommandTerminalPanel),
        PopOutKind::Workflows => Some(InAppSurface::WorkflowsOverlay),
        PopOutKind::Shell => Some(InAppSurface::ShellPane),
        PopOutKind::TaskDetail => Some(InAppSurface::TaskDetailWindow),
    };
    let is_task = matches!(kind, PopOutKind::TaskDetail);
    Surface {
        in_app_surface,
        owns_title_bar: is_task,
        request_close: if is_task {
            Some(task_detail_surface::close_task)
        } else {
            None
        },
        warms_diff_editor: matches!(kind, PopOutKind::ChangesFile),
    }
}

/// Loads the stores this window needs, and keeps them up to date until `life` ends.
pub(super) fn bootstrap(app: &PopOutApp, descriptor: &PopOutDescriptor, life: &Life) {
    match descriptor {
        PopOutDescriptor::Stats {} => stats_surface::bootstrap(app, life),
        PopOutDescriptor::Changes(_) => changes_surface::bootstrap(app, life),
        PopOutDescriptor::Browser(_) => browser_surface::bootstrap(app, life),
        PopOutDescriptor::Monitor {} => monitor_surface::bootstrap(app, life),
        // The original starts to load the code of the diff here. This one is there already.
        PopOutDescriptor::ChangesFile(_) => {}
        PopOutDescriptor::KnowledgeGraph {} => knowledge_graph_surface::bootstrap(app, life),
        PopOutDescriptor::CommandTerminal(params) => command_terminal_surface::bootstrap(app, params, life),
        PopOutDescriptor::Workflows(params) => workflows_surface::bootstrap(app, params, life),
        PopOutDescriptor::Shell(_) => shell_surface::bootstrap(app, life),
        PopOutDescriptor::TaskDetail(params) => task_detail_surface::bootstrap(app, params, life),
    }
}

/// `<surface.Root>`
pub(super) fn draw_root(descriptor: PopOutDescriptor, seed: Option<Value>) -> Element {
    match descriptor {
        PopOutDescriptor::Stats {} => rsx! { roots::PopOutStatsRoot {} },
        PopOutDescriptor::Changes(params) => rsx! { roots::PopOutChangesRoot { params } },
        PopOutDescriptor::Browser(params) => rsx! { roots::PopOutBrowserRoot { params } },
        PopOutDescriptor::Monitor {} => rsx! { roots::PopOutMonitorRoot {} },
        PopOutDescriptor::ChangesFile(params) => rsx! { roots::PopOutChangesFileRoot { params, seed } },
        PopOutDescriptor::KnowledgeGraph {} => rsx! { roots::PopOutKnowledgeGraphRoot {} },
        PopOutDescriptor::CommandTerminal(params) => rsx! { roots::PopOutCommandTerminalRoot { params } },
        PopOutDescriptor::Workflows(_) => rsx! { roots::PopOutWorkflowsRoot {} },
        PopOutDescriptor::Shell(params) => rsx! { roots::PopOutShellRoot { params } },
        PopOutDescriptor::TaskDetail(params) => rsx! { roots::PopOutTaskDetailRoot { params } },
    }
}
