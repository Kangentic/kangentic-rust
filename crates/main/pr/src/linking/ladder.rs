//! `resolvePRViaLadder`: the ways to find a task's pull request, the surest one first.

use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{RepositoryError, TaskRepository};
use kangentic_shared_types::{Number, Task};

use super::{LookFailure, PrLinkRequest, PrLinks, filled};
use crate::shared::connector::ResolvedPr;
use crate::shared::dispatch::DeferredDegrade;
use crate::shared::errors::PrError;

/// More branches than this at one commit say nothing about whose they are.
const MAX_TIP_BRANCH_CANDIDATES: usize = 2;

/// A task, and what is known of its work.
pub(super) struct Ladder<'look> {
    pub links: &'look PrLinks,
    pub request: &'look PrLinkRequest,
    pub task: &'look Task,
    /// The task's checkout, or else the project's.
    pub cwd: &'look str,
    /// The branch in the task's checkout, or else the one it was given.
    pub branch: Option<&'look str>,
    /// The commit in the task's checkout, or else the last one seen there.
    pub effective_sha: Option<&'look str>,
    /// The branch the work starts from. `None` when nobody said.
    pub known_base: Option<&'look str>,
    pub remote_urls: Option<&'look [String]>,
}

impl Ladder<'_> {
    /// The pull request, or `None` when each way was tried and none found one. `pushed_branch` gets the
    /// branch the task's commit was pushed to, also when the look fails after that.
    pub async fn climb(
        &self,
        pushed_branch: &mut Option<String>,
    ) -> Result<Option<ResolvedPr>, LookFailure> {
        let registry = &self.links.parts().registry;
        let git = &self.links.parts().git;
        let task = self.task;
        let options = self.request.resolve_options;
        let project = self.request.project_path.as_deref().unwrap_or(self.cwd);
        let has_checkout = filled(task.worktree_path.as_deref()).is_some();
        let branch = filled(self.branch);
        let recorded = filled(task.pushed_branch.as_deref());
        let mut degrade = DeferredDegrade::default();

        if let Some(number) = task.pr_number {
            let found = registry
                .resolve_pr_by_number(self.cwd, number, options)
                .await;
            if let Some(found) = degrade.attempt(found)? {
                return Ok(Some(found));
            }
        }
        if let Some(branch) = branch.filter(|_| has_checkout)
            && let Some(found) = degrade.attempt(self.of_branch(branch).await)?
        {
            return Ok(Some(found));
        }
        // Without commits of its own, the task's commit is the last one of somebody else's pull request.
        let own_sha = match self.effective_sha {
            Some(sha) => {
                let base = self.known_base.unwrap_or("main");
                let has_own = git.has_commits_ahead_of_base(project, base, sha).await;
                has_own.then_some(sha)
            }
            None => None,
        };
        if let Some(sha) = own_sha
            && registry.commit_anchor_self_verifies(project).await
        {
            let found = registry
                .resolve_pr_by_commit(project, sha, self.branch, options)
                .await;
            if let Some(found) = degrade.attempt(found)?
                && !self.is_held_by_another(&found, "by commit")?
            {
                return Ok(Some(found));
            }
        }
        if let Some(branch) = branch.filter(|_| !has_checkout)
            && let Some(found) = degrade.attempt(self.of_branch(branch).await)?
        {
            return Ok(Some(found));
        }
        if let Some(recorded) = recorded.filter(|recorded| Some(*recorded) != self.branch)
            && let Some(found) = degrade.attempt(self.of_branch(recorded).await)?
        {
            return Ok(Some(found));
        }
        if let (Some(sha), Some(base)) = (self.effective_sha, self.known_base) {
            let refs = git.read_refs_pointing_at_sha(project, sha, base).await;
            let candidates: Vec<String> = refs
                .remote_branches
                .into_iter()
                .filter(|_| !refs.points_at_base_tip)
                .filter(|name| {
                    Some(name.as_str()) != self.branch && Some(name) != task.pushed_branch.as_ref()
                })
                .collect();
            if (1..=MAX_TIP_BRANCH_CANDIDATES).contains(&candidates.len()) {
                let found = self
                    .at_the_tip(candidates, own_sha.is_some(), &mut degrade, pushed_branch)
                    .await?;
                if found.is_some() {
                    return Ok(found);
                }
            }
        }
        degrade
            .pending()
            .map_or(Ok(None), |error| Err(error.into()))
    }

    async fn of_branch(&self, branch: &str) -> Result<Option<ResolvedPr>, PrError> {
        // The project's default is no base of the task's own, so it does not choose between two.
        let base = filled(self.task.base_branch.as_deref())
            .or_else(|| filled(self.task.resolved_base_branch.as_deref()));
        let registry = &self.links.parts().registry;
        registry
            .resolve_pr_for_branch(self.cwd, branch, base, self.request.resolve_options)
            .await
    }

    /// Looks at the branches on the remotes whose last commit is the task's.
    async fn at_the_tip(
        &self,
        candidates: Vec<String>,
        has_own_commits: bool,
        degrade: &mut DeferredDegrade,
        pushed_branch: &mut Option<String>,
    ) -> Result<Option<ResolvedPr>, LookFailure> {
        let mut hits: Vec<(&String, ResolvedPr)> = Vec::new();
        for candidate in &candidates {
            if let Some(found) = degrade.attempt(self.of_branch(candidate).await)? {
                hits.push((candidate, found));
            }
        }
        match (hits.first(), &candidates[..]) {
            (Some((candidate, found)), _) => {
                let is_one = hits.iter().all(|(_, other)| other.number == found.number);
                if is_one
                    && !self.is_branch_of_another(candidate)?
                    && !self.is_held_by_another(found, "by remote tip")?
                {
                    *pushed_branch = Some((*candidate).clone());
                    return Ok(Some(found.clone()));
                }
            }
            (None, [candidate]) if has_own_commits && !self.is_branch_of_another(candidate)? => {
                *pushed_branch = Some(candidate.clone());
            }
            (None, _) => {}
        }
        Ok(None)
    }

    /// The first task that is another one than this.
    fn other_task(
        &self,
        list: impl Fn(&TaskRepository<'_>) -> Result<Vec<Task>, RepositoryError>,
        counts: impl Fn(&Task) -> bool,
    ) -> Result<Option<Task>, ArtifactError> {
        let listed = self
            .links
            .on_board(&self.request.project_id, |connection| {
                list(&TaskRepository::new(connection, &SystemStamps))
            })?;
        let mut others = listed.into_iter().filter(|other| other.id != self.task.id);
        Ok(others.find(counts))
    }

    fn holder_of(&self, number: Number) -> Result<Option<Task>, ArtifactError> {
        let registry = &self.links.parts().registry;
        // The same number in another repository is another pull request.
        let is_of_this_repository = |other: &Task| {
            !filled(other.pr_url.as_deref())
                .is_some_and(|url| registry.is_foreign_pull_request(url, self.remote_urls))
        };
        self.other_task(
            |tasks| tasks.list_by_pr_number(number),
            is_of_this_repository,
        )
    }

    /// Whether another task has this pull request, which one found by a commit alone is then not.
    fn is_held_by_another(&self, found: &ResolvedPr, tier: &str) -> Result<bool, ArtifactError> {
        let holder = self.holder_of(found.number)?;
        if let Some(holder) = &holder {
            tracing::info!(
                "[pr-linking] Refused PR #{} {tier} for \"{}\" (#{}): already linked to \"{}\" (#{})",
                found.number,
                self.task.title,
                self.task.display_id,
                holder.title,
                holder.display_id
            );
        }
        Ok(holder.is_some())
    }

    fn is_branch_of_another(&self, candidate: &str) -> Result<bool, ArtifactError> {
        let holder = self.other_task(
            |tasks| tasks.list_by_branch_or_pushed_branch(candidate),
            |_| true,
        )?;
        if let Some(holder) = &holder {
            tracing::info!(
                "[pr-linking] Refused remote branch \"{candidate}\" at the tip of \"{}\" (#{}): it belongs to \
                 \"{}\" (#{})",
                self.task.title,
                self.task.display_id,
                holder.title,
                holder.display_id
            );
        }
        Ok(holder.is_some())
    }
}
