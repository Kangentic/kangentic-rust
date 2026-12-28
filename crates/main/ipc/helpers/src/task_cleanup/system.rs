//! The app's own parts behind the traits of `outside.rs`.

use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_accounts::accounts::AccountsOfApp;
use kangentic_accounts::background_stop::stop_background_session_on_account;
use kangentic_agent_common::agent::wsl_distro::WslDistroFacts;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_artifacts::artifacts::design_agent::DesignAgents;
use kangentic_automations::AbortSignal;
use kangentic_automations::stop_script::{StopScripts, TerminalStopTask};
use kangentic_browser_sessions::annotation_drafts::AnnotationDrafts;
use kangentic_devtools::preview::stop::PreviewStops;
use kangentic_git_core::worktree_head::WorktreeHead;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::git_queue::GitQueuePriority;
use kangentic_git_worktrees::remote_worktree::{RemoteWorktreeOwnership, WorktreeOwner};
use kangentic_git_worktrees::worktree_manager::WorktreeManager;
use kangentic_git_worktrees::worktree_removal::{WorktreeRemovalOptions, WorktreeRemovalProfile};

use super::outside::{
    DesignAgentEnds, Distros, DraftRemoval, RemovableWorktrees, TerminalStops, WorktreePreviews,
    WorktreeRemover,
};
use crate::app::{BackgroundStop, Failure, ServiceAgent};
use crate::command_terminal_background_session::BackgroundStops;
use crate::task_git::outside::{Held, LockRequest, TaskWorktrees, Work};

impl TerminalStops for Rc<StopScripts> {
    fn stop_before_reap<'a>(
        &'a self,
        project_path: Option<&'a str>,
        tasks: &'a [TerminalStopTask],
        signal: Option<&'a AbortSignal>,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(StopScripts::stop_before_reap(
            self,
            project_path,
            tasks,
            signal,
        ))
    }
}

impl WorktreePreviews for PreviewStops {
    fn stop<'a>(&'a self, worktree_paths: &'a [String]) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            Self::stop(self, worktree_paths).await;
        })
    }
}

impl DesignAgentEnds for Arc<DesignAgents> {
    fn end_for(
        &self,
        project_id: Option<&str>,
        task_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let ending = DesignAgents::end_for(self, project_id, task_id);
        Box::pin(async move { Ok(ending.await?) })
    }
}

impl DraftRemoval for AnnotationDrafts {
    fn discard(
        &self,
        project_path: &str,
        task_id: &str,
        retire: bool,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let discarding = Self::discard(self, Path::new(project_path), task_id, retire);
        Box::pin(async move { Ok(discarding?.await?) })
    }
}

impl Distros for WslDistros {
    fn is_running<'a>(&'a self, distro: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(Self::is_running(self, distro))
    }

    fn facts<'a>(&'a self, distro: &'a str) -> LocalBoxFuture<'a, Result<WslDistroFacts, Failure>> {
        Box::pin(async move { Ok(self.resolve_facts(distro).await?) })
    }
}

/// The accounts, for a background session to stop. Without a service there is only the app's own login.
#[derive(Clone)]
pub struct AccountStops(pub AccountsOfApp);

impl BackgroundStops for AccountStops {
    fn stop<'a>(
        &'a self,
        agent: &'a dyn ServiceAgent,
        agent_session_id: &'a str,
        cli_path: &'a str,
        account_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<bool, Failure>> {
        Box::pin(async move {
            let Some(stopper) = agent.background_stopper() else {
                return Ok(false);
            };
            let (agent_session_id, cli_path) = (agent_session_id.to_owned(), cli_path.to_owned());
            let stop = move |env: Option<&_>| {
                stopper(BackgroundStop {
                    agent_session_id: agent_session_id.clone(),
                    cli_path: cli_path.clone(),
                    env: env.cloned(),
                })
            };
            let service = self.0.get();
            Ok(
                stop_background_session_on_account(service, agent.name(), account_id, &stop)
                    .await?,
            )
        })
    }
}

impl fmt::Debug for AccountStops {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountStops")
            .finish_non_exhaustive()
    }
}

impl RemovableWorktrees for Worktrees {
    fn is_on_host(&self, project_path: &str) -> bool {
        TaskWorktrees::is_on_host(self, project_path)
    }

    fn ownership<'a>(
        &'a self,
        project_path: &'a str,
        worktree_path: &'a str,
        owner: &'a WorktreeOwner,
    ) -> Work<'a, Option<RemoteWorktreeOwnership>> {
        Box::pin(async move {
            Ok(match self.remote_worktree_backend_for(project_path) {
                Some(host) => Some(host.worktree_ownership(worktree_path, owner).await?),
                None => None,
            })
        })
    }

    fn head<'a>(&'a self, worktree_path: &'a str) -> LocalBoxFuture<'a, WorktreeHead> {
        Box::pin(self.git().read_worktree_head(worktree_path))
    }

    fn wait_for_creation<'a>(&'a self, worktree_path: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            self.wait_for_worktree_creation(worktree_path).await;
        })
    }

    fn prepare<'a>(
        &'a self,
        worktree_path: &'a str,
        profile: WorktreeRemovalProfile,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(self.prepare_worktree_for_removal(worktree_path, profile, None))
    }

    fn remover<'a>(&'a self, project_path: &'a str) -> Work<'a, Rc<dyn WorktreeRemover>> {
        Box::pin(async move {
            Ok(Rc::new(self.manager(project_path).await?) as Rc<dyn WorktreeRemover>)
        })
    }

    fn lock_in_background(&self, project_path: &str, label: String) -> Work<'static, Held> {
        let request = LockRequest {
            priority: GitQueuePriority::Background,
            label,
            on_wait_progress: None,
        };
        self.lock(project_path, request)
    }

    fn schedule_deletion(&self, project_path: &str) {
        self.schedule_removed_worktree_deletion(project_path);
    }
}

impl WorktreeRemover for WorktreeManager {
    fn remove<'a>(
        &'a self,
        worktree_path: &'a str,
        options: &'a WorktreeRemovalOptions,
    ) -> Work<'a, bool> {
        Box::pin(self.remove_worktree(worktree_path, options))
    }

    fn move_aside<'a>(
        &'a self,
        worktree_path: &'a str,
        options: &'a WorktreeRemovalOptions,
    ) -> Work<'a, bool> {
        Box::pin(self.move_worktree_aside(worktree_path, options))
    }

    fn prune(&self) -> Work<'_, ()> {
        Box::pin(self.prune_worktrees())
    }

    fn remove_branch<'a>(&'a self, branch_name: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(Self::remove_branch(self, branch_name))
    }
}
