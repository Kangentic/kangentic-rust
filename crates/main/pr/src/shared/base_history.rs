//! `pr-base-history.ts`: tells a pull request that owns a commit from one whose base already had it.

use std::collections::HashMap;

use futures_util::future::BoxFuture;
use kangentic_git_core::Git;

/// What a connector asks git about a commit.
pub trait CommitHistory: Send + Sync {
    /// `isShaContainedInRef`: whether `reference` holds the commit. `None` when git cannot say.
    fn is_sha_contained_in_ref<'call>(
        &'call self,
        repo_cwd: &'call str,
        reference: &'call str,
        sha: &'call str,
    ) -> BoxFuture<'call, Option<bool>>;
}

impl CommitHistory for Git {
    fn is_sha_contained_in_ref<'call>(
        &'call self,
        repo_cwd: &'call str,
        reference: &'call str,
        sha: &'call str,
    ) -> BoxFuture<'call, Option<bool>> {
        Box::pin(Self::is_sha_contained_in_ref(
            self, repo_cwd, reference, sha,
        ))
    }
}

/// `dropCandidatesSharingBaseHistory`: leaves out each pull request that is not merged and whose base branch
/// already holds the commit. Each base branch is asked about once.
pub async fn drop_candidates_sharing_base_history<Item: Send>(
    history: &dyn CommitHistory,
    repo_cwd: &str,
    commit_sha: &str,
    items: Vec<Item>,
    is_merged: impl Fn(&Item) -> bool + Send,
    base_ref_of: impl Fn(&Item) -> Option<String> + Send,
) -> Vec<Item> {
    let mut containment_by_base: HashMap<String, Option<bool>> = HashMap::new();
    let mut survivors = Vec::new();
    for item in items {
        let base_ref = base_ref_of(&item).filter(|base| !base.is_empty() && !is_merged(&item));
        let Some(base_ref) = base_ref else {
            survivors.push(item);
            continue;
        };
        let containment = if let Some(known) = containment_by_base.get(&base_ref) {
            *known
        } else {
            let answer = history
                .is_sha_contained_in_ref(repo_cwd, &base_ref, commit_sha)
                .await;
            containment_by_base.insert(base_ref, answer);
            answer
        };
        if containment != Some(true) {
            survivors.push(item);
        }
    }
    survivors
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Holds the commit in `main`, does not in `release`, and cannot say for any other branch.
    #[derive(Default)]
    struct FakeHistory {
        asked: Mutex<Vec<String>>,
    }

    impl CommitHistory for FakeHistory {
        fn is_sha_contained_in_ref<'call>(
            &'call self,
            repo_cwd: &'call str,
            reference: &'call str,
            sha: &'call str,
        ) -> BoxFuture<'call, Option<bool>> {
            self.asked
                .lock()
                .unwrap()
                .push(format!("{repo_cwd} {reference} {sha}"));
            let answer = match reference {
                "main" => Some(true),
                "release" => Some(false),
                _ => None,
            };
            Box::pin(async move { answer })
        }
    }

    #[tokio::test]
    async fn drops_only_an_open_one_whose_base_holds_the_commit() {
        let history = FakeHistory::default();
        let items = vec![
            (1, false, Some("main")),
            (2, true, Some("main")),
            (3, false, Some("release")),
            (4, false, Some("gone")),
            (5, false, None),
            (6, false, Some("")),
            (7, false, Some("main")),
            (8, false, Some("gone")),
        ];
        let survivors = drop_candidates_sharing_base_history(
            &history,
            "/repo",
            "abc",
            items,
            |item| item.1,
            |item| item.2.map(str::to_owned),
        )
        .await;
        let numbers: Vec<i32> = survivors.iter().map(|item| item.0).collect();
        assert_eq!(numbers, [2, 3, 4, 5, 6, 8]);
        assert_eq!(
            *history.asked.lock().unwrap(),
            ["/repo main abc", "/repo release abc", "/repo gone abc"]
        );
    }
}
