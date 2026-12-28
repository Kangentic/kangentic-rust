//! What each kind of window does. In the original each kind registers itself in a map, and a kind with none is an
//! error. Here the kinds are an enum. Its `inAppSurface`, which nothing reads, is left out.

use dioxus::prelude::*;
use kangentic_shared_types::{PopOutDescriptor, PopOutKind};
use serde_json::Value;

use super::app::PopOutApp;
use super::roots;
use super::surfaces::{
    browser_surface, changes_surface, command_terminal_surface, knowledge_graph_surface,
    monitor_surface, shell_surface, stats_surface, task_detail_surface, workflows_surface,
};
use kangentic_ui_stores_board::screen::Life;

/// What a kind of window has of its own.
#[derive(Debug, Clone, Copy)]
pub struct Surface {
    /// It draws the title bar itself.
    pub owns_title_bar: bool,
    /// What Escape does, when it is not to close the window at once.
    pub request_close: Option<fn(&PopOutApp)>,
    /// A window of this kind that is built ahead draws a diff nobody sees.
    pub warms_diff_editor: bool,
}

#[must_use]
pub const fn get_surface(kind: PopOutKind) -> Surface {
    let is_task = matches!(kind, PopOutKind::TaskDetail);
    Surface {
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
        PopOutDescriptor::CommandTerminal(params) => {
            command_terminal_surface::bootstrap(app, params, life)
        }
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
        PopOutDescriptor::ChangesFile(params) => {
            rsx! { roots::PopOutChangesFileRoot { params, seed } }
        }
        PopOutDescriptor::KnowledgeGraph {} => rsx! { roots::PopOutKnowledgeGraphRoot {} },
        PopOutDescriptor::CommandTerminal(params) => {
            rsx! { roots::PopOutCommandTerminalRoot { params } }
        }
        PopOutDescriptor::Workflows(_) => rsx! { roots::PopOutWorkflowsRoot {} },
        PopOutDescriptor::Shell(params) => rsx! { roots::PopOutShellRoot { params } },
        PopOutDescriptor::TaskDetail(params) => rsx! { roots::PopOutTaskDetailRoot { params } },
    }
}
