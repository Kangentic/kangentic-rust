//! `branch-summary.ts`: the line over a task's changes, with its branch, how far it is ahead and behind, and
//! its last commit.

use std::sync::Arc;

use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use kangentic_shared_types::{GitBranchSummaryInput, GitBranchSummaryResult, GitLastCommit};

use crate::error::GitError;
use crate::git::Git;
use crate::history::branch_adds_nothing::ReadGit;
use crate::process::git_client::GitClient;

/// What git printed, or `None` when it refused. An error only when another computer cannot be reached.
pub(crate) fn unless_unavailable<T>(result: Result<T, GitError>) -> Result<Option<T>, GitError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error @ GitError::RemoteUnavailable(_)) => Err(error),
        Err(_) => Ok(None),
    }
}

/// `Number.parseInt(text, 10) || 0`
fn count(text: Option<&str>) -> Number {
    Number::new(text.and_then(js::parse_int).unwrap_or(0.0))
}

fn last_commit(log: &str) -> Option<GitLastCommit> {
    let mut fields = js::trim(log).split('\u{1F}');
    let hash = fields.next().filter(|hash| !hash.is_empty())?;
    let mut field = || fields.next().unwrap_or_default().to_owned();
    Some(GitLastCommit {
        hash: hash.to_owned(),
        subject: field(),
        timestamp: field(),
    })
}

impl Git {
    /// `getBranchSummary(input)`. Fails only when another computer cannot be reached.
    pub async fn get_branch_summary(
        &self,
        input: &GitBranchSummaryInput,
    ) -> Result<GitBranchSummaryResult, GitError> {
        let folder = input.worktree_path.as_ref().unwrap_or(&input.project_path);
        let mut summary = GitBranchSummaryResult {
            current_branch: None,
            ahead: Number::ZERO,
            behind: Number::ZERO,
            adds_nothing: false,
            last_commit: None,
        };
        let Ok(client) = self.git_at(folder).await else {
            return Ok(summary);
        };
        summary.current_branch = self.read_worktree_head_or_unavailable(folder).await?.branch;
        for base_ref in [
            format!("origin/{}", input.base_branch),
            input.base_branch.clone(),
        ] {
            let range = format!("{base_ref}...HEAD");
            let args = ["rev-list", "--left-right", "--count", &range];
            if let Some(output) = unless_unavailable(client.raw(&args).await)? {
                let mut counts = js::trim(&output)
                    .split(js::is_space)
                    .filter(|part| !part.is_empty());
                summary.behind = count(counts.next());
                summary.ahead = count(counts.next());
                break;
            }
        }
        let log = client.raw(&["log", "-1", "--format=%h%x1f%s%x1f%cI"]).await;
        summary.last_commit = unless_unavailable(log)?.and_then(|log| last_commit(&log));
        if summary.ahead.get() > 0.0 {
            summary.adds_nothing = self
                .branch_adds_nothing(reader_of(client), &input.base_branch, "HEAD")
                .await?;
        }
        Ok(summary)
    }
}

fn reader_of(client: GitClient) -> ReadGit {
    Arc::new(move |args| {
        let client = client.clone();
        Box::pin(async move { unless_unavailable(client.raw(&args).await) })
    })
}

/// The cases of `tests/unit/branch-summary.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::remote_git::{RemoteGitResult, RemoteGitUnavailableError};
    use crate::test_support::{FakeRemote, Repository, fake_git, printed, real_git};
    use kangentic_agent_common::utility_process::off_main_exec::ExecError;

    fn input(folder: &str) -> GitBranchSummaryInput {
        GitBranchSummaryInput {
            worktree_path: Some(folder.to_owned()),
            project_path: "/no/such/project".to_owned(),
            base_branch: "main".to_owned(),
            refresh_remote: None,
        }
    }

    const EMPTY: GitBranchSummaryResult = GitBranchSummaryResult {
        current_branch: None,
        ahead: Number::ZERO,
        behind: Number::ZERO,
        adds_nothing: false,
        last_commit: None,
    };

    #[tokio::test]
    async fn puts_the_parts_together() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        let commit = |hash: &str, subject: &str, timestamp: &str| {
            Some(GitLastCommit {
                hash: hash.to_owned(),
                subject: subject.to_owned(),
                timestamp: timestamp.to_owned(),
            })
        };
        // What rev-list prints for origin and for the branch here, what log prints, and what comes out.
        for (counts, log, behind, last_commit) in [
            (
                vec![Some("4\t0\n")],
                Some("a1b2\u{1F}fix:\ttabs  and   spaces\u{1F}2026-06-15T14:22:07+05:30\n"),
                4,
                commit(
                    "a1b2",
                    "fix:\ttabs  and   spaces",
                    "2026-06-15T14:22:07+05:30",
                ),
            ),
            (
                vec![None, Some("2 0\n")],
                Some("a1b2\n"),
                2,
                commit("a1b2", "", ""),
            ),
            (vec![None, None], Some(""), 0, None),
            (vec![Some("x")], None, 0, None),
        ] {
            let fake = fake_git();
            let refused = || Err(ExecError::Other("fatal: unknown revision".to_owned()));
            let heads = [Some("abc123\nfeat/x\n")];
            for answer in heads.iter().chain(&counts).chain([&log]) {
                fake.answer(answer.map_or_else(refused, printed));
            }
            let summary = fake.git.get_branch_summary(&input(folder)).await.unwrap();
            assert_eq!(
                summary,
                GitBranchSummaryResult {
                    current_branch: Some("feat/x".to_owned()),
                    behind: Number::from(behind),
                    last_commit,
                    ..EMPTY
                }
            );
            let mut lines = vec!["git rev-list --left-right --count origin/main...HEAD"];
            lines.extend(
                (counts.len() > 1).then_some("git rev-list --left-right --count main...HEAD"),
            );
            lines.push("git log -1 --format=%h%x1f%s%x1f%cI");
            assert_eq!(fake.lines()[1..], lines);
        }
        let missing = fake_git().git.get_branch_summary(&input("/no/such")).await;
        assert_eq!(missing.unwrap(), EMPTY);
    }

    #[tokio::test]
    async fn fails_when_the_other_computer_is_out_of_reach() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        let answers = ["abc123\nmain", "0\t2", "", "", "", ""];
        for reached in 0..4 {
            let fake = fake_git();
            let remote = FakeRemote::answering_for(&fake.git, "");
            for answer in &answers[..reached] {
                remote.answer(RemoteGitResult {
                    stdout: answer.as_bytes().to_vec(),
                    ..RemoteGitResult::default()
                });
            }
            remote.fail(RemoteGitUnavailableError::new("The link is down.", None).into());
            let result = fake.git.get_branch_summary(&input(folder)).await;
            assert!(
                matches!(result, Err(GitError::RemoteUnavailable(_))),
                "after {reached}: {result:?}"
            );
        }
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn sees_a_branch_whose_work_is_in_its_base() {
        let repository = Repository::new();
        repository.commit_file("base");
        repository.git(&["checkout", "-q", "-b", "task"]);
        repository.commit_file("one");
        let git = real_git();
        let summary = git
            .get_branch_summary(&input(&repository.path()))
            .await
            .unwrap();
        assert_eq!(
            (summary.ahead, summary.behind, summary.adds_nothing),
            (1.into(), 0.into(), false)
        );
        assert_eq!(summary.last_commit.unwrap().subject, "one");
        repository.git(&["checkout", "-q", "main"]);
        repository.git(&["merge", "-q", "--squash", "task"]);
        repository.commit("squashed");
        repository.commit_file("more");
        repository.git(&["checkout", "-q", "task"]);
        let summary = git
            .get_branch_summary(&input(&repository.path()))
            .await
            .unwrap();
        assert_eq!(
            (summary.ahead, summary.behind, summary.adds_nothing),
            (1.into(), 2.into(), true)
        );
    }
}
