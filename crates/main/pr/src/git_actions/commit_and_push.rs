//! `commit-and-push.ts`: the git runs of a commit, a push, and a pull of the pull request's newer commits.

use std::sync::Arc;

use kangentic_agent_common::shared::temp_text_file::with_temp_text_file;
use kangentic_git_core::history::base_ref::is_option_shaped_ref;
use kangentic_git_core::process::push_command::is_safe_branch_name;
use kangentic_git_core::worktree::half_made_worktree::{
    met_half_made_worktree, past_half_made_worktrees,
};
use kangentic_git_core::worktree::worktree_head::is_sha_shaped;
use kangentic_git_worktrees::state::work_state::GitWorkDetail;
use kangentic_shared_domain::js;
use kangentic_shared_types::{GitActionStep, Number};

use super::action_target::{GitActionError, GitActions};
use super::failure::{FAILURE_OUTPUT_MAX_CHARS, GitActionFailure, classify_git_run, failure_line};
use super::run_git_captured::{CaptureOptions, CapturedGitRun, output_tail, run_git_captured};
use crate::linking::filled;

/// `StepOutcome`: `None` when it worked.
pub type StepOutcome = Option<GitActionFailure>;

fn failure_of(step: GitActionStep, run: &CapturedGitRun) -> GitActionFailure {
    classify_git_run(step, run, output_tail(run, FAILURE_OUTPUT_MAX_CHARS))
}

fn for_user(step: GitActionStep, message: impl Into<String>) -> GitActionFailure {
    GitActionFailure::User {
        step,
        message: message.into(),
    }
}

/// `PushDestination`: where a push goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushDestination {
    /// The remote, by its name or its address.
    pub target: String,
    /// What the user reads for it.
    pub label: String,
    /// The branch there.
    pub branch: String,
    /// Whether the branch is new there.
    pub publish: bool,
    /// Whether the target is an address.
    pub by_url: bool,
}

/// `pushDestination(work)`. `None` when there is nowhere to push to.
#[must_use]
pub fn push_destination(work: &GitWorkDetail) -> Option<PushDestination> {
    let state = &work.state;
    let branch = state.branch.as_ref()?;
    if let Some(url) = filled(work.push_url.as_deref()) {
        return Some(PushDestination {
            branch: filled(state.push_target.as_deref())?.to_owned(),
            label: state
                .push_repository
                .clone()
                .unwrap_or_else(|| url.to_owned()),
            target: url.to_owned(),
            publish: false,
            by_url: true,
        });
    }
    let remote = work.push_remote.as_ref()?;
    Some(PushDestination {
        target: remote.clone(),
        label: remote.clone(),
        branch: state.push_target.as_ref().unwrap_or(branch).clone(),
        publish: state.push_target.is_none(),
        by_url: false,
    })
}

/// `isPassableTarget(target, branch)`: whether git reads both as what they are, and not as an option.
fn is_passable_target(target: &str, branch: &str) -> bool {
    let splits = |character: char| js::is_space(character) || character == ':';
    !is_option_shaped_ref(target) && is_safe_branch_name(branch) && !branch.contains(splits)
}

impl GitActions {
    async fn action_run<Argument: AsRef<str> + Sync>(
        &self,
        directory: &str,
        args: &[Argument],
    ) -> Result<CapturedGitRun, GitActionError> {
        Ok(run_git_captured(self.git(), directory, args, CaptureOptions::default()).await?)
    }

    /// `commitChanges(directory, work, message)`: commits what is staged, or everything when nothing is. After
    /// a failure nothing is staged that was not before.
    ///
    /// # Errors
    /// When git could not be run.
    pub async fn commit_changes(
        &self,
        directory: &str,
        work: &GitWorkDetail,
        message: &str,
    ) -> Result<StepOutcome, GitActionError> {
        let stage_all = work.state.staged_file_count == Number::from(0);
        let mut has_head = true;
        if stage_all {
            has_head = self.has_head(directory, CaptureOptions::default()).await?;
            let added = self
                .action_run(directory, &["add", "-A", "--", ":/"])
                .await?;
            if !added.worked() {
                return Ok(Some(failure_of(GitActionStep::Commit, &added)));
            }
        }
        let git = self.git();
        let committed = if git.remote_git_runner_for(directory).is_some() {
            self.action_run(directory, &["commit", "-m", message])
                .await?
        } else {
            let files = Arc::clone(&git.parts().files);
            let temp_directory = &self.parts().temp_directory;
            with_temp_text_file(files, temp_directory, message, async |file: String| {
                self.action_run(directory, &["commit", "-F", &file]).await
            })
            .await?
        };
        if committed.worked() {
            return Ok(None);
        }
        if stage_all {
            // Before the first commit there is nothing to restore the index from.
            let args: &[&str] = if has_head {
                &["restore", "--staged", "--", ":/"]
            } else {
                &["rm", "-r", "--cached", "-q", "--", "."]
            };
            self.action_run(directory, args).await?;
        }
        Ok(Some(failure_of(GitActionStep::Commit, &committed)))
    }

    /// `pushCommits(directory, work)`. It never forces.
    ///
    /// # Errors
    /// When git could not be run.
    pub async fn push_commits(
        &self,
        directory: &str,
        work: &GitWorkDetail,
    ) -> Result<StepOutcome, GitActionError> {
        let step = GitActionStep::Push;
        let Some(destination) = push_destination(work) else {
            let message = if filled(work.push_url.as_deref()).is_some() {
                "The pull request names no branch to push to"
            } else {
                "This repository has no remote"
            };
            return Ok(Some(for_user(step, message)));
        };
        if !is_passable_target(&destination.target, &destination.branch) {
            let message = format!(
                "Git cannot push to {}/{}",
                destination.label, destination.branch
            );
            return Ok(Some(for_user(step, message)));
        }
        let mut args = vec!["push".to_owned()];
        if destination.publish {
            args.push("-u".to_owned());
        }
        args.push(destination.target);
        args.push(format!("HEAD:refs/heads/{}", destination.branch));
        let pushed = self.action_run(directory, &args).await?;
        Ok((!pushed.worked()).then(|| failure_of(step, &pushed)))
    }

    /// `pullPullRequestHead(directory, work, beforeMerge)`: fetches the pull request's newest commit, and moves
    /// the branch forward to it. `before_merge` can still stop that.
    ///
    /// # Errors
    /// When git could not be run, or `before_merge` refuses.
    pub async fn pull_pull_request_head(
        &self,
        directory: &str,
        work: &GitWorkDetail,
        before_merge: impl FnOnce() -> Result<(), GitActionError>,
    ) -> Result<StepOutcome, GitActionError> {
        let step = GitActionStep::Pull;
        let source = filled(work.push_url.as_deref().or(work.push_remote.as_deref()));
        let branch = filled(work.state.push_target.as_deref());
        let sha = filled(work.pull_request_head_sha.as_deref());
        let (Some(source), Some(branch), Some(sha)) = (source, branch, sha) else {
            let message = "The pull request names no branch to pull from";
            return Ok(Some(for_user(step, message)));
        };
        if !is_passable_target(source, branch) || !is_sha_shaped(sha) {
            let message = "The pull request names a branch git cannot pull from";
            return Ok(Some(for_user(step, message)));
        }
        let reference = format!("refs/heads/{branch}");
        let args = ["fetch", "--no-tags", source, &reference];
        let met = |run: &Result<CapturedGitRun, GitActionError>| {
            run.as_ref()
                .is_ok_and(|run| !run.worked() && met_half_made_worktree(&run.stderr))
        };
        let fetched =
            past_half_made_worktrees(None, None, met, || self.action_run(directory, &args)).await?;
        if !fetched.worked() {
            return Ok(Some(match failure_of(step, &fetched) {
                GitActionFailure::Agent { .. } => for_user(step, failure_line(&fetched)),
                classified @ GitActionFailure::User { .. } => classified,
            }));
        }
        before_merge()?;
        let merged = self
            .action_run(directory, &["merge", "--ff-only", sha])
            .await?;
        if merged.worked() {
            return Ok(None);
        }
        Ok(Some(if merged.unfinished.is_some() {
            failure_of(step, &merged)
        } else {
            GitActionFailure::Agent {
                step,
                output: output_tail(&merged, FAILURE_OUTPUT_MAX_CHARS),
            }
        }))
    }
}
