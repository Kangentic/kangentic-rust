//! Where a linked pull request's commits live, as a task remembers it.

use kangentic_shared_types::{Task, TaskUpdateInput};

use super::{LinkedPr, PrLinks, filled};

/// The five columns of a pull request's head. The default clears them.
#[derive(Default)]
struct HeadColumns {
    sha: Option<String>,
    branch: Option<String>,
    repository: Option<String>,
    maintainer_can_push: Option<bool>,
    /// The commit as the task's checkout names it.
    local_sha: Option<String>,
}

impl PrLinks {
    /// `prHeadPatch`: puts the columns that change into `patch`, and says whether there are any.
    pub(super) async fn patch_head(
        &self,
        patch: &mut TaskUpdateInput,
        task: &Task,
        next: Option<&LinkedPr>,
        is_same: bool,
        is_cleared: bool,
    ) -> bool {
        let wanted = match next {
            _ if is_cleared => HeadColumns::default(),
            None => return false,
            Some(next) => match &next.head {
                // The lookup did not read the head, so the one of the same pull request still stands.
                None if is_same => return false,
                None => HeadColumns::default(),
                Some(head) => HeadColumns {
                    local_sha: self.local_sha(task, head.sha.as_deref(), is_same).await,
                    sha: head.sha.clone(),
                    branch: head.branch.clone(),
                    repository: head.repository.clone(),
                    maintainer_can_push: head.maintainer_can_push,
                },
            },
        };
        fn change<T: PartialEq>(stored: &Option<T>, wanted: Option<T>) -> Option<Option<T>> {
            (*stored != wanted).then_some(wanted)
        }
        patch.pr_head_sha = change(&task.pr_head_sha, wanted.sha);
        patch.pr_head_branch = change(&task.pr_head_branch, wanted.branch);
        patch.pr_head_repository = change(&task.pr_head_repository, wanted.repository);
        patch.pr_maintainer_can_push =
            change(&task.pr_maintainer_can_push, wanted.maintainer_can_push);
        patch.pr_head_local_sha = change(&task.pr_head_local_sha, wanted.local_sha);
        patch.pr_head_sha.is_some()
            || patch.pr_head_branch.is_some()
            || patch.pr_head_repository.is_some()
            || patch.pr_maintainer_can_push.is_some()
            || patch.pr_head_local_sha.is_some()
    }

    /// The head as a full commit of the task's checkout. A platform that lags behind a push names an older
    /// commit, and that one does not replace the newer one.
    async fn local_sha(
        &self,
        task: &Task,
        head_sha: Option<&str>,
        is_same: bool,
    ) -> Option<String> {
        let git = &self.parts().git;
        let stored = task.pr_head_local_sha.clone().filter(|_| is_same);
        let checkout = filled(task.worktree_path.as_deref());
        if let (Some(head_sha), Some(stored)) = (head_sha, &stored)
            && task.pr_head_sha.as_deref() == Some(head_sha)
            && stored.to_lowercase().starts_with(&head_sha.to_lowercase())
        {
            return Some(stored.clone());
        }
        let local = match (filled(head_sha), checkout) {
            (Some(head_sha), Some(checkout)) => {
                git.resolve_commit_in_checkout(checkout, head_sha).await
            }
            _ => None,
        };
        let (Some(local), Some(stored)) = (&local, &stored) else {
            return local.or(stored);
        };
        let is_behind = match checkout {
            Some(checkout) if local != stored => {
                git.is_ancestor_in_checkout(checkout, local, stored).await
            }
            _ => false,
        };
        Some(if is_behind { stored } else { local }.clone())
    }
}
