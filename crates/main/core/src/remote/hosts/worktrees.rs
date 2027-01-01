//! The worktrees of a project on a host, as `git-worktrees` asks for them. The work is `HostWorktrees`.

use std::sync::Arc;

use futures_util::future::ready;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_git_worktrees::error::WorktreeError;
use kangentic_git_worktrees::git::remote_worktree::{
    RemotePendingChanges, RemoteWorktreeAnswer, RemoteWorktreeBackend, RemoteWorktreeOwnership,
    RemoteWorktreeRemoval, RemoteWorktreeResolver, WorktreeNotOursError, WorktreeOwner,
};
use kangentic_git_worktrees::worktree_manager::{
    CreationOptions, EnsureWorktreeResult, WorktreeCreateResult, WorktreeGitConfig, WorktreeSkip,
};
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::git::remote_worktrees::{self as host, HostWorktrees};
use kangentic_shared_types::Task;
use tokio_util::sync::CancellationToken;

use super::HostsLater;

struct OnHost(HostWorktrees);

/// The projects cannot be read, so nobody knows where the worktree is. That is never "on this computer".
struct UnknownPlace(HostError);

/// The original's errors are told apart by their names.
fn failure(error: HostError) -> WorktreeError {
    match error.name() {
        ABORTED => WorktreeError::Aborted(AbortError),
        host::WORKTREE_NOT_OURS_ERROR_NAME => {
            WorktreeError::NotOurs(WorktreeNotOursError::new(error.message()))
        }
        _ => WorktreeError::Outside(Arc::new(error)),
    }
}

/// The name of the error that `throwIfAborted` throws. What else fails after the signal keeps its own.
const ABORTED: &str = "AbortError";

fn stopped_by(signal: Option<&CancellationToken>) -> Option<HostError> {
    let is_stopped = signal.is_some_and(CancellationToken::is_cancelled);
    is_stopped.then(|| HostError::named(ABORTED, "The operation was aborted"))
}

fn owner_there(owner: &WorktreeOwner) -> host::WorktreeOwner {
    host::WorktreeOwner {
        id: owner.id.clone(),
        branch: owner.branch.clone(),
    }
}

const fn removal(removal: host::RemoteWorktreeRemoval) -> RemoteWorktreeRemoval {
    match removal {
        host::RemoteWorktreeRemoval::Removed => RemoteWorktreeRemoval::Removed,
        host::RemoteWorktreeRemoval::NotOurs => RemoteWorktreeRemoval::NotOurs,
        host::RemoteWorktreeRemoval::Failed => RemoteWorktreeRemoval::Failed,
    }
}

const fn ownership(ownership: host::RemoteWorktreeOwnership) -> RemoteWorktreeOwnership {
    match ownership {
        host::RemoteWorktreeOwnership::Ours => RemoteWorktreeOwnership::Ours,
        host::RemoteWorktreeOwnership::NotOurs => RemoteWorktreeOwnership::NotOurs,
        host::RemoteWorktreeOwnership::Gone => RemoteWorktreeOwnership::Gone,
    }
}

fn ensured(result: host::EnsureWorktreeResult) -> EnsureWorktreeResult {
    match result {
        host::EnsureWorktreeResult::Created(created) => {
            EnsureWorktreeResult::Created(WorktreeCreateResult {
                worktree_path: created.worktree_path,
                branch_name: created.branch_name,
                worktree_folder: created.worktree_folder,
                base_branch: created.base_branch,
                fork_point_sha: created.fork_point_sha,
            })
        }
        host::EnsureWorktreeResult::Reused => EnsureWorktreeResult::Skipped(WorktreeSkip::Reused),
        host::EnsureWorktreeResult::Skipped(reason) => {
            EnsureWorktreeResult::Skipped(WorktreeSkip::Because(reason))
        }
    }
}

impl RemoteWorktreeBackend for OnHost {
    fn ensure_worktree<'a>(
        &'a self,
        task: &'a Task,
        git_config: &'a WorktreeGitConfig,
        options: CreationOptions<'a>,
    ) -> RemoteWorktreeAnswer<'a, EnsureWorktreeResult> {
        Box::pin(async move {
            let config = host::WorktreeGitConfig {
                worktrees_enabled: git_config.worktrees_enabled,
                default_base_branch: &git_config.default_base_branch,
            };
            let signal = options.signal;
            let stop = move || stopped_by(signal);
            let made = self
                .0
                .ensure_worktree(task, config, options.on_progress, Some(&stop))
                .await;
            made.map(ensured).map_err(failure)
        })
    }

    fn remove_worktree<'a>(
        &'a self,
        worktree_path: &'a str,
        owner: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeRemoval> {
        Box::pin(async move {
            let owner = owner_there(owner);
            Ok(removal(self.0.remove_worktree(worktree_path, &owner).await))
        })
    }

    fn worktree_ownership<'a>(
        &'a self,
        worktree_path: &'a str,
        owner: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeOwnership> {
        Box::pin(async move {
            let owner = owner_there(owner);
            let whose = self.0.worktree_ownership(worktree_path, &owner).await;
            whose.map(ownership).map_err(failure)
        })
    }

    fn pending_changes<'a>(
        &'a self,
        worktree_path: &'a str,
        owner: Option<&'a WorktreeOwner>,
    ) -> RemoteWorktreeAnswer<'a, RemotePendingChanges> {
        Box::pin(async move {
            let owner = owner.map(owner_there);
            let changes = self.0.pending_changes(worktree_path, owner.as_ref()).await;
            let changes = changes.map_err(failure)?;
            Ok(RemotePendingChanges {
                uncommitted_file_count: changes.uncommitted_file_count,
                current_branch: changes.current_branch,
            })
        })
    }
}

impl UnknownPlace {
    fn refuse<T: Send + 'static>(&self) -> RemoteWorktreeAnswer<'static, T> {
        Box::pin(ready(Err(failure(self.0.clone()))))
    }
}

impl RemoteWorktreeBackend for UnknownPlace {
    fn ensure_worktree<'a>(
        &'a self,
        _: &'a Task,
        _: &'a WorktreeGitConfig,
        _: CreationOptions<'a>,
    ) -> RemoteWorktreeAnswer<'a, EnsureWorktreeResult> {
        self.refuse()
    }

    fn remove_worktree<'a>(
        &'a self,
        _: &'a str,
        _: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeRemoval> {
        self.refuse()
    }

    fn worktree_ownership<'a>(
        &'a self,
        _: &'a str,
        _: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeOwnership> {
        self.refuse()
    }

    fn pending_changes<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a WorktreeOwner>,
    ) -> RemoteWorktreeAnswer<'a, RemotePendingChanges> {
        self.refuse()
    }
}

/// Tells for each project whether its worktrees are on a host.
pub fn resolver(hosts: HostsLater) -> RemoteWorktreeResolver {
    Arc::new(move |project_path| {
        let found = match hosts.get() {
            Some(hosting) => hosting.worktrees.worktrees_of(project_path),
            None => match hosts.remote_of(project_path) {
                Ok(None) => Ok(None),
                Ok(Some(_)) => Err(super::no_hosting()),
                Err(error) => Err(error),
            },
        };
        match found {
            Ok(worktrees) => {
                worktrees.map(|there| Arc::new(OnHost(there)) as Arc<dyn RemoteWorktreeBackend>)
            }
            Err(error) => Some(Arc::new(UnknownPlace(error))),
        }
    })
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::WorktreeSkipReason;

    use super::*;

    /// `Failed` is tried again, and `NotOurs` never is. A folder that is `Gone` may be forgotten.
    #[test]
    fn what_a_host_says_of_a_worktree_stays_what_it_is() {
        use host::{RemoteWorktreeOwnership as Whose, RemoteWorktreeRemoval as Removal};
        let removals = [Removal::Removed, Removal::NotOurs, Removal::Failed];
        let expected = [
            RemoteWorktreeRemoval::Removed,
            RemoteWorktreeRemoval::NotOurs,
            RemoteWorktreeRemoval::Failed,
        ];
        assert_eq!(removals.map(removal), expected);
        let owners = [Whose::Ours, Whose::NotOurs, Whose::Gone];
        let expected = [
            RemoteWorktreeOwnership::Ours,
            RemoteWorktreeOwnership::NotOurs,
            RemoteWorktreeOwnership::Gone,
        ];
        assert_eq!(owners.map(ownership), expected);

        let made = ensured(host::EnsureWorktreeResult::Created(host::CreatedWorktree {
            worktree_path: "/here/fix-1".to_owned(),
            branch_name: "fix".to_owned(),
            worktree_folder: "fix-1".to_owned(),
            base_branch: Some("main".to_owned()),
            fork_point_sha: Some("abc".to_owned()),
        }));
        let expected = EnsureWorktreeResult::Created(WorktreeCreateResult {
            worktree_path: "/here/fix-1".to_owned(),
            branch_name: "fix".to_owned(),
            worktree_folder: "fix-1".to_owned(),
            base_branch: Some("main".to_owned()),
            fork_point_sha: Some("abc".to_owned()),
        });
        assert_eq!(made, expected);
        let skipped = [
            ensured(host::EnsureWorktreeResult::Reused),
            ensured(host::EnsureWorktreeResult::Skipped(
                WorktreeSkipReason::NoCommits,
            )),
        ];
        let expected = [
            WorktreeSkip::Reused,
            WorktreeSkip::Because(WorktreeSkipReason::NoCommits),
        ];
        assert_eq!(skipped, expected.map(EnsureWorktreeResult::Skipped));
    }

    #[test]
    fn only_the_signals_own_error_is_an_abort() {
        let signal = CancellationToken::new();
        assert!(stopped_by(None).is_none() && stopped_by(Some(&signal)).is_none());
        signal.cancel();
        let stopped = failure(stopped_by(Some(&signal)).unwrap());
        assert!(matches!(stopped, WorktreeError::Aborted(_)));

        let not_ours = HostError::named(host::WORKTREE_NOT_OURS_ERROR_NAME, "another task's");
        assert!(matches!(failure(not_ours), WorktreeError::NotOurs(_)));
        assert!(matches!(
            failure(HostError::new("no answer")),
            WorktreeError::Outside(_)
        ));
    }
}
