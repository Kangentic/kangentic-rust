//! The issues that tasks link to: what [`IssueHost`] asks, from the parts of the core.

use std::sync::Arc;

use kangentic_ipc_handlers::issue_links::IssueHost;

use crate::desk::Desk;
use crate::git::GitSide;
use crate::outside::LogUntilQuit;
use crate::transition_engine::board::BoardSide;

/// The boards, the sign-ins and the remotes for whoever links an issue.
pub fn issue_host(desk: &Desk, git: &GitSide, board: &BoardSide) -> IssueHost {
    IssueHost {
        boards: Arc::clone(&board.boards),
        gitlab: git.clients.gitlab.clone(),
        worktrees: git.worktrees.clone(),
        reports: Arc::new(LogUntilQuit(Arc::clone(&desk.quitting))),
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_launch::issue_links::{IssueLinkHost as _, IssueLinkStage, IssueRemote};
    use kangentic_boards_registry::board_registry::BoardRegistry;
    use kangentic_boards_shared::error::BoardError;

    use super::*;
    use crate::agent::starting::Starting;
    use crate::artifacts::design_app::gone::gone;
    use crate::log::tests::logged;
    use crate::tests::git_messages::git;

    /// Only the first remote says where the links of a project go.
    // runs-here: the only process is git, in a temp folder
    #[tokio::test]
    async fn the_first_remote_says_on_which_site_the_issues_are() {
        let gone = gone().await;
        let starting = Starting::new(&gone.guard, gone.folder.path()).unwrap();
        let makes = async { GitSide::new(&gone.desk, &gone.shared, &starting).unwrap() };
        let of_git = tokio::task::LocalSet::new().run_until(makes).await;
        let host = IssueHost {
            boards: Arc::new(BoardRegistry::new(Box::new(|_| {}))),
            gitlab: of_git.clients.gitlab,
            worktrees: of_git.worktrees,
            reports: Arc::new(LogUntilQuit(Arc::clone(&gone.desk.quitting))),
        };
        let site = |remote| match remote {
            Some(IssueRemote::Github { host, owner, repo }) => [host, owner, repo].join(" "),
            Some(IssueRemote::AzureDevops {
                organization,
                project,
            }) => organization + " " + &project,
            None => "no site".to_owned(),
        };
        let cases = [
            ("https://github.com/o/r.git", "github.com o r"),
            ("git@github.example.com:o/r.git", "github.example.com o r"),
            ("https://dev.azure.com/org/project/_git/r", "org project"),
            ("git@ssh.dev.azure.com:v3/org/project/r", "org project"),
            ("https://gl.test/o/r https://github.com/o/r", "no site"),
            ("", "no site"),
            ("no repository", "no site"),
        ];
        for (number, (urls, expected)) in cases.into_iter().enumerate() {
            let project = gone.guard.test_projects_dir().join(format!("p{number}"));
            std::fs::create_dir_all(&project).unwrap();
            if urls != "no repository" {
                git(&project, &["init", "-q"]);
                for (name, url) in ["a", "b"].iter().zip(urls.split_whitespace()) {
                    git(&project, &["remote", "add", name, url]);
                }
            }
            let remote = host.primary_remote(&project.to_string_lossy()).await;
            assert_eq!(site(remote), expected, "{urls:?}");
        }

        let failure = BoardError::CliUnavailable {
            name: "BrokenError",
            message: "the sign-ins broke".to_owned(),
        };
        let line = logged(|| host.report(IssueLinkStage::ServersWarm, failure));
        let words = "[report] Handled issue_link failure: BrokenError";
        assert!(line.starts_with(words), "{line}");
        assert!(line.contains("servers_warm"), "{line}");
    }
}
