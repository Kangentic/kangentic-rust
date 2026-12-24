//! Where the recap of a conversation that is gone comes from: the app's own summary and copy of it, and the
//! task's branch.

use std::convert::Infallible;
use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use kangentic_agent_launch::prompt::{ExpiredConversationRecapSources, RecapGitState};
use kangentic_git_core::{Git, GitError};
use kangentic_shared_domain::js;

const ARCHIVE_WAIT: Duration = Duration::from_millis(1_500);
const GIT_WAIT: Duration = Duration::from_secs(3);
const MAX_COMMITS: usize = 20;
const MAX_CHANGES: usize = 30;

/// The worker that keeps a copy of the conversations (`retrievalClient`).
pub trait ConversationArchive: Send + Sync {
    type Failure: Display + Send;

    /// `summary.forTask`
    fn task_summary(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> impl Future<Output = Result<Option<String>, Self::Failure>> + Send;

    /// `transcript.recapTail`
    fn conversation_tail(
        &self,
        project_id: &str,
        agent_session_id: &str,
        max_chars: usize,
    ) -> impl Future<Output = Result<Option<String>, Self::Failure>> + Send;
}

/// Runs git in a folder, and gives what it wrote.
pub trait GitRuns: Send + Sync {
    type Failure: Display + Send;

    fn run(&self, folder: &str, args: &[&str]) -> impl Future<Output = Result<String, Self::Failure>> + Send;
}

impl GitRuns for Git {
    type Failure = GitError;

    async fn run(&self, folder: &str, args: &[&str]) -> Result<String, GitError> {
        self.run_git_command(folder, args).await
    }
}

/// The sources for one recap. Each read has a wait of its own, and one that fails or takes too long has nothing
/// to say. The original lets such a read run on, and here it is dropped: it changes nothing.
pub struct ExpiredRecapSources<Archive, Runs> {
    archive: Archive,
    git: Runs,
    project_id: String,
    /// The archive did not answer in time, so it is not asked again.
    archive_is_slow: AtomicBool,
}

impl<Archive: ConversationArchive, Runs: GitRuns> ExpiredRecapSources<Archive, Runs> {
    pub fn new(archive: Archive, git: Runs, project_id: String) -> Self {
        Self {
            archive,
            git,
            project_id,
            archive_is_slow: AtomicBool::new(false),
        }
    }

    async fn ask_archive(
        &self,
        read: impl Future<Output = Result<Option<String>, Archive::Failure>>,
    ) -> Option<String> {
        if self.archive_is_slow.load(Ordering::Relaxed) {
            return None;
        }
        let Ok(answer) = tokio::time::timeout(ARCHIVE_WAIT, read).await else {
            self.archive_is_slow.store(true, Ordering::Relaxed);
            return None;
        };
        answer.unwrap_or_else(|error| {
            tracing::warn!("[expired-recap] A recap read failed: {error}");
            None
        })
    }

    /// `None` when the folder is no checkout.
    async fn git_state(&self, cwd: &str, base_branch: &str) -> Option<RecapGitState> {
        let head = self
            .git
            .run(cwd, &["rev-parse", "--abbrev-ref", "HEAD"])
            .await
            .ok()?;
        let branch = Some(js::trim(&head).to_owned()).filter(|branch| !branch.is_empty());
        let mut commits = Vec::new();
        for base in [&format!("origin/{base_branch}"), base_branch] {
            if let Some(found) = self.commits_past(cwd, base).await {
                commits = found;
                break;
            }
        }
        let status = ["--no-optional-locks", "status", "--short"];
        let status = self.git.run(cwd, &status).await.unwrap_or_default();
        let mut changes = split_lines(&status);
        changes.truncate(MAX_CHANGES);
        Some(RecapGitState {
            branch,
            commits,
            changes,
        })
    }

    /// `None` when there is no such base, or git fails.
    async fn commits_past(&self, cwd: &str, base: &str) -> Option<Vec<String>> {
        let verify = ["rev-parse", "--verify", "--quiet", base];
        let verified = self.git.run(cwd, &verify).await.ok()?;
        if js::trim(&verified).is_empty() {
            return None;
        }
        let (most, range) = (format!("-n{MAX_COMMITS}"), format!("{base}..HEAD"));
        let log = ["log", "--oneline", "--no-decorate", &most, &range];
        let log = self.git.run(cwd, &log).await.ok()?;
        Some(split_lines(&log))
    }
}

fn split_lines(output: &str) -> Vec<String> {
    let lines = output.split('\n').map(js::trim_end);
    lines.filter(|line| !line.is_empty()).map(str::to_owned).collect()
}

impl<Archive: ConversationArchive, Runs: GitRuns> ExpiredConversationRecapSources
    for ExpiredRecapSources<Archive, Runs>
{
    type Failure = Infallible;

    async fn read_task_summary(&self, task_id: &str) -> Result<Option<String>, Infallible> {
        let read = self.archive.task_summary(&self.project_id, task_id);
        Ok(self.ask_archive(read).await)
    }

    async fn read_conversation_tail(
        &self,
        agent_session_id: &str,
        max_chars: usize,
    ) -> Result<Option<String>, Infallible> {
        let read = self
            .archive
            .conversation_tail(&self.project_id, agent_session_id, max_chars);
        Ok(self.ask_archive(read).await)
    }

    async fn read_git_state(
        &self,
        cwd: &str,
        base_branch: &str,
    ) -> Result<Option<RecapGitState>, Infallible> {
        let read = self.git_state(cwd, base_branch);
        Ok(tokio::time::timeout(GIT_WAIT, read).await.unwrap_or(None))
    }
}
