//! What the Changes view asks of a checkout, asked of the app's own git on a real repository.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, SystemFiles};
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_boards_azure_devops::{AzureDevOpsClient, AzureParts};
use kangentic_boards_bitbucket::bitbucket_accounts;
use kangentic_boards_github_issues::{GitHubClient, GitHubParts};
use kangentic_boards_gitlab::gitlab_accounts;
use kangentic_boards_shared::error::{BoardError, NetworkFailure};
use kangentic_boards_shared::outside::{
    DecryptedText, Http, HttpRequest, HttpResponse, SecretFiles, SecretStore, SystemClock,
};
use kangentic_boards_shared::programs::Programs;
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use kangentic_git_worktrees::git::local_only_commits::PrMergeContext;
use kangentic_git_worktrees::worktrees::Worktrees;
use kangentic_pr::adapters::azure_devops::{AzureDevOpsConnector, AzureDevOpsConnectorParts};
use kangentic_pr::adapters::bitbucket::{BitbucketConnector, BitbucketConnectorParts};
use kangentic_pr::adapters::github::{GitHubConnector, GitHubConnectorParts};
use kangentic_pr::adapters::gitlab::{GitLabConnector, GitLabConnectorParts};
use kangentic_pr::registry::{Platforms, PullRequestRegistry};
use kangentic_pr::report::PrReporter;
use kangentic_shared_types::{GitImageSide, Number};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::folders::{FaultyDisk, TempFolder, TokioClock, Unasked, worktrees_on};
use crate::git::git_diff::{AppCheckouts, Checkouts};

/// No test here reaches the network or a secret store.
struct Offline;

#[async_trait]
impl Http for Offline {
    async fn send(&self, _: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        unreachable!()
    }
}

#[async_trait]
impl SecretStore for Offline {
    fn is_ready(&self) -> bool {
        true
    }

    async fn is_available(&self) -> bool {
        false
    }

    async fn encrypt(&self, _: &str) -> Result<Vec<u8>, BoardError> {
        unreachable!()
    }

    async fn decrypt(&self, _: &[u8]) -> Result<DecryptedText, BoardError> {
        unreachable!()
    }
}

/// No sign-in was ever saved.
impl SecretFiles for Offline {
    fn exists(&self, _: &Path) -> bool {
        false
    }

    fn read(&self, _: &Path) -> std::io::Result<String> {
        Err(std::io::ErrorKind::NotFound.into())
    }

    fn write_json(&self, _: &Path, _: &Value, _: &str) -> bool {
        unreachable!()
    }

    fn copy(&self, _: &Path, _: &Path) -> std::io::Result<()> {
        unreachable!()
    }

    fn remove(&self, _: &Path) -> std::io::Result<()> {
        unreachable!()
    }
}

/// The app's pull requests, with no program of a platform on the computer and nobody signed in.
pub(super) fn registry(worktrees: &Worktrees, folder: &str) -> Arc<PullRequestRegistry> {
    let off_main = Arc::new(OffMain::new(
        Arc::new(SystemProcesses),
        Platform::current(),
        None,
    ));
    let commands = Arc::new(Programs::new(
        off_main,
        Arc::new(|_| std::future::ready(Vec::new()).boxed()),
    ));
    let http = Arc::new(Offline);
    let clock = Arc::new(SystemClock);
    let reports = Arc::new(PrReporter::new(Arc::new(Unasked)));
    let services = ServiceParts {
        http: http.clone(),
        clock: clock.clone(),
        vault: Arc::new(SecretVault::new(Arc::new(Offline))),
        files: Arc::new(Offline),
        config_folder: folder.into(),
    };
    let remotes = Arc::new(worktrees.clone());
    let git = worktrees.git().clone();
    let github = GitHubClient::new(GitHubParts {
        commands: commands.clone(),
        http: http.clone(),
        clock: clock.clone(),
        reports: reports.clone(),
    });
    let azure_devops = AzureDevOpsClient::new(AzureParts {
        commands,
        http,
        clock,
        reports: reports.clone(),
    });
    let platforms = Platforms {
        github: GitHubConnector::new(GitHubConnectorParts {
            client: Arc::new(github),
            git: git.clone(),
            remotes: remotes.clone(),
            clock: Arc::new(TokioClock::new()),
            files: Arc::new(SystemFiles),
            temp_directory: folder.to_owned(),
        }),
        azure_devops: AzureDevOpsConnector::new(AzureDevOpsConnectorParts {
            client: Arc::new(azure_devops),
            remotes: remotes.clone(),
            files: Arc::new(SystemFiles),
            temp_directory: folder.to_owned(),
        }),
        gitlab: GitLabConnector::new(GitLabConnectorParts {
            accounts: gitlab_accounts(&services),
            git: git.clone(),
            remotes: remotes.clone(),
            clock: Arc::new(TokioClock::new()),
            reports: reports.clone(),
        }),
        bitbucket: BitbucketConnector::new(BitbucketConnectorParts {
            accounts: bitbucket_accounts(&services),
            git,
            remotes: remotes.clone(),
            clock: Arc::new(TokioClock::new()),
            reports: reports.clone(),
        }),
    };
    Arc::new(PullRequestRegistry::new(platforms, remotes, reports))
}

pub(super) fn git(folder: &str, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A repository on `main` with one commit, in `project` of the folder.
pub(super) fn repository(folder: &TempFolder) -> String {
    let path = folder.at("project");
    std::fs::create_dir_all(&path).unwrap();
    git(&path, &["init", "-q", "-b", "main"]);
    identity(&path);
    git(&path, &["commit", "-q", "--allow-empty", "-m", "first"]);
    path
}

pub(super) fn identity(path: &str) {
    git(path, &["config", "user.email", "dev@example.com"]);
    git(path, &["config", "user.name", "Dev"]);
    git(path, &["config", "commit.gpgsign", "false"]);
    // A newer git prunes worktrees behind a commit, and takes one that is only half made.
    git(path, &["config", "maintenance.auto", "false"]);
}

fn checkouts(folder: &TempFolder) -> AppCheckouts {
    let disk = FaultyDisk::default();
    let worktrees = worktrees_on(&disk);
    let pull_requests = registry(&worktrees, &folder.at("data"));
    AppCheckouts {
        worktrees,
        pull_requests,
        disk: Arc::new(disk),
    }
}

fn input<Input: DeserializeOwned>(value: Value) -> Input {
    serde_json::from_value(value).unwrap()
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_changes_view_reads_the_worktree_it_was_asked_about() {
    let folder = TempFolder::new();
    let project = repository(&folder);
    let tree = folder.at("project/.kangentic/worktrees/1");
    git(
        &project,
        &["worktree", "add", "-q", "-b", "task/one", &tree],
    );
    let picture = b"\x89PNG\r\n\x1a\n not really a picture";
    std::fs::write(folder.at("project/.kangentic/worktrees/1/pic.png"), picture).unwrap();
    folder.write("project/.kangentic/worktrees/1/a.txt", "one\n");
    git(&tree, &["add", "-A"]);
    git(&tree, &["commit", "-q", "-m", "the work"]);
    let head = git(&tree, &["rev-parse", "HEAD"]);
    folder.write("project/.kangentic/worktrees/1/new-1.txt", "x");
    folder.write("project/.kangentic/worktrees/1/new-2.txt", "x");
    let checkouts = checkouts(&folder);

    assert!(!checkouts.is_remote(&tree));
    assert!(checkouts.host_worktree(&tree).is_none());
    assert_eq!(checkouts.stat(&tree).await.unwrap(), EntryKind::Directory);
    let file = folder.at("project/.kangentic/worktrees/1/a.txt");
    assert_eq!(checkouts.stat(&file).await.unwrap(), EntryKind::File);
    let missing = checkouts.stat(&folder.at("gone")).await.unwrap_err();
    assert_eq!(missing.code.as_deref(), Some("ENOENT"));
    assert_eq!(checkouts.uncommitted_files(&tree).await.unwrap(), 2);
    let branch = checkouts
        .raw(&tree, &["rev-parse", "--abbrev-ref", "HEAD"])
        .await
        .unwrap();
    assert_eq!(branch.trim(), "task/one");
    for read in [
        checkouts.head(&tree).await,
        checkouts.head_unqueued(&tree).await,
    ] {
        assert_eq!(read.branch.as_deref(), Some("task/one"));
        assert_eq!(read.sha.as_deref(), Some(head.as_str()));
    }

    let asked = json!({ "projectPath": project, "worktreePath": tree, "baseBranch": "main" });
    let summary = checkouts
        .branch_summary(&input(asked.clone()))
        .await
        .unwrap();
    assert_eq!(summary.current_branch.as_deref(), Some("task/one"));
    assert_eq!(
        (summary.ahead, summary.behind),
        (Number::from(1_usize), Number::from(0_usize))
    );
    let state = checkouts
        .work_state(&input(asked.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state.branch.as_deref(), Some("task/one"));
    assert_eq!(state.uncommitted_file_count, Number::from(2_usize));
    let graph = checkouts.commit_graph(&input(asked)).await;
    assert_eq!(graph.current_branch.as_deref(), Some("task/one"));
    assert_eq!(graph.commits[0].subject, "the work");

    let one_file = json!({ "projectPath": project, "worktreePath": tree, "filePath": "a.txt" });
    let history = checkouts.file_history(&input(one_file.clone())).await;
    assert_eq!(history.commits[0].subject, "the work");
    let blame = checkouts.blame(&input(one_file)).await;
    assert_eq!(blame.lines[0].author, "Dev");

    let image = json!({
        "projectPath": project, "worktreePath": tree, "baseBranch": "main",
        "filePath": "pic.png", "status": "A",
    });
    let diffs = checkouts.open_diffs(&tree);
    let shown = diffs.image(&input(image)).await.unwrap();
    assert!(shown.original.is_none());
    let Some(GitImageSide::Bytes { bytes, .. }) = shown.modified else {
        panic!("no picture: {:?}", shown.modified);
    };
    assert_eq!(bytes.0, picture);
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn what_is_only_here_is_told_apart_from_what_the_remote_has() {
    let folder = TempFolder::new();
    let project = repository(&folder);
    let bare = folder.at("origin.git");
    git(&project, &["init", "-q", "--bare", "-b", "main", &bare]);
    git(&project, &["remote", "add", "origin", &bare]);
    git(&project, &["push", "-q", "origin", "main"]);
    let pushed = git(&project, &["rev-parse", "HEAD"]);
    // Somebody else pushes a commit.
    let other = folder.at("other");
    git(&project, &["clone", "-q", &bare, &other]);
    identity(&other);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
    git(&other, &["push", "-q", "origin", "main"]);
    let theirs = git(&other, &["rev-parse", "HEAD"]);
    let checkouts = checkouts(&folder);

    checkouts.fetch_all_remotes(&project, true).await;
    assert_eq!(git(&project, &["rev-parse", "origin/main"]), theirs);

    // Git takes two empty commits for the same change, so this one has a file.
    std::fs::write(Path::new(&project).join("mine.txt"), "mine").unwrap();
    git(&project, &["add", "mine.txt"]);
    git(&project, &["commit", "-q", "-m", "mine"]);
    let mine = git(&project, &["rev-parse", "HEAD"]);
    let no_pull_request = PrMergeContext {
        number: None,
        state: None,
        url: None,
        head_shas: Vec::new(),
    };
    let local = checkouts.count_local_only(&project, &no_pull_request, None);
    assert_eq!(local.await.unwrap(), 1);
    let asked = [pushed, mine.clone()];
    let missing = checkouts.missing_from_remotes(&project, &asked).await;
    assert_eq!(missing.unwrap().into_iter().collect::<Vec<_>>(), [mine]);
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_branch_is_fetched_ahead_of_a_start_and_a_tag_or_a_commit_is_not() {
    let folder = TempFolder::new();
    let project = repository(&folder);
    let bare = folder.at("origin.git");
    git(&project, &["init", "-q", "--bare", "-b", "main", &bare]);
    git(&project, &["remote", "add", "origin", &bare]);
    git(&project, &["push", "-q", "origin", "main"]);
    git(&project, &["tag", "v1"]);
    let first = git(&project, &["rev-parse", "HEAD"]);
    git(&project, &["commit", "-q", "--allow-empty", "-m", "next"]);
    let next = git(&project, &["rev-parse", "HEAD"]);
    git(&project, &["push", "-q", "origin", "main"]);
    git(
        &project,
        &["update-ref", "refs/remotes/origin/main", &first],
    );
    let checkouts = checkouts(&folder);

    // One fetch in 30 seconds for a project. So the one of `main` comes only when these two asked for none.
    checkouts.fetch_ahead(&project, "v1").await;
    checkouts.fetch_ahead(&project, &first).await;
    checkouts.fetch_ahead(&project, "main").await;
    let fetched = async {
        while git(&project, &["rev-parse", "origin/main"]) != next {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_mins(1), fetched)
        .await
        .unwrap();
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_commit_is_linked_to_its_page_and_a_missing_sign_in_is_named() {
    let folder = TempFolder::new();
    let project = repository(&folder);
    git(
        &project,
        &["remote", "add", "origin", "https://github.com/dev/demo.git"],
    );
    let checkouts = checkouts(&folder);

    let links = checkouts.web_links(&project).await.unwrap();
    assert_eq!(links.provider_name, "GitHub");
    assert_eq!(
        (links.url)("abc1234").as_deref(),
        Some("https://github.com/dev/demo/commit/abc1234")
    );
    let link = "https://bitbucket.org/dev/demo/pull-requests/1".to_owned();
    let missing = checkouts
        .sign_ins_missing(std::slice::from_ref(&link))
        .await;
    assert_eq!(missing.get(&link).map(String::as_str), Some("Bitbucket"));
}
