//! What the tools read of a project's settings.
//!
//! The original answers defaults when the settings cannot be read. Here that read cannot fail.

use kangentic_pty_host::dev_ports::DevPortRange;
use kangentic_pull_requests::linking::{
    pr_repoll_in_flight_from_git_config, pr_resolve_options_from_git_config,
};
use kangentic_pull_requests::shared::connector::PrResolveOptions;
use kangentic_shared_domain::agent::agent_session_cap;
use kangentic_shared_types::{AppConfig, AppConfigBacklog, Number};

use super::ProjectContext;

/// `AgentSlotsReading`: how many agents this computer runs, of every project.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AgentSlotsReading {
    pub running: usize,
    pub queued: usize,
    /// How many may run at once. `None` for no limit.
    pub cap: Option<Number>,
}

impl ProjectContext {
    /// `getEffectiveConfig(projectPath)`
    pub(super) fn settings(&self) -> AppConfig {
        self.app.settings.effective(Some(&self.project_path))
    }

    /// `getBacklogDisplayConfig`: the names of the priorities, and the colors of the labels.
    #[must_use]
    pub fn backlog_display(&self) -> AppConfigBacklog {
        self.settings().backlog
    }

    /// `getDevServerPortRange`
    #[must_use]
    pub fn dev_port_range(&self) -> DevPortRange {
        let dev_server = self.settings().dev_server;
        dev_server.map_or_else(DevPortRange::default, |dev_server| DevPortRange {
            start: dev_server.port_range_start,
            end: dev_server.port_range_end,
        })
    }

    /// `getDefaultBaseBranch`: the board's own first, because a worktree is cut from that one. It can be empty when
    /// the settings have an empty one.
    #[must_use]
    pub fn default_base_branch(&self) -> String {
        let of_board = self.app.files.board_base_branch(&self.project_path);
        of_board
            .filter(|branch| !branch.is_empty())
            .unwrap_or_else(|| self.settings().git.default_base_branch)
    }

    /// `getPrResolveOptions`
    #[must_use]
    pub fn pr_resolve_options(&self) -> PrResolveOptions {
        pr_resolve_options_from_git_config(Some(&self.settings().git))
    }

    /// `getPrRepollInFlight`
    #[must_use]
    pub fn pr_repoll_in_flight(&self) -> bool {
        pr_repoll_in_flight_from_git_config(Some(&self.settings().git))
    }

    /// `getSessionTurnStartedAt`, in milliseconds since 1970.
    #[must_use]
    pub fn session_turn_started_at(&self, session_id: &str) -> Option<i64> {
        self.app.sessions.work_turn_started_at(session_id)
    }

    /// `readAgentSlots`. Only the app's own settings can have the cap, so every project reads the same one.
    #[must_use]
    pub fn agent_slots(&self) -> AgentSlotsReading {
        AgentSlotsReading {
            running: self.app.sessions.slots_in_use(),
            queued: self.app.sessions.queued(),
            cap: agent_session_cap(Some(&self.settings().agent)),
        }
    }
}
