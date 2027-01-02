//! What a failed start may clean up in a project, asked of the app's own worktrees on a real repository.
//! The expected answers are those of the stale cleanup in `task-move.ts`.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use kangentic_git_worktrees::create::worktree_task_mark::TASK_MARK_FILE;
use kangentic_git_worktrees::worktrees::Worktrees;

use super::folders::{FaultyDisk, TempFolder, worktrees_on};
use crate::task_move::outside::StaleWorktrees;

/// A repository with one commit, and the app's worktrees over it.
struct Project {
    folder: TempFolder,
    path: String,
    worktrees: Worktrees,
}

impl Project {
    fn new() -> Self {
        let folder = TempFolder::new();
        let path = folder.at("project");
        std::fs::create_dir_all(&path).unwrap();
        let project = Self {
            folder,
            path,
            worktrees: worktrees_on(&FaultyDisk::default()),
        };
        project.git(&["init", "-q", "-b", "main"]);
        project.git(&["config", "user.email", "dev@example.com"]);
        project.git(&["config", "user.name", "Dev"]);
        project.git(&["config", "commit.gpgsign", "false"]);
        // A newer git prunes worktrees behind a commit, and takes one that is only half made.
        project.git(&["config", "maintenance.auto", "false"]);
        project.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
        project
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(&self.path)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// A worktree of the project with a branch of its own.
    fn worktree(&self, name: &str, branch: &str) -> String {
        let path = self
            .folder
            .at(&format!("project/.kangentic/worktrees/{name}"));
        self.git(&["worktree", "add", "-q", "-b", branch, &path]);
        path
    }

    fn branches(&self) -> Vec<String> {
        let listed = self.git(&["branch", "--format=%(refname:short)"]);
        listed.lines().map(str::to_owned).collect()
    }

    fn listed_worktrees(&self) -> usize {
        let listed = self.git(&["worktree", "list", "--porcelain"]);
        listed
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count()
    }

    fn stale(&self) -> &dyn StaleWorktrees {
        &self.worktrees
    }
}

/// Runs work on the real clock, which git needs.
fn run<Answer>(work: impl Future<Output = Answer>) -> Answer {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(work)
}

// runs-here: the only process is git, in a temp folder
#[test]
fn clearing_a_failed_start_removes_that_worktree_and_leaves_its_neighbour() {
    let project = Project::new();
    let failed = project.worktree("7", "task/failed");
    let other = project.worktree("8", "task/other");
    run(async {
        project
            .stale()
            .remove(&project.path, &failed, "task-7", "task/failed")
            .await
            .unwrap();
    });
    assert!(!Path::new(&failed).exists(), "the failed one is gone");
    assert!(Path::new(&other).exists(), "the other one stays");
    assert_eq!(project.listed_worktrees(), 2);
    assert!(project.branches().contains(&"task/failed".to_owned()));
}

// runs-here: the only process is git, in a temp folder
#[test]
fn clearing_a_failed_start_refuses_a_folder_that_is_no_worktree_of_the_project() {
    let project = Project::new();
    project.folder.write("elsewhere/work.txt", "not ours");
    let outside = project.folder.at("elsewhere");
    let refused = run(async {
        let stale = project.stale();
        stale
            .remove(&project.path, &outside, "task-7", "task/failed")
            .await
    });
    assert!(refused.is_err());
    assert!(project.folder.exists("elsewhere/work.txt"));
}

// runs-here: the only process is git, in a temp folder
#[test]
fn a_worktree_that_another_task_marked_is_known_as_another_tasks() {
    let project = Project::new();
    let path = project.worktree("7", "task/marked");
    project.folder.write(
        &format!("project/.git/worktrees/7/{TASK_MARK_FILE}"),
        "task-of-another\n",
    );
    let (own, another) = run(async {
        let stale = project.stale();
        (
            stale
                .is_marked_for_another_task(&path, "task-of-another")
                .await,
            stale.is_marked_for_another_task(&path, "task-7").await,
        )
    });
    assert!(!own, "the task the mark names may clean it");
    assert!(another);
}

// runs-here: no process is started but git, in a temp folder
#[test]
fn a_folder_that_a_newer_creation_holds_is_in_flight() {
    let project = Project::new();
    let held = project.folder.at("project/.kangentic/worktrees/7");
    let free = project.folder.at("project/.kangentic/worktrees/8");
    let stale = project.stale();
    let hold = project.worktrees.try_hold_worktree_creation(&held);
    assert!(hold.is_some());
    assert!(stale.is_creation_in_flight(&held));
    assert!(!stale.is_creation_in_flight(&free));
    drop(hold);
    assert!(!stale.is_creation_in_flight(&held));
}

// runs-here: the only process is git, in a temp folder
#[test]
fn a_branch_goes_only_when_no_commit_goes_with_it() {
    let project = Project::new();
    project.git(&["branch", "task/empty"]);
    project.git(&["checkout", "-q", "-b", "task/worked-on"]);
    project.git(&["commit", "-q", "--allow-empty", "-m", "work"]);
    project.git(&["checkout", "-q", "main"]);
    let (empty, worked_on) = run(async {
        let stale = project.stale();
        (
            stale
                .remove_branch_if_nothing_lost(&project.path, "task/empty")
                .await
                .unwrap(),
            stale
                .remove_branch_if_nothing_lost(&project.path, "task/worked-on")
                .await
                .unwrap(),
        )
    });
    assert!(empty);
    assert!(!worked_on);
    assert_eq!(project.branches(), ["main", "task/worked-on"]);
}

// runs-here: the only process is git, in a temp folder
#[test]
fn pruning_forgets_the_worktree_whose_folder_is_gone() {
    let project = Project::new();
    let gone = project.worktree("7", "task/gone");
    project.worktree("8", "task/kept");
    std::fs::remove_dir_all(&gone).unwrap();
    run(async { project.stale().prune(&project.path).await.unwrap() });
    assert_eq!(project.listed_worktrees(), 2);
}

/// The cleanup holds the project's git queue, so no other git work of the project runs beside it.
// runs-here: no process is started but git, in a temp folder
#[test]
fn the_cleanup_holds_the_projects_git_queue_until_it_is_done() {
    let project = Project::new();
    run(async {
        let stale = project.stale();
        let first = stale
            .lock(&project.path, "stale-cleanup:first".to_owned())
            .await
            .unwrap();
        let mut second = stale.lock(&project.path, "stale-cleanup:second".to_owned());
        let waited = tokio::time::timeout(Duration::from_millis(50), &mut second).await;
        assert!(waited.is_err(), "it did not wait");
        drop(first);
        second.await.unwrap();
    });
}

// runs-here: the only process is git, in a temp folder
#[test]
fn a_prune_asked_for_later_forgets_the_worktree_whose_folder_is_gone() {
    let project = Project::new();
    let gone = project.worktree("7", "task/gone");
    std::fs::remove_dir_all(&gone).unwrap();
    run(async {
        project.stale().schedule_prune(&project.path);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while project.listed_worktrees() != 1 {
            assert!(tokio::time::Instant::now() < deadline, "it was not pruned");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
}
