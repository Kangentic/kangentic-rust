//! The issues that tasks link to: where a project's repository is, and what the trackers say of an issue.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use kangentic_agent_launch::issue_links::{
    IssueLinkHost, IssueLinkStage, IssueLinkTitles, IssueRemote, IssueTitleRefresher,
};
use kangentic_analytics::analytics::handled_report::{ChokepointDetails, ChokepointReporter};
use kangentic_boards_gitlab::GitLabAccounts;
use kangentic_boards_registry::board_registry::BoardRegistry;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::adapter::IssueLookupResult;
use kangentic_config::databases::Databases;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{IssueLinkRepository, RepositoryError};
use kangentic_git_worktrees::Worktrees;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_task_handlers::projects::IssueTitles;
use kangentic_pr::adapters::azure_devops::remote::AzureRemote;
use kangentic_pr::adapters::github::remote::GitHubRemote;
use kangentic_shared_domain::issue_links::ParsedIssueLink;
use kangentic_shared_types::ExternalSource;
use kangentic_startup::quit::ShutdownFlag;

use crate::desk::Desk;
use crate::git::GitSide;
use crate::outside::LogUntilQuit;
use crate::transition_engine::board::BoardSide;

/// `issueLinkReporter`: one for all who link an issue, because each failure is told once a run.
static REPORTER: OnceLock<ChokepointReporter> = OnceLock::new();

/// The boards, the sign-ins and the remotes, for whoever links an issue.
#[derive(Clone)]
pub struct IssueHost {
    pub boards: Arc<BoardRegistry>,
    pub gitlab: GitLabAccounts,
    pub worktrees: Worktrees,
    quitting: Arc<ShutdownFlag>,
}

impl IssueHost {
    pub fn new(desk: &Desk, git: &GitSide, board: &BoardSide) -> Self {
        Self {
            boards: Arc::clone(&board.boards),
            gitlab: git.clients.gitlab.clone(),
            worktrees: git.worktrees.clone(),
            quitting: Arc::clone(&desk.quitting),
        }
    }
}

impl IssueLinkHost for IssueHost {
    type Failure = BoardError;

    fn connected_gitlab_sites(&self) -> Vec<String> {
        self.gitlab.connected_sites().into_iter().collect()
    }

    async fn warm_gitlab_sign_ins(&self) -> Result<(), BoardError> {
        self.gitlab.warm().await;
        Ok(())
    }

    async fn primary_remote(&self, project_path: &str) -> Option<IssueRemote> {
        let urls = self.worktrees.read_remote_urls(project_path).await?;
        let first = urls.first()?;
        if let Some(GitHubRemote { host, owner, repo }) = GitHubRemote::parse(first) {
            return Some(IssueRemote::Github { host, owner, repo });
        }
        let AzureRemote { org, project, .. } = AzureRemote::parse(first)?;
        Some(IssueRemote::AzureDevops {
            organization: org,
            project,
        })
    }

    async fn get_issue(
        &self,
        source: ExternalSource,
        link: &ParsedIssueLink,
    ) -> Option<Result<IssueLookupResult, BoardError>> {
        Some(self.boards.get(source)?.get_issue(link)?.await)
    }

    fn report(&self, stage: IssueLinkStage, failure: BoardError) {
        let reporter = REPORTER.get_or_init(|| {
            let log = Arc::new(LogUntilQuit(Arc::clone(&self.quitting)));
            ChokepointReporter::new("issue_link", log)
        });
        report_to(reporter, stage, &failure);
    }
}

fn report_to(reporter: &ChokepointReporter, stage: IssueLinkStage, failure: &BoardError) {
    let mut details = ChokepointDetails::default();
    let mut tag = |name: &str, value: &str| details.tags.insert(name.to_owned(), value.to_owned());
    match stage {
        IssueLinkStage::ServersWarm => tag("stage", "servers_warm"),
        IssueLinkStage::Lookup(tracker) => {
            tag("stage", "lookup");
            tag("tracker", tracker.as_str())
        }
    };
    reporter.report(&caught(failure), details);
}

/// The issue links of one project.
struct TitlesOf {
    databases: Arc<Databases>,
    project_id: String,
}

impl TitlesOf {
    /// `None` when the project's database is closed by then.
    async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&IssueLinkRepository<'_>) -> Result<T, RepositoryError> + Send + 'static,
    ) -> Result<Option<T>, TitlesError> {
        let (databases, project_id) = (Arc::clone(&self.databases), self.project_id.clone());
        let reading = tokio::task::spawn_blocking(move || {
            let connection = databases.open_project(&project_id);
            let done = connection
                .map(|connection| work(&IssueLinkRepository::new(&connection, &SystemStamps)));
            done.transpose()
        });
        Ok(reading.await??)
    }
}

#[derive(Debug, thiserror::Error)]
enum TitlesError {
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    #[error("the thread that reads the links ended: {0}")]
    Ended(#[from] tokio::task::JoinError),
}

impl IssueLinkTitles for TitlesOf {
    type Failure = TitlesError;

    async fn list_untitled(
        &self,
        limit: usize,
        except: HashSet<String>,
    ) -> Result<Option<Vec<String>>, TitlesError> {
        self.read(move |links| {
            let untitled = links.list_untitled(limit, &except)?.into_iter();
            Ok(untitled.map(|untitled| untitled.link.url).collect())
        })
        .await
    }

    async fn set_title(&self, url: &str, title: &str) -> Result<Option<Vec<String>>, TitlesError> {
        let (url, title) = (url.to_owned(), title.to_owned());
        self.read(move |links| links.set_title(&url, &title)).await
    }
}

/// `refreshIssueLinkTitles`, with what it remembers until the app ends.
pub fn issue_titles(host: IssueHost, databases: Arc<Databases>) -> IssueTitles {
    let refresher = Rc::new(IssueTitleRefresher::new());
    Rc::new(move |project_id| {
        let (refresher, host) = (Rc::clone(&refresher), host.clone());
        let titles = TitlesOf {
            databases: Arc::clone(&databases),
            project_id: project_id.to_owned(),
        };
        Box::pin(async move {
            Ok(refresher
                .refresh(&host, &titles.project_id, &titles)
                .await?)
        })
    })
}

#[cfg(test)]
mod tests {
    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
    use kangentic_ipc_helpers::app::OpenProject as _;
    use kangentic_run_guard::RunGuard;
    use kangentic_shared_types::IssueTracker;
    use tokio::runtime::Handle;

    use super::*;
    use crate::agent::starting::Starting;
    use crate::artifacts::design_app::gone::gone;
    use crate::tests::git_messages::git;
    use crate::thread::DeskThread;

    /// Keeps the tags of each report.
    #[derive(Default)]
    struct Kept(std::sync::Mutex<Vec<String>>);

    impl ErrorReports for Kept {
        fn report_handled_error(&self, _error: &Caught, details: ReportDetails) -> bool {
            let words = ["source", "stage", "tracker"].map(|name| details.tags.get(name).cloned());
            let words: Vec<_> = words.into_iter().flatten().collect();
            self.0.lock().unwrap().push(words.join(" "));
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    #[test]
    fn a_failure_says_at_which_step_and_of_which_tracker() {
        let kept = Arc::new(Kept::default());
        let reporter = ChokepointReporter::new("issue_link", kept.clone());
        let failure = BoardError::CliUnavailable {
            name: "BrokenError",
            message: "no title".to_owned(),
        };
        for stage in [
            IssueLinkStage::ServersWarm,
            IssueLinkStage::Lookup(IssueTracker::Github),
        ] {
            report_to(&reporter, stage, &failure);
        }
        let expected = ["issue_link servers_warm", "issue_link lookup github"];
        assert_eq!(*kept.0.lock().unwrap(), expected);
    }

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
            quitting: Arc::clone(&gone.desk.quitting),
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
    }

    #[tokio::test]
    async fn an_issue_without_a_title_gets_one_and_is_not_asked_about_again() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let desk = DeskThread::start(&guard, Handle::current()).unwrap();
        let url = "https://example.com/o/r/issues/7";
        let insert = move |desk: &crate::desk::Desk| {
            let sql =
                "INSERT INTO task_issue_links (id, task_id, tracker, issue_id, display_id, url, created_at)
                       VALUES ('l', 't', 'github', '7', '#7', ?1, '2026-01-01T00:00:00.000Z')";
            desk.project(None)?.database().execute(sql, [url]).unwrap();
            Ok((Arc::clone(&desk.databases), desk.open_now.id().unwrap()))
        };
        let (databases, project_id) = desk.ask(insert).await.unwrap();
        let titles = TitlesOf {
            databases,
            project_id,
        };
        let untitled = async |except: &[&str]| {
            let except = except.iter().map(|url| (*url).to_owned()).collect();
            titles.list_untitled(5, except).await.unwrap().unwrap()
        };
        assert_eq!(untitled(&[]).await, [url]);
        assert!(untitled(&[url]).await.is_empty());
        assert_eq!(
            titles.set_title(url, "Too sweet").await.unwrap().unwrap(),
            ["t"]
        );
        assert!(untitled(&[]).await.is_empty());

        let closed = TitlesOf {
            databases: Arc::clone(&titles.databases),
            project_id: "closed".to_owned(),
        };
        assert_eq!(closed.list_untitled(5, HashSet::new()).await.unwrap(), None);
        desk.finish().await;
    }
}
