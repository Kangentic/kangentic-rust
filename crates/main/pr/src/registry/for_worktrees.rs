//! What the crate of the worktrees asks about pull requests.

use std::sync::{Arc, OnceLock, Weak};

use futures_util::future::BoxFuture;
use kangentic_diagnostics::logs::project_log::carry_project_log;
use kangentic_git_core::error::Cause;
use kangentic_git_worktrees::git::local_only_commits::PullRequests;
use kangentic_shared_types::{Number, PRState};

use super::{CreatePullRequestAvailability, PullRequestHeadLocation, PullRequestRegistry};
use crate::shared::connector::PrResolveOptions;

/// The registry as the worktrees see it. They ask it about pull requests, and it asks them about remotes. So the
/// app makes this first, then the worktrees with it, then the registry, and then calls [`Self::bind`]. Until
/// then, and once the registry is gone, it knows no pull request.
#[derive(Default)]
pub struct WorktreePullRequests(OnceLock<Weak<PullRequestRegistry>>);

impl WorktreePullRequests {
    /// The registry that answers from now on. A second call changes nothing.
    pub fn bind(&self, registry: &Arc<PullRequestRegistry>) {
        self.0.get_or_init(|| Arc::downgrade(registry));
    }

    fn registry(&self) -> Option<Arc<PullRequestRegistry>> {
        self.0.get()?.upgrade()
    }
}

impl PullRequests for WorktreePullRequests {
    fn state_by_number<'a>(
        &'a self,
        repo_cwd: &'a str,
        number: f64,
    ) -> BoxFuture<'a, Result<Option<PRState>, Cause>> {
        Box::pin(async move {
            let Some(registry) = self.registry() else {
                return Ok(None);
            };
            let repo_cwd = repo_cwd.to_owned();
            // The caller waits only so long. The lookup goes on without it, as in the original.
            let looking = tokio::spawn(carry_project_log(async move {
                let options = PrResolveOptions::default();
                registry
                    .resolve_pr_by_number(&repo_cwd, Number::new(number), options)
                    .await
            }));
            match looking.await {
                Ok(Ok(found)) => Ok(found.map(|found| found.state)),
                Ok(Err(error)) => Err(Arc::new(error) as Cause),
                Err(error) => Err(Arc::new(error) as Cause),
            }
        })
    }

    fn is_foreign_to<'a>(&'a self, url: &'a str, repo_cwd: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            match self.registry() {
                Some(registry) => registry.pull_request_is_foreign_to(url, repo_cwd).await,
                None => false,
            }
        })
    }

    fn create_availability<'a>(
        &'a self,
        repo_cwd: &'a str,
    ) -> BoxFuture<'a, CreatePullRequestAvailability> {
        Box::pin(async move {
            match self.registry() {
                Some(registry) => registry.create_pull_request_availability(repo_cwd).await,
                None => CreatePullRequestAvailability::default(),
            }
        })
    }

    fn head_location<'a>(
        &'a self,
        repo_cwd: &'a str,
        repository: &'a str,
    ) -> BoxFuture<'a, Option<PullRequestHeadLocation>> {
        Box::pin(async move {
            let registry = self.registry()?;
            registry
                .pull_request_head_location(repo_cwd, repository)
                .await
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::test_support::ScriptedGit;
    use crate::test_support::board::{BoardWorld, links_of};

    #[tokio::test]
    async fn asks_the_registry_once_there_is_one() {
        let answers = json!([["number 7", { "number": 7, "state": "merged" }, { "fails": "transient", "text": "later" }]]);
        let world = BoardWorld::open(&json!({ "tasks": [], "answers": answers }));
        let links = links_of(&world, ScriptedGit::local(|line| panic!("{line}")).git);
        let pull_requests = WorktreePullRequests::default();
        let elsewhere = "https://git.test/fork/app/pull/7";
        assert_eq!(
            pull_requests.state_by_number("/repo", 7.0).await.unwrap(),
            None
        );
        assert!(!pull_requests.is_foreign_to(elsewhere, "/repo").await);
        assert!(!pull_requests.create_availability("/repo").await.can_create);
        assert_eq!(pull_requests.head_location("/repo", "fork/app").await, None);

        pull_requests.bind(&links.parts().registry);
        let state = pull_requests.state_by_number("/repo", 7.0).await;
        assert_eq!(state.unwrap(), Some(PRState::Merged));
        let failure = pull_requests
            .state_by_number("/repo", 7.0)
            .await
            .unwrap_err();
        assert_eq!(failure.to_string(), "later");
        assert!(pull_requests.is_foreign_to(elsewhere, "/repo").await);
        assert!(pull_requests.create_availability("/repo").await.can_create);
        let head = pull_requests.head_location("/repo", "fork/app").await;
        assert_eq!(
            head,
            Some(PullRequestHeadLocation::Url(
                "https://git.test/fork/app.git".to_owned()
            ))
        );

        // It does not keep the registry alive.
        drop(links);
        assert!(!pull_requests.is_foreign_to(elsewhere, "/repo").await);
    }

    #[tokio::test(start_paused = true)]
    async fn looks_on_when_the_caller_stops_waiting() {
        let answers = json!([["number 7", { "number": 7, "after": 500 }]]);
        let world = BoardWorld::open(&json!({ "tasks": [], "answers": answers }));
        let links = links_of(&world, ScriptedGit::local(|line| panic!("{line}")).git);
        let registry = &links.parts().registry;
        let pull_requests = WorktreePullRequests::default();
        pull_requests.bind(registry);

        let holders = Arc::strong_count(registry);
        let looking = pull_requests.state_by_number("/repo", 7.0);
        let waited = tokio::time::timeout(Duration::from_millis(100), looking).await;
        assert!(waited.is_err());
        // A lookup holds the registry until it ends.
        assert_eq!(Arc::strong_count(registry), holders + 1);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(Arc::strong_count(registry), holders);
    }
}
