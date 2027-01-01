//! `git-actions.ts`: what the commit panel and the Changes view ask for.

use std::fmt;
use std::rc::Rc;

use async_trait::async_trait;
use kangentic_pr::agent_delivery::AgentDelivery;
use kangentic_pr::git_actions::action_target::{GitActionError, GitActions, ResolvedGitTarget};
use kangentic_pr::git_actions::draft_text::DraftWriter;
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_types::{
    GitActionResult, GitActionTarget, GitCommitInput, GitCreatePullRequestInput,
    GitDiscardFileInput, GitDraftInput, GitDraftResult, GitFileSnapshot, GitStageFilesInput,
};

use crate::app::{SenderPage, TaskBoardChange, TaskWriteAnnouncer};

type Answer<T> = Result<T, GitActionError>;

/// `src/main/git-actions/`
#[async_trait(?Send)]
pub trait TargetActions {
    /// `resolveGitTarget`
    ///
    /// # Errors
    /// A refusal when there is no such checkout.
    fn resolve(
        &self,
        target: GitActionTarget,
        project_id: Option<&str>,
    ) -> Answer<ResolvedGitTarget>;

    async fn commit(
        &self,
        target: &ResolvedGitTarget,
        input: &GitCommitInput,
    ) -> Answer<GitActionResult>;

    async fn push(&self, target: &ResolvedGitTarget) -> Answer<GitActionResult>;

    async fn pull_pull_request(&self, target: &ResolvedGitTarget) -> Answer<GitActionResult>;

    async fn create_pull_request(
        &self,
        target: &ResolvedGitTarget,
        input: &GitCreatePullRequestInput,
    ) -> Answer<GitActionResult>;

    async fn stage(&self, target: &ResolvedGitTarget, input: &GitStageFilesInput) -> Answer<()>;

    async fn snapshot(&self, target: &ResolvedGitTarget, file: &str) -> Answer<GitFileSnapshot>;

    async fn discard(&self, target: &ResolvedGitTarget, input: &GitDiscardFileInput) -> Answer<()>;

    async fn draft(
        &self,
        target: &ResolvedGitTarget,
        input: &GitDraftInput,
    ) -> Answer<GitDraftResult>;
}

/// The real [`TargetActions`].
#[derive(Clone)]
pub struct AppTargetActions {
    pub actions: GitActions,
    pub agents: AgentDelivery,
    pub drafts: Rc<DraftWriter>,
}

#[async_trait(?Send)]
impl TargetActions for AppTargetActions {
    fn resolve(
        &self,
        target: GitActionTarget,
        project_id: Option<&str>,
    ) -> Answer<ResolvedGitTarget> {
        self.actions.resolve_git_target(target, project_id)
    }

    async fn commit(
        &self,
        target: &ResolvedGitTarget,
        input: &GitCommitInput,
    ) -> Answer<GitActionResult> {
        self.actions
            .commit_target(&self.agents, target, input)
            .await
    }

    async fn push(&self, target: &ResolvedGitTarget) -> Answer<GitActionResult> {
        self.actions.push_target(&self.agents, target).await
    }

    async fn pull_pull_request(&self, target: &ResolvedGitTarget) -> Answer<GitActionResult> {
        self.actions
            .pull_pull_request_for_target(&self.agents, target)
            .await
    }

    async fn create_pull_request(
        &self,
        target: &ResolvedGitTarget,
        input: &GitCreatePullRequestInput,
    ) -> Answer<GitActionResult> {
        self.actions
            .create_pull_request_for_target(&self.agents, target, input)
            .await
    }

    async fn stage(&self, target: &ResolvedGitTarget, input: &GitStageFilesInput) -> Answer<()> {
        self.actions.stage_files_in_target(target, input).await
    }

    async fn snapshot(&self, target: &ResolvedGitTarget, file: &str) -> Answer<GitFileSnapshot> {
        self.actions.snapshot_file_in_target(target, file).await
    }

    async fn discard(&self, target: &ResolvedGitTarget, input: &GitDiscardFileInput) -> Answer<()> {
        self.actions.discard_file_in_target(target, input).await
    }

    async fn draft(
        &self,
        target: &ResolvedGitTarget,
        input: &GitDraftInput,
    ) -> Answer<GitDraftResult> {
        self.drafts.draft_git_text(target, input).await
    }
}

impl fmt::Debug for AppTargetActions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppTargetActions")
            .finish_non_exhaustive()
    }
}

/// `registerGitActionHandlers`: a method for each message.
#[derive(Clone)]
pub struct GitActionMessages {
    pub actions: Rc<dyn TargetActions>,
    pub announcer: TaskWriteAnnouncer,
}

impl GitActionMessages {
    /// Does something that may write to the task, and then says so, also when it failed.
    async fn announced(
        &self,
        sender: SenderPage,
        target: GitActionTarget,
        project_id: Option<&str>,
        action: impl AsyncFnOnce(&ResolvedGitTarget) -> Answer<GitActionResult>,
    ) -> Answer<GitActionResult> {
        let written = match &target {
            GitActionTarget::Task { task_id } => vec![task_id.clone()],
            GitActionTarget::Terminal { .. } => Vec::new(),
        };
        let resolved = self.actions.resolve(target, project_id)?;
        let result = action(&resolved).await;
        let change = TaskBoardChange {
            change: BoardChange::TaskUpdated,
            ids: written,
        };
        self.announcer
            .task_write(Some(sender), Some(&resolved.project_id), Some(&change));
        result
    }

    /// `GIT_COMMIT`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn commit(
        &self,
        sender: SenderPage,
        target: GitActionTarget,
        input: &GitCommitInput,
        project_id: Option<&str>,
    ) -> Answer<GitActionResult> {
        let commit =
            async |resolved: &ResolvedGitTarget| self.actions.commit(resolved, input).await;
        self.announced(sender, target, project_id, commit).await
    }

    /// `GIT_PUSH`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn push(
        &self,
        sender: SenderPage,
        target: GitActionTarget,
        project_id: Option<&str>,
    ) -> Answer<GitActionResult> {
        let push = async |resolved: &ResolvedGitTarget| self.actions.push(resolved).await;
        self.announced(sender, target, project_id, push).await
    }

    /// `GIT_PULL_PULL_REQUEST`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn pull_pull_request(
        &self,
        sender: SenderPage,
        target: GitActionTarget,
        project_id: Option<&str>,
    ) -> Answer<GitActionResult> {
        let pull =
            async |resolved: &ResolvedGitTarget| self.actions.pull_pull_request(resolved).await;
        self.announced(sender, target, project_id, pull).await
    }

    /// `GIT_CREATE_PULL_REQUEST`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn create_pull_request(
        &self,
        sender: SenderPage,
        target: GitActionTarget,
        input: &GitCreatePullRequestInput,
        project_id: Option<&str>,
    ) -> Answer<GitActionResult> {
        let create = async |resolved: &ResolvedGitTarget| {
            self.actions.create_pull_request(resolved, input).await
        };
        self.announced(sender, target, project_id, create).await
    }

    /// `GIT_STAGE_FILES`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn stage_files(
        &self,
        target: GitActionTarget,
        input: &GitStageFilesInput,
        project_id: Option<&str>,
    ) -> Answer<()> {
        let resolved = self.actions.resolve(target, project_id)?;
        self.actions.stage(&resolved, input).await
    }

    /// `GIT_FILE_SNAPSHOT`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn file_snapshot(
        &self,
        target: GitActionTarget,
        file: &str,
        project_id: Option<&str>,
    ) -> Answer<GitFileSnapshot> {
        let resolved = self.actions.resolve(target, project_id)?;
        self.actions.snapshot(&resolved, file).await
    }

    /// `GIT_DISCARD_FILE`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn discard_file(
        &self,
        target: GitActionTarget,
        input: &GitDiscardFileInput,
        project_id: Option<&str>,
    ) -> Answer<()> {
        let resolved = self.actions.resolve(target, project_id)?;
        self.actions.discard(&resolved, input).await
    }

    /// `GIT_DRAFT_TEXT`
    ///
    /// # Errors
    /// A refusal in words for the user, or what broke.
    pub async fn draft_text(
        &self,
        target: GitActionTarget,
        input: &GitDraftInput,
        project_id: Option<&str>,
    ) -> Answer<GitDraftResult> {
        let resolved = self.actions.resolve(target, project_id)?;
        self.actions.draft(&resolved, input).await
    }
}

impl fmt::Debug for GitActionMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GitActionMessages")
            .finish_non_exhaustive()
    }
}
