//! `git-actions.ts` and the end of `failure-delivery.ts`: commit, push, pull and open a pull request for a task or
//! a terminal, and hand what failed to its agent.

use std::sync::Arc;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_app_traits::PartError;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_diagnostics::logs::project_log::carry_project_log;
use kangentic_git_core::GitError;
use kangentic_git_core::history::base_ref::is_option_shaped_ref;
use kangentic_git_worktrees::git::git_queue::GitLockOptions;
use kangentic_git_worktrees::state::work_state::GitWorkDetail;
use kangentic_shared_domain::git::{create_pull_request_blocked_text, task_pr_head};
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::find_live_command_terminal_session;
use kangentic_shared_types::{
    GitActionResult, GitActionResultDonePullRequest, GitActionStep, GitActionTarget,
    GitCommitInput, GitCreatePullRequestInput, Number, PRState, SwimlaneRole, TaskUpdateInput,
};

use super::action_target::{GitActionError, GitActions, ResolvedGitTarget, refused};
use super::commit_and_push::{StepOutcome, push_destination};
use super::failure::{FAILURE_OUTPUT_MAX_CHARS, GitActionFailure};
use super::failure_message::{AskedGitAction, build_git_failure_message};
use crate::PrError;
use crate::agent_delivery::AgentDelivery;
use crate::js_text;
use crate::linking::{LinkPrOptions, filled, short};
use crate::shared::connector::{PrCreateInput, PrLookupCaller, PrResolveOptions};

/// `gitActionsReporter`. One for the whole app, because it remembers what it reported.
pub struct GitActionsReporter(ChokepointReporter);

impl GitActionsReporter {
    /// A reporter that sends to `reports`.
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self(ChokepointReporter::new("git_actions", reports))
    }

    /// `gitActionsReporter.report(error, { tags: { stage } })`
    #[track_caller]
    pub fn report_at(&self, stage: &'static str, error: &Caught) {
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), stage.to_owned())]
                .into_iter()
                .collect(),
            ..ChokepointDetails::default()
        };
        self.0.report(error, details);
    }
}

const DONE: GitActionResult = GitActionResult::Done { pull_request: None };

type PullRequest = GitActionResultDonePullRequest;

/// `remoteBranchLabel(work)`
fn remote_branch_label(work: &GitWorkDetail) -> Option<String> {
    push_destination(work)
        .map(|destination| format!("{}/{}", destination.label, destination.branch))
}

/// `needsPush(work)`
fn needs_push(work: &GitWorkDetail) -> bool {
    work.state.unpushed_commit_count > Number::from(0) || work.state.push_target.is_none()
}

/// The last line with something on it, which is what a user reads of git's output.
fn last_line(output: &str) -> String {
    let mut lines = output.rsplit('\n').map(js::trim);
    lines
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

fn task_id_of(resolved: &ResolvedGitTarget) -> Option<&str> {
    resolved.task.as_ref().map(|task| task.id.as_str())
}

impl GitActions {
    /// `readReadyWork(context, resolved)`
    async fn read_ready_work(
        &self,
        resolved: &ResolvedGitTarget,
    ) -> Result<GitWorkDetail, GitActionError> {
        let work = self
            .read_target_work(resolved)
            .await
            .map_err(|error| match error {
                GitError::RemoteUnavailable(error) => refused(error.to_string()),
                _ => refused("Git could not read this checkout"),
            })?;
        self.assert_target_ready(resolved, work.state.branch.as_deref())?;
        Ok(work)
    }

    /// `void linkPR(...)`: looks for the pull request while the user goes on.
    fn link_in_background(&self, resolved: &ResolvedGitTarget, task_id: &str, stage: &'static str) {
        let actions = self.clone();
        let options = LinkPrOptions {
            force: true,
            preserve_link_on_not_found: true,
            ..LinkPrOptions::for_task(
                Some(&resolved.project_id),
                task_id,
                PrLookupCaller::LinkPass,
            )
        };
        tokio::spawn(carry_project_log(async move {
            if let Err(error) = actions.parts().links.link_pr(options).await {
                actions.parts().reports.report_at(stage, &error.caught());
            }
        }));
    }

    /// Changes the head of a task's pull request that this checkout has.
    async fn record_fork_push(
        &self,
        resolved: &ResolvedGitTarget,
        task_id: &str,
    ) -> Result<(), GitActionError> {
        let head = self.git().read_worktree_head(&resolved.directory).await.sha;
        let links = &self.parts().links;
        let held = links.parts().locks.lock(task_id).await;
        links.open_board(&resolved.project_id, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            let fresh = tasks.get_by_id(task_id)?;
            let (Some(fresh), Some(head)) = (fresh, filled(head.as_deref())) else {
                return Ok(());
            };
            if fresh.pr_head_local_sha.as_deref() == Some(head) {
                return Ok(());
            }
            let patch = TaskUpdateInput {
                pr_head_local_sha: Some(Some(head.to_owned())),
                ..TaskUpdateInput::no_change(task_id)
            };
            tasks.update(patch).map(drop)
        })??;
        drop(held);
        self.link_in_background(resolved, task_id, "link_fork_push");
        Ok(())
    }

    /// `recordPush(context, resolved, work)`: remembers on the task where its work went.
    async fn record_push(
        &self,
        resolved: &ResolvedGitTarget,
        work: &GitWorkDetail,
    ) -> Result<(), GitActionError> {
        let (Some(destination), Some(task)) = (push_destination(work), &resolved.task) else {
            return Ok(());
        };
        let is_of_fork =
            task_pr_head(task).is_some_and(|head| filled(head.repository.as_deref()).is_some());
        if destination.by_url || is_of_fork {
            return self.record_fork_push(resolved, &task.id).await;
        }
        let links = &self.parts().links;
        let _held = links.parts().locks.lock(&task.id).await;
        let branch = destination.branch.as_str();
        links.open_board(&resolved.project_id, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            let Some(fresh) = tasks.get_by_id(&task.id)? else {
                return Ok(());
            };
            let lane =
                SwimlaneRepository::new(connection, &SystemStamps).get_by_id(&fresh.swimlane_id)?;
            let role = lane.and_then(|lane| lane.role);
            if role.is_some_and(|role| role == SwimlaneRole::Todo) {
                return Ok(());
            }
            let known = [
                fresh.branch_name.as_deref(),
                fresh.pushed_branch.as_deref(),
                Some(resolved.base_branch.as_str()),
                fresh.resolved_base_branch.as_deref(),
            ];
            if known.contains(&Some(branch)) {
                return Ok(());
            }
            let patch = TaskUpdateInput {
                pushed_branch: Some(Some(branch.to_owned())),
                ..TaskUpdateInput::no_change(&task.id)
            };
            tasks.update(patch).map(drop)
        })??;
        Ok(())
    }

    /// `push(context, resolved, work)`
    async fn push(
        &self,
        resolved: &ResolvedGitTarget,
        work: &GitWorkDetail,
    ) -> Result<StepOutcome, GitActionError> {
        let failure = self.push_commits(&resolved.directory, work).await?;
        if failure.is_none() {
            self.record_push(resolved, work).await?;
        }
        Ok(failure)
    }

    /// `deliverGitFailure(context, resolved, asked, failure)`: a failure an agent can fix goes to the agent of
    /// this checkout, or waits for the task's next one. The user reads the rest.
    fn deliver_git_failure(
        &self,
        agents: &AgentDelivery,
        resolved: &ResolvedGitTarget,
        asked: &AskedGitAction,
        failure: GitActionFailure,
    ) -> Result<GitActionResult, GitActionError> {
        let (step, output) = match failure {
            GitActionFailure::User { step, message } => {
                return Ok(GitActionResult::Failed { step, message });
            }
            GitActionFailure::Agent { step, output } => (step, output),
        };
        let message = build_git_failure_message(asked, step, &output, self.parts().longest_message);
        let failed = || GitActionResult::Failed {
            step,
            message: last_line(&output),
        };
        let sessions = &self.parts().sessions;
        let project_id = &resolved.project_id;
        let Some(task) = &resolved.task else {
            let GitActionTarget::Terminal { slot } = &resolved.target else {
                return Ok(failed());
            };
            let listed = sessions.list();
            let session = find_live_command_terminal_session(&listed, project_id, slot);
            let Some(session) = session.filter(|session| agents.sessions.is_writable(&session.id))
            else {
                return Ok(failed());
            };
            agents.submit_in_background(&self.parts().reports, &session.id, &message);
            return Ok(GitActionResult::SentToAgent);
        };
        let session = sessions.live_session_of_task(&task.id);
        if let Some(session_id) =
            session.filter(|session_id| agents.sessions.is_writable(session_id))
        {
            agents.paste_in_background(project_id, &task.id, &session_id, &message);
            return Ok(GitActionResult::SentToAgent);
        }
        Ok(if agents.hold(project_id, &task.id, &message)? {
            GitActionResult::Held
        } else {
            failed()
        })
    }

    /// `commitTarget(context, resolved, input)`
    ///
    /// # Errors
    /// When it refuses, or git or the board fails in a way nobody expects.
    pub async fn commit_target(
        &self,
        agents: &AgentDelivery,
        resolved: &ResolvedGitTarget,
        input: &GitCommitInput,
    ) -> Result<GitActionResult, GitActionError> {
        let message = js::trim(&input.message);
        if message.is_empty() {
            return Err(refused("The commit needs a message"));
        }
        let committing = async {
            let work = self.read_ready_work(resolved).await?;
            if work.state.conflicted_file_count > Number::from(0) {
                return Err(refused("Resolve the conflicts first"));
            }
            let asked = AskedGitAction::Commit {
                message: message.to_owned(),
                staged_only: work.state.staged_file_count > Number::from(0),
                push_after: input.push_after,
                push_to: remote_branch_label(&work),
            };
            let mut failure = self
                .commit_changes(&resolved.directory, &work, message)
                .await?;
            if failure.is_none() && input.push_after {
                failure = self.push(resolved, &work).await?;
            }
            match failure {
                Some(failure) => self.deliver_git_failure(agents, resolved, &asked, failure),
                None => Ok(DONE),
            }
        };
        self.with_directory_action(&resolved.directory, committing)
            .await
    }

    /// `pushTarget(context, resolved)`
    ///
    /// # Errors
    /// When it refuses, or git or the board fails in a way nobody expects.
    pub async fn push_target(
        &self,
        agents: &AgentDelivery,
        resolved: &ResolvedGitTarget,
    ) -> Result<GitActionResult, GitActionError> {
        let pushing = async {
            let work = self.read_ready_work(resolved).await?;
            let Some(failure) = self.push(resolved, &work).await? else {
                return Ok(DONE);
            };
            let asked = AskedGitAction::Push {
                push_to: remote_branch_label(&work),
            };
            self.deliver_git_failure(agents, resolved, &asked, failure)
        };
        self.with_directory_action(&resolved.directory, pushing)
            .await
    }

    /// `assertNoLiveAgent(context, directory)`
    fn assert_no_live_agent(&self, directory: &str) -> Result<(), GitActionError> {
        if self.parts().sessions.has_live_session_in(directory) {
            let message = "Cannot pull while an agent is running in this checkout. Stop it first.";
            return Err(refused(message));
        }
        Ok(())
    }

    /// The part of a pull that holds the task's lock.
    async fn pull_into(
        &self,
        resolved: &ResolvedGitTarget,
        task_id: &str,
    ) -> Result<(GitWorkDetail, String, StepOutcome), GitActionError> {
        let links = &self.parts().links;
        let _held = links.parts().locks.lock(task_id).await;
        let work = self.read_ready_work(resolved).await?;
        let head_sha = filled(work.pull_request_head_sha.as_deref()).map(str::to_owned);
        let Some(head_sha) = head_sha.filter(|_| work.state.pull_request_ahead) else {
            return Err(refused("The pull request has nothing new to pull"));
        };
        if work.state.uncommitted_file_count > Number::from(0) {
            return Err(refused("Commit or discard the changes first"));
        }
        self.assert_no_live_agent(&resolved.directory)?;
        let (actions, directory, detail) = (self.clone(), resolved.directory.clone(), work.clone());
        let pulling = move || async move {
            let before_merge = || actions.assert_no_live_agent(&directory);
            actions
                .pull_pull_request_head(&directory, &detail, before_merge)
                .await
        };
        let lock = GitLockOptions::labeled(format!("pull-pull-request:{}", short(task_id)));
        let worktrees = &self.parts().worktrees;
        let failure = worktrees
            .with_git_lock(&resolved.project_path, lock, pulling)
            .await?;
        if failure.is_none() {
            let full = self
                .git()
                .resolve_commit_in_checkout(&resolved.directory, &head_sha)
                .await;
            if let Some(full) = full.filter(|full| !full.is_empty()) {
                let patch = TaskUpdateInput {
                    pr_head_local_sha: Some(Some(full)),
                    ..TaskUpdateInput::no_change(task_id)
                };
                self.update_task_that_is_there(&resolved.project_id, &patch)?;
            }
        }
        Ok((work, head_sha, failure))
    }

    fn update_task_that_is_there(
        &self,
        project_id: &str,
        patch: &TaskUpdateInput,
    ) -> Result<(), PartError> {
        self.parts().links.open_board(project_id, |connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            if tasks.get_by_id(&patch.id)?.is_some() {
                tasks.update(patch.clone())?;
            }
            Ok(())
        })?
    }

    /// `pullPullRequestForTarget(context, resolved)`
    ///
    /// # Errors
    /// When it refuses, or git or the board fails in a way nobody expects.
    pub async fn pull_pull_request_for_target(
        &self,
        agents: &AgentDelivery,
        resolved: &ResolvedGitTarget,
    ) -> Result<GitActionResult, GitActionError> {
        let no_task = || refused("Only a task has a pull request to pull from");
        let task_id = task_id_of(resolved).ok_or_else(no_task)?;
        let pulling = async {
            let (work, head_sha, failure) = self.pull_into(resolved, task_id).await?;
            let Some(failure) = failure else {
                return Ok(DONE);
            };
            let asked = AskedGitAction::Pull {
                pull_from: remote_branch_label(&work),
                head_sha,
            };
            self.deliver_git_failure(agents, resolved, &asked, failure)
        };
        self.with_directory_action(&resolved.directory, pulling)
            .await
    }

    /// `openPullRequestOf(directory, head, baseBranch)`
    async fn open_pull_request_of(
        &self,
        directory: &str,
        head: &str,
        base_branch: &str,
    ) -> Result<Option<PullRequest>, GitActionError> {
        let registry = &self.parts().links.parts().registry;
        let options = PrResolveOptions::default();
        let found = registry
            .resolve_pr_for_branch(directory, head, Some(base_branch), options)
            .await;
        match found {
            Ok(found) => Ok(found
                .filter(|found| matches!(found.state, PRState::Open | PRState::Draft))
                .map(|found| PullRequest {
                    number: found.number,
                    url: found.url,
                })),
            Err(error) if error.is_unavailable() || error.is_transient() => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// `linkCreated(context, resolved, pullRequest)`
    async fn link_created(
        &self,
        resolved: &ResolvedGitTarget,
        pull_request: &PullRequest,
    ) -> Result<(), GitActionError> {
        let Some(task_id) = task_id_of(resolved) else {
            return Ok(());
        };
        let held = self.parts().links.parts().locks.lock(task_id).await;
        let patch = TaskUpdateInput {
            pr_url: Some(Some(pull_request.url.clone())),
            pr_number: Some(Some(pull_request.number)),
            pr_state: Some(None),
            pr_merge_readiness: Some(None),
            pr_head_sha: Some(None),
            pr_head_branch: Some(None),
            pr_head_repository: Some(None),
            pr_maintainer_can_push: Some(None),
            pr_head_local_sha: Some(None),
            ..TaskUpdateInput::no_change(task_id)
        };
        self.update_task_that_is_there(&resolved.project_id, &patch)?;
        drop(held);
        self.link_in_background(resolved, task_id, "link_created_pr");
        Ok(())
    }

    /// `createPullRequestForTarget(context, resolved, input)`: pushes what is not there yet, and links the task.
    ///
    /// # Errors
    /// When it refuses, or git, the platform or the board fails in a way nobody expects.
    pub async fn create_pull_request_for_target(
        &self,
        agents: &AgentDelivery,
        resolved: &ResolvedGitTarget,
        input: &GitCreatePullRequestInput,
    ) -> Result<GitActionResult, GitActionError> {
        let title = js::trim(&input.title);
        if title.is_empty() {
            return Err(refused("The pull request needs a title"));
        }
        if input.base_branch.is_empty() || is_option_shaped_ref(&input.base_branch) {
            return Err(refused("Choose a branch to merge into"));
        }
        if self
            .git()
            .remote_git_runner_for(&resolved.directory)
            .is_some()
        {
            return Err(refused("Not available for a project on a host yet"));
        }
        let request = GitCreatePullRequestInput {
            title: title.to_owned(),
            ..input.clone()
        };
        let creating = self.create_pull_request(agents, resolved, request);
        self.with_directory_action(&resolved.directory, creating)
            .await
    }

    async fn create_pull_request(
        &self,
        agents: &AgentDelivery,
        resolved: &ResolvedGitTarget,
        request: GitCreatePullRequestInput,
    ) -> Result<GitActionResult, GitActionError> {
        let step = GitActionStep::CreatePullRequest;
        let directory = &resolved.directory;
        let work = self.read_ready_work(resolved).await?;
        let destination = push_destination(&work);
        let head = destination
            .ok_or_else(|| refused("This repository has no remote"))?
            .branch;
        let base = request.base_branch.clone();
        if head == base {
            return Err(refused("The branch is the one it would merge into"));
        }
        if !work.state.can_create_pull_request {
            let message = "No pull request can be created on the remote this branch pushes to";
            return Err(refused(message));
        }
        if let Some(blocked) = &work.state.create_pull_request_blocked {
            return Err(refused(create_pull_request_blocked_text(blocked)));
        }
        let input = PrCreateInput {
            head: head.clone(),
            base: base.clone(),
            title: request.title.clone(),
            body: request.body.clone(),
            draft: request.draft,
        };
        let asked = AskedGitAction::CreatePullRequest {
            pull_request: request,
            head: head.clone(),
        };
        if needs_push(&work)
            && let Some(failure) = self.push(resolved, &work).await?
        {
            return self.deliver_git_failure(agents, resolved, &asked, failure);
        }
        let pull_request = match self.open_pull_request_of(directory, &head, &base).await? {
            Some(open) => open,
            None => match self.create_on_host(directory, &input).await? {
                Ok(created) => created,
                Err(PrError::CreateRefused { output }) => {
                    let output = js_text::tail(&output, FAILURE_OUTPUT_MAX_CHARS);
                    let failure = GitActionFailure::Agent { step, output };
                    return self.deliver_git_failure(agents, resolved, &asked, failure);
                }
                Err(error) if error.is_unavailable() || error.is_transient() => {
                    let message = error.to_string();
                    let message = message.split('\n').next().unwrap_or_default().to_owned();
                    return Ok(GitActionResult::Failed { step, message });
                }
                Err(error) => return Err(error.into()),
            },
        };
        self.link_created(resolved, &pull_request).await?;
        Ok(GitActionResult::Done {
            pull_request: Some(pull_request),
        })
    }

    /// Opens the pull request. After a failure it looks whether one is there all the same.
    async fn create_on_host(
        &self,
        directory: &str,
        input: &PrCreateInput,
    ) -> Result<Result<PullRequest, PrError>, GitActionError> {
        let registry = &self.parts().links.parts().registry;
        let error = match registry.create_pull_request(directory, input).await {
            Ok(created) => {
                return Ok(Ok(PullRequest {
                    number: created.number,
                    url: created.url,
                }));
            }
            Err(error) => error,
        };
        let open = self
            .open_pull_request_of(directory, &input.head, &input.base)
            .await?;
        Ok(open.ok_or(error))
    }
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::TaskUpdateInput;
    use serde_json::json;

    use crate::test_support::board::{self, BoardWorld};
    use crate::test_support::{Answer, ScriptedGit};

    /// A push or a pull ran by then, so a task that is gone must not turn it into a failure.
    #[tokio::test]
    async fn a_task_that_was_deleted_meanwhile_does_not_fail_what_was_done() {
        let world = BoardWorld::open(&json!({ "tasks": [{ "id": "t", "branch_name": "work" }] }));
        // A commit and its branch, so that only the task is missing.
        let git = ScriptedGit::local(|_| Answer::printed("c0ffee\nwork\n")).git;
        let actions = board::actions_of(&world, git);
        let target = serde_json::from_value(json!({ "kind": "task", "taskId": "t" })).unwrap();
        let resolved = actions.resolve_git_target(target, None).unwrap();

        let patch = TaskUpdateInput {
            pr_head_local_sha: Some(Some("abc".to_owned())),
            ..TaskUpdateInput::no_change("gone")
        };
        actions.update_task_that_is_there("p", &patch).unwrap();
        actions.record_fork_push(&resolved, "gone").await.unwrap();
    }
}
