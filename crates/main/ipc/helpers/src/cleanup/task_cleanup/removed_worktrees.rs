//! What the agents' CLIs remember of worktrees that are gone.

use std::fmt;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, WslCliPlace, parse_wsl_cli_path};

use super::outside::Distros;
use crate::app::{Agents, Failure, ServiceAgent};

/// `ProjectCliPaths`: the CLI that the project in this folder chose for each agent.
pub type ProjectCliPaths = Rc<dyn Fn(&str) -> Option<IndexMap<String, Option<String>>>>;

#[derive(Clone)]
pub struct RemovedWorktrees {
    pub agents: Rc<dyn Agents>,
    pub distros: Rc<dyn Distros>,
    pub platform: Platform,
    /// Without it, only the homes on this computer hear of it.
    pub cli_paths_of: Option<ProjectCliPaths>,
}

/// `projectPathOfWorktree`
fn project_path_of_worktree(platform: Platform, worktree_path: &str) -> Option<String> {
    let resolved = platform.resolve(&[worktree_path]);
    let worktrees = platform.dirname(&resolved);
    let kangentic = platform.dirname(&worktrees);
    let is_worktree = platform.basename(&worktrees) == "worktrees"
        && platform.basename(&kangentic) == ".kangentic";
    is_worktree.then(|| platform.dirname(&kangentic))
}

impl RemovedWorktrees {
    /// `notifyAdaptersWorktreeRemoved`. An agent that fails does not stop the others.
    pub async fn notify_removed(&self, worktree_path: &str) {
        for name in self.agents.names() {
            let Some(agent) = self.agents.get(&name) else {
                continue;
            };
            let Some(forgetting) = agent.on_worktree_removed(worktree_path, None) else {
                continue;
            };
            if let Err(error) = forgetting.await {
                tracing::warn!("[WORKTREE] {name} onWorktreeRemoved failed (non-fatal): {error}");
            }
            if let Err(error) = self.forget_in_wsl(&*agent, worktree_path).await {
                tracing::warn!(
                    "[WORKTREE] {name} onWorktreeRemoved in WSL failed (non-fatal): {error}"
                );
            }
        }
    }

    async fn forget_in_wsl(
        &self,
        agent: &dyn ServiceAgent,
        worktree_path: &str,
    ) -> Result<(), Failure> {
        if let Some(place) = self.wsl_place(agent, worktree_path).await?
            && let Some(forgetting) = agent.on_worktree_removed(worktree_path, Some(&place))
        {
            forgetting.await?;
        }
        Ok(())
    }

    /// `wslPlaceOfWorktree`: where the project's CLI is, when that is a distro which runs. No distro is started.
    async fn wsl_place(
        &self,
        agent: &dyn ServiceAgent,
        worktree_path: &str,
    ) -> Result<Option<CliPlace>, Failure> {
        if !self.platform.is_windows() || !agent.supports_wsl_cli() {
            return Ok(None);
        }
        let cli_paths = project_path_of_worktree(self.platform, worktree_path)
            .and_then(|project_path| self.cli_paths_of.as_ref()?(&project_path));
        let cli_path = cli_paths.and_then(|paths| paths.get(agent.name()).cloned().flatten());
        let Some(cli) = parse_wsl_cli_path(cli_path.as_deref(), self.platform) else {
            return Ok(None);
        };
        if !self.distros.is_running(&cli.distro).await {
            return Ok(None);
        }
        let facts = self.distros.facts(&cli.distro).await?;
        Ok(Some(CliPlace::Wsl(WslCliPlace {
            distro: cli.distro,
            facts,
            linux_cli_path: None,
        })))
    }

    /// `sweepAdaptersRemovedFolderTrust`: how many folders that are gone the agents' CLIs forgot.
    pub async fn sweep_removed_folder_trust(&self) -> usize {
        let mut dropped = 0;
        for name in self.agents.names() {
            let Some(agent) = self.agents.get(&name) else {
                continue;
            };
            let Some(sweeping) = agent.sweep_removed_folder_trust() else {
                continue;
            };
            match sweeping.await {
                Ok(count) => {
                    if count > 0 {
                        tracing::info!(
                            "[WORKTREE] {name} dropped {count} entries for removed folders"
                        );
                    }
                    dropped += count;
                }
                Err(error) => {
                    tracing::warn!(
                        "[WORKTREE] {name} removed-folder sweep failed (non-fatal): {error}"
                    );
                }
            }
        }
        dropped
    }
}

impl fmt::Debug for RemovedWorktrees {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemovedWorktrees")
            .finish_non_exhaustive()
    }
}
