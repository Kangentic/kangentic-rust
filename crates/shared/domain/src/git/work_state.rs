//! What a checkout has to commit, push or open, and the next step to offer.

use kangentic_shared_types::{
    GitWorkPrHead, GitWorkState, PRCreateBlock, PRCreateBlockKind, PRState, Task,
};
use serde::Serialize;

use kangentic_shared_types::text_enum;

fn filled(text: &Option<String>) -> Option<&str> {
    text.as_deref().filter(|text| !text.is_empty())
}

/// The branch a task's work is compared with: the one the user chose, the one the worktree was cut from, or the
/// project's.
#[must_use]
pub fn task_git_base<'a>(task: &'a Task, default_base: &'a str) -> &'a str {
    filled(&task.base_branch)
        .or_else(|| filled(&task.resolved_base_branch))
        .unwrap_or(default_base)
}

/// Forgets where the linked pull request's commits live. `NO_PR_HEAD` of the original.
pub fn clear_pr_head(task: &mut Task) {
    task.pr_head_sha = None;
    task.pr_head_branch = None;
    task.pr_head_repository = None;
    task.pr_maintainer_can_push = None;
    task.pr_head_local_sha = None;
}

/// Where the commits of a task's open pull request live.
#[must_use]
pub fn task_pr_head(task: &Task) -> Option<GitWorkPrHead> {
    let is_over = task
        .pr_state
        .as_ref()
        .is_some_and(|state| *state == PRState::Merged || *state == PRState::Closed);
    let is_known = [
        &task.pr_head_sha,
        &task.pr_head_local_sha,
        &task.pr_head_repository,
    ]
    .into_iter()
    .any(|part| filled(part).is_some());
    (!is_over && is_known).then(|| GitWorkPrHead {
        sha: task.pr_head_sha.clone(),
        local_sha: task.pr_head_local_sha.clone(),
        branch: task.pr_head_branch.clone(),
        repository: task.pr_head_repository.clone(),
        maintainer_can_push: task.pr_maintainer_can_push,
    })
}

/// Why Create pull request is off. The original has it in English only.
#[must_use]
pub fn create_pull_request_blocked_text(block: &PRCreateBlock) -> String {
    let provider = &block.provider;
    match block.kind {
        PRCreateBlockKind::SignInMissing => format!("Connect {provider} in Backlog > Import Tasks"),
        PRCreateBlockKind::SignInReadOnly => {
            format!("{provider} sign-in is read-only. Reconnect it in Backlog > Import Tasks")
        }
    }
}

/// How many commits a push has to send. None when the base branch already has the work.
#[must_use]
pub fn pushable_commit_count(state: &GitWorkState) -> f64 {
    if state.adds_nothing_to_base {
        0.0
    } else {
        state.unpushed_commit_count.get()
    }
}

text_enum! {
    /// What a card's git mark says.
    pub enum GitWorkBadge {
        PrProblems = "pr-problems",
        Uncommitted = "uncommitted",
        Unpushed = "unpushed",
        PrReady = "pr-ready",
    }
}

/// The most pressing of them. `pr_fix_count` is how many problems the pull request has.
#[must_use]
pub fn git_work_badge(
    pr_fix_count: usize,
    pr_ready: bool,
    state: Option<&GitWorkState>,
) -> Option<GitWorkBadge> {
    if pr_fix_count > 0 {
        Some(GitWorkBadge::PrProblems)
    } else if state.is_some_and(|state| state.uncommitted_file_count.get() > 0.0) {
        Some(GitWorkBadge::Uncommitted)
    } else if state.is_some_and(|state| pushable_commit_count(state) > 0.0) {
        Some(GitWorkBadge::Unpushed)
    } else {
        pr_ready.then_some(GitWorkBadge::PrReady)
    }
}

text_enum! {
    /// A push to a branch the remote has, or the first one.
    pub enum GitPushAction {
        Push = "push",
        Publish = "publish",
    }
}

/// The git actions to offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitActionsAvailable {
    pub commit: bool,
    pub push: Option<GitPushAction>,
    pub pull_pull_request: bool,
    pub create_pull_request: bool,
}

fn push_action(state: &GitWorkState) -> Option<GitPushAction> {
    if pushable_commit_count(state) == 0.0 {
        return None;
    }
    if filled(&state.push_repository).is_some() {
        return filled(&state.push_target).map(|_| GitPushAction::Push);
    }
    state.has_remote.then_some(match state.push_target {
        Some(_) => GitPushAction::Push,
        None => GitPushAction::Publish,
    })
}

/// None of them while the checkout is on no branch.
#[must_use]
pub fn available_git_actions(
    state: Option<&GitWorkState>,
    has_pull_request: bool,
) -> GitActionsAvailable {
    let Some(state) = state.filter(|state| state.branch.is_some()) else {
        return GitActionsAvailable::default();
    };
    GitActionsAvailable {
        commit: state.uncommitted_file_count.get() > 0.0,
        push: push_action(state),
        pull_pull_request: state.pull_request_ahead,
        create_pull_request: state.can_create_pull_request
            && !has_pull_request
            && !state.on_base_branch
            && !state.adds_nothing_to_base
            && state.ahead_of_base_count.get() > 0.0,
    }
}

text_enum! {
    /// The one git action to offer first.
    pub enum GitNextStep {
        Commit = "commit",
        PullPullRequest = "pull-pull-request",
        Publish = "publish",
        Push = "push",
        CreatePullRequest = "create-pull-request",
    }
}

#[must_use]
pub fn git_next_step(state: Option<&GitWorkState>, has_pull_request: bool) -> Option<GitNextStep> {
    let available = available_git_actions(state, has_pull_request);
    if available.commit {
        return Some(GitNextStep::Commit);
    }
    if available.pull_pull_request {
        return Some(GitNextStep::PullPullRequest);
    }
    match available.push {
        Some(GitPushAction::Push) => Some(GitNextStep::Push),
        Some(GitPushAction::Publish) => Some(GitNextStep::Publish),
        None => available
            .create_pull_request
            .then_some(GitNextStep::CreatePullRequest),
    }
}

/// How many files a commit takes: the staged ones, or all when nothing is staged.
#[must_use]
pub fn commit_file_count(state: &GitWorkState) -> f64 {
    let staged = state.staged_file_count.get();
    if staged > 0.0 {
        staged
    } else {
        state.uncommitted_file_count.get()
    }
}
