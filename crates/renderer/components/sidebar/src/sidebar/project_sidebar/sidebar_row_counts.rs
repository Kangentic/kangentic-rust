use dioxus::prelude::*;
use kangentic_shared_types::ProjectPausedTask;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;

use super::sidebar_activity_counts::SidebarActivityCounts;
use super::sidebar_command_terminal_indicator::SidebarCommandTerminalIndicator;
use super::sidebar_counts::{AgentCounts, paused_count_fits};
use super::sidebar_paused_count::SidebarPausedCount;

/// The Command Terminals a row counts, and where a click on them goes.
#[derive(Debug, Clone, PartialEq)]
pub struct RowTerminals {
    pub project_id: String,
    /// What the count belongs to: the project, or the folded group.
    pub owner_name: String,
    pub count: usize,
    pub tone: CommandTerminalTone,
    /// Gets the project's id.
    pub onopen: EventHandler<String>,
}

/// A row's counts, in the order of every row: idle, working, terminals, paused. At most three show.
#[component]
pub fn SidebarRowCounts(
    agents: AgentCounts,
    terminals: Option<RowTerminals>,
    paused_tasks: Shared<Vec<ProjectPausedTask>>,
) -> Element {
    let terminal_count = terminals.as_ref().map_or(0, |terminals| terminals.count);
    let paused_fits = paused_count_fits(agents, terminal_count);
    rsx! {
        SidebarActivityCounts {
            thinking_count: agents.thinking,
            idle_count: agents.idle,
            hidden_paused_tasks: (!paused_fits).then(|| paused_tasks.clone()),
        }
        if let Some(terminals) = terminals {
            SidebarCommandTerminalIndicator {
                project_id: terminals.project_id,
                project_name: terminals.owner_name,
                count: terminals.count,
                tone: terminals.tone,
                onopen: terminals.onopen,
            }
        }
        if paused_fits {
            SidebarPausedCount { paused_tasks }
        }
    }
}
