//! What the tools read of a project's settings, and of the agents that run.
//!
//! The original answers defaults when the settings cannot be read. Here that read cannot fail.

use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::CommandError;
use kangentic_agent_commands::app::{
    AgentSlots, AgentSlotsReading, BacklogDisplay, ProjectSettings, RemoteProject,
};
use kangentic_config::config::{PriorityLevel, PrunedReferences, Values, board_priority_levels};
use kangentic_dev_ports::DevPortRange;
use kangentic_pr::linking::{
    pr_repoll_in_flight_from_git_config, pr_resolve_options_from_git_config,
};
use kangentic_pr::shared::connector::PrResolveOptions;
use kangentic_remote_hosts::files::host_transfer::HostAccess;
use kangentic_remote_hosts::hosting::port_forward_plan::PortForwardPlan;
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_domain::agent::agent_session_cap;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::ipc::BOARD_CONFIG_BOARD_PROFILES_CHANGED;
use kangentic_shared_types::{AppConfig, Number};

use super::ProjectContext;

impl ProjectContext {
    /// `getEffectiveConfig(projectPath)`
    pub(super) fn settings(&self) -> AppConfig {
        self.app.settings.effective(Some(&self.project_path))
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

    /// The agents that run hear of it only in the open project, like the owner's own save.
    fn profiles_changed(&self, previous: &[Values], profiles: &[Values]) {
        self.push(BOARD_CONFIG_BOARD_PROFILES_CHANGED, &[]);
        if self.is_open() {
            let agents = &self.app.running_agents;
            agents.profiles_changed(previous, profiles, &self.project_id);
        }
    }
}

impl ProjectSettings for ProjectContext {
    fn backlog_display(&self) -> BacklogDisplay {
        let backlog = self.settings().backlog;
        BacklogDisplay {
            priorities: backlog.priorities,
            label_colors: backlog.label_colors,
        }
    }

    fn priority_levels(&self) -> Vec<PriorityLevel> {
        board_priority_levels(self.app.priority_levels.as_ref(), &self.project_id)
    }

    fn issue_link_servers(&self) -> IssueLinkServers {
        (self.app.issue_link_servers)()
    }

    /// Of this project, whichever is open.
    fn board_profiles(&self) -> Vec<Values> {
        self.app.files.board_profiles(&self.project_path)
    }

    fn catch_up_with_files(&self) -> LocalBoxFuture<'_, Result<(), CommandError>> {
        let files = &self.app.files;
        Box::pin(async move { Ok(files.catch_up(&self.project_id, &self.project_path).await?) })
    }

    /// Nobody hears of profiles that were not written.
    fn set_board_profiles(&self, profiles: Vec<Values>) -> Result<(), CommandError> {
        let files = &self.app.files;
        let previous = files.board_profiles(&self.project_path);
        let saved = files.set_board_profiles(profiles.clone(), &self.project_path);
        saved.map_err(super::ContextError::from)?;
        self.profiles_changed(&previous, &profiles);
        Ok(())
    }

    fn prune_deleted_column(&self, column: &DeletedColumn) -> PrunedReferences {
        let files = &self.app.files;
        let pruned = files.prune_deleted_column(column, &self.project_path);
        if pruned.taken_out != PrunedReferences::default() {
            self.profiles_changed(&pruned.before, &pruned.after);
        }
        pruned.taken_out
    }

    fn dev_port_range(&self) -> Result<DevPortRange, CommandError> {
        let dev_server = self.settings().dev_server;
        Ok(
            dev_server.map_or_else(DevPortRange::default, |dev_server| DevPortRange {
                start: dev_server.port_range_start,
                end: dev_server.port_range_end,
            }),
        )
    }

    /// The board's own first, because a worktree is cut from that one. It can be empty when the settings have an
    /// empty one.
    fn default_base_branch(&self) -> Option<String> {
        let of_board = self.app.files.board_base_branch(&self.project_path);
        of_board
            .filter(|branch| !branch.is_empty())
            .or_else(|| Some(self.settings().git.default_base_branch))
    }
}

impl RemoteProject for ProjectContext {
    fn host_access(&self) -> Option<Arc<dyn HostAccess>> {
        (self.app.hosts)(self.paths.host_id.as_deref()?)
    }

    fn port_forwards(&self) -> Option<PortForwardPlan> {
        (self.app.port_forwards)()
    }
}

/// How many agents a cap has room for. One more fits as long as fewer run than the cap says.
fn whole(cap: Number) -> usize {
    let agents = Number::new(cap.get().ceil()).as_i64();
    agents
        .and_then(|agents| usize::try_from(agents).ok())
        .unwrap_or(0)
}

impl AgentSlots for ProjectContext {
    /// Only the app's own settings can have the cap, so every project reads the same one.
    fn read(&self) -> AgentSlotsReading {
        AgentSlotsReading {
            running: self.app.sessions.slots_in_use(),
            queued: self.app.sessions.queued(),
            cap: agent_session_cap(Some(&self.settings().agent)).map(whole),
        }
    }
}
