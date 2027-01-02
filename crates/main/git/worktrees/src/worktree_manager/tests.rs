//! The cases of `tests/unit/worktree-manager.test.ts`, `worktree-base-branch.test.ts`,
//! `worktree-recreate-after-folder-gone.test.ts`, `worktree-marked-for-another-task.test.ts`,
//! `write-worktree-base-branch.test.ts`, `checkout-branch.test.ts`, `list-*-branches*.test.ts` and
//! `worktree-setup-outside-queue.test.ts`. Git is the real one wherever its answer matters.

use super::*;
use crate::test_support::{
    FakeWorktrees, FaultyDisk, LONG_ENOUGH, Log, Played, Programs, Repository, Said,
    ScriptedRemote, TempFolder, WithoutProcess, fake_worktrees, fake_worktrees_at_host,
    fake_worktrees_at_host_on, fake_worktrees_starting, git_in, origin_waits_until, task,
    waits_until,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{
    Child, ChildEvent, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_git_core::process::git_command_error::GitCommandError;
use std::sync::Mutex;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// The branch of [`task`].
const BRANCH: &str = "fix-the-login-aaaa1111";
const TREE: &str = ".kangentic/worktrees/5";

struct Project {
    repository: Repository,
    disk: FaultyDisk,
    fake: FakeWorktrees,
    manager: WorktreeManager,
}

impl Project {
    /// A repository with one commit.
    async fn new() -> Self {
        let repository = Repository::new();
        repository.write(".gitignore", ".kangentic/\nnode_modules\n");
        repository.commit_file("first");
        Self::of(repository).await
    }

    async fn of(repository: Repository) -> Self {
        let disk = FaultyDisk::default();
        let fake = fake_worktrees(disk.clone());
        let manager = fake.worktrees.manager(&repository.path()).await.unwrap();
        Self {
            repository,
            disk,
            fake,
            manager,
        }
    }

    fn tree(&self) -> String {
        self.repository.at(TREE)
    }

    async fn ensure(&self, task: &Task) -> Result<EnsureWorktreeResult, WorktreeError> {
        let config = config(true, "main");
        self.manager
            .ensure_worktree(task, &config, CreationOptions::default())
            .await
    }

    async fn create(&self, task: &Task) -> WorktreeCreateResult {
        created(self.ensure(task).await.unwrap())
    }
}

fn config(worktrees_enabled: bool, default_base_branch: &str) -> WorktreeGitConfig {
    WorktreeGitConfig {
        worktrees_enabled,
        default_base_branch: default_base_branch.to_owned(),
    }
}

fn created(result: EnsureWorktreeResult) -> WorktreeCreateResult {
    match result {
        EnsureWorktreeResult::Created(created) => created,
        EnsureWorktreeResult::Skipped(skip) => panic!("skipped: {skip:?}"),
    }
}

fn head_of(folder: &str) -> String {
    git_in(folder, &["rev-parse", "HEAD"]).trim().to_owned()
}

#[tokio::test]
async fn makes_a_worktree_on_a_branch_named_after_the_task() {
    let project = Project::new().await;
    project
        .repository
        .write(".claude/commands/deploy.md", "deploy");
    project.repository.write(".claude/settings.json", "{}");
    project.repository.commit("settings");
    let head = head_of(&project.repository.path());
    let phases = Mutex::new(Vec::new());
    let on_progress = |phase: &str| phases.lock().unwrap().push(phase.to_owned());
    let options = CreationOptions {
        on_progress: Some(&on_progress),
        ..CreationOptions::default()
    };
    let result = project
        .manager
        .ensure_worktree(&task(5), &config(true, "main"), options)
        .await;
    let expected = WorktreeCreateResult {
        worktree_path: project.tree(),
        branch_name: BRANCH.to_owned(),
        worktree_folder: "5".to_owned(),
        base_branch: Some("main".to_owned()),
        fork_point_sha: Some(head),
    };
    assert_eq!(created(result.unwrap()), expected);
    assert_eq!(*phases.lock().unwrap(), ["fetching", "creating-worktree"]);
    let has = |file: &str| project.repository.exists(&format!("{TREE}/{file}"));
    assert!(has("first.txt") && has(".claude/settings.json"));
    assert!(
        !has(".claude/commands"),
        "the agent reads the commands of the project"
    );
    assert_eq!(git_in(&project.tree(), &["status", "--porcelain"]), "");
    assert!(project.fake.reports.all().is_empty());
}

#[tokio::test]
async fn each_worktree_keeps_its_own_base() {
    let project = Project::new().await;
    project.repository.git(&["branch", "develop"]);
    project.create(&task(5)).await;
    let mut other = task(6);
    other.id = "bbbb2222-0000-4000-8000-000000000000".to_owned();
    other.base_branch = Some("develop".to_owned());
    let made = project.create(&other).await;
    let base_of = |folder: &str| {
        git_in(folder, &["config", "kangentic.baseBranch"])
            .trim()
            .to_owned()
    };
    assert_eq!(base_of(&project.tree()), "main");
    assert_eq!(base_of(&made.worktree_path), "develop");
    let shared = project.repository.git(&["config", "--local", "--list"]);
    assert!(!shared.contains("kangentic.basebranch"), "{shared}");

    // It changes for this worktree alone.
    let git = project
        .fake
        .worktrees
        .git()
        .git_at(&made.worktree_path)
        .await
        .unwrap();
    write_worktree_base_branch(&git, "main").await.unwrap();
    assert_eq!(base_of(&made.worktree_path), "main");
}

#[tokio::test]
async fn a_repository_without_settings_for_a_worktree_keeps_the_base_itself() {
    let project = Project::new().await;
    project
        .repository
        .git(&["worktree", "add", "-q", "one", "-b", "one"]);
    project
        .repository
        .git(&["worktree", "add", "-q", "two", "-b", "two"]);
    let git = project
        .fake
        .worktrees
        .git()
        .git_at(&project.repository.at("one"))
        .await
        .unwrap();
    write_worktree_base_branch(&git, "develop").await.unwrap();
    let shared = project.repository.git(&["config", "kangentic.baseBranch"]);
    assert_eq!(shared.trim(), "develop");
}

#[tokio::test]
async fn says_why_a_task_gets_no_worktree() {
    let project = Project::new().await;
    let because = |reason| EnsureWorktreeResult::Skipped(WorktreeSkip::Because(reason));
    let on = config(true, "main");
    let ensure = async |manager: &WorktreeManager, task: &Task, config: &WorktreeGitConfig| {
        manager
            .ensure_worktree(task, config, CreationOptions::default())
            .await
            .unwrap()
    };
    let mut wants_one = task(5);
    wants_one.use_worktree = Some(1.into());
    let mut wants_none = task(5);
    wants_none.use_worktree = Some(0.into());
    let disabled = because(WorktreeSkipReason::Disabled);
    let off = config(false, "main");
    assert_eq!(ensure(&project.manager, &task(5), &off).await, disabled);
    assert_eq!(ensure(&project.manager, &wants_one, &off).await, disabled);
    assert_eq!(ensure(&project.manager, &wants_none, &on).await, disabled);

    let manager_of = async |folder: &str| project.fake.worktrees.manager(folder).await.unwrap();
    let plain = TempFolder::new();
    let manager = manager_of(&plain.path()).await;
    assert_eq!(
        ensure(&manager, &task(5), &on).await,
        because(WorktreeSkipReason::NotARepo)
    );
    let bare = Repository::new_bare();
    let manager = manager_of(&bare.path()).await;
    assert_eq!(
        ensure(&manager, &task(5), &on).await,
        because(WorktreeSkipReason::NotARepo)
    );
    let empty = Repository::new();
    let manager = manager_of(&empty.path()).await;
    assert_eq!(
        ensure(&manager, &task(5), &on).await,
        because(WorktreeSkipReason::NoCommits)
    );

    let mut made = task(5);
    made.worktree_path = Some(project.create(&task(5)).await.worktree_path);
    let nested = manager_of(&project.tree()).await;
    assert_eq!(
        ensure(&nested, &wants_one, &on).await,
        because(WorktreeSkipReason::NestedWorktree)
    );
    let reused = EnsureWorktreeResult::Skipped(WorktreeSkip::Reused);
    assert_eq!(ensure(&project.manager, &made, &on).await, reused);
    // One that is there is used, whatever the settings say now.
    assert_eq!(ensure(&project.manager, &made, &off).await, reused);
    assert!(
        project
            .fake
            .worktrees
            .manager(&project.repository.at("gone"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_worktree_whose_folder_went_comes_back_with_its_commits() {
    let project = Project::new().await;
    let first = project.create(&task(5)).await;
    std::fs::write(format!("{}/work.txt", first.worktree_path), "work").unwrap();
    git_in(&first.worktree_path, &["add", "-A"]);
    git_in(&first.worktree_path, &["commit", "-q", "-m", "work"]);
    let head = head_of(&first.worktree_path);
    std::fs::remove_dir_all(&first.worktree_path).unwrap();
    let mut again = task(5);
    again.worktree_path = Some(first.worktree_path.clone());
    again.branch_name = Some(first.branch_name.clone());
    let second = project.create(&again).await;
    assert_eq!(second.worktree_path, first.worktree_path);
    assert_eq!(head_of(&second.worktree_path), head);
    // The branch has work of its own, so nobody knows any more what it was cut from.
    assert_eq!((second.base_branch, second.fork_point_sha), (None, None));
}

/// A branch that is not there is made from the base, also for a task that had a worktree.
#[tokio::test]
async fn a_worktree_whose_branch_went_too_starts_again_from_the_base() {
    let project = Project::new().await;
    let first = project.create(&task(5)).await;
    std::fs::remove_dir_all(&first.worktree_path).unwrap();
    project.repository.git(&["worktree", "prune"]);
    project.repository.git(&["branch", "-D", BRANCH]);
    let base = project.repository.commit_file("second");
    let mut again = task(5);
    again.worktree_path = Some(first.worktree_path.clone());
    again.branch_name = Some(first.branch_name.clone());
    let second = project.create(&again).await;
    assert_eq!(second.worktree_path, first.worktree_path);
    assert_eq!(second.branch_name, BRANCH);
    assert_eq!(head_of(&second.worktree_path), base);
    assert_eq!(second.base_branch.as_deref(), Some("main"));
}

#[tokio::test]
async fn a_branch_left_behind_counts_as_new_until_it_has_a_commit() {
    let project = Project::new().await;
    project.repository.git(&["branch", BRANCH]);
    let made = project.create(&task(5)).await;
    assert_eq!(made.base_branch.as_deref(), Some("main"));

    let project = Project::new().await;
    project.repository.git(&["branch", "feature/mine"]);
    let mut named = task(5);
    named.branch_name = Some("feature/mine".to_owned());
    let made = project.create(&named).await;
    assert_eq!(
        (made.branch_name.as_str(), made.base_branch),
        ("feature/mine", None)
    );
    assert_eq!(made.worktree_folder, "5", "the branch names no folder");
}

#[tokio::test]
async fn the_folder_is_the_number_or_the_one_the_task_always_had() {
    let project = Project::new().await;
    let mut legacy = task(5);
    legacy.worktree_folder = Some("fix-the-login-1a2b".to_owned());
    legacy.title = "Another title".to_owned();
    let made = project.create(&legacy).await;
    assert_eq!(made.worktree_folder, "fix-the-login-1a2b");
    assert_eq!(made.branch_name, "another-title-aaaa1111");

    for (number, text) in [(0.0, "0"), (-1.0, "-1"), (1.5, "1.5")] {
        let mut odd = task(5);
        odd.display_id = number.into();
        let error = project.ensure(&odd).await.unwrap_err().to_string();
        let id = &odd.id;
        assert_eq!(
            error,
            format!(
                "Cannot create worktree for task {id}: display_id is {text}, which is not a positive integer."
            )
        );
    }
}

#[tokio::test]
async fn takes_the_base_the_repository_has() {
    let repository = Repository::new();
    repository.commit_file("first");
    repository.git(&["branch", "-m", "master"]);
    let project = Project::of(repository).await;
    assert_eq!(
        project.create(&task(5)).await.base_branch.as_deref(),
        Some("master")
    );

    let mut named = task(6);
    named.base_branch = Some("release".to_owned());
    let error = project.ensure(&named).await.unwrap_err();
    assert!(matches!(error, WorktreeError::UserState(_)));
    assert!(error.to_string().contains("release"), "{error}");
}

#[tokio::test]
async fn cuts_from_a_tag_or_a_commit_as_it_is() {
    let project = Project::new().await;
    project.repository.git(&["tag", "v1"]);
    let at_the_tag = head_of(&project.repository.path());
    project.repository.commit_file("second");
    for (number, base) in [(5, "v1"), (6, at_the_tag.as_str())] {
        let mut task = task(number);
        task.id = format!("{number:08x}-0000-4000-8000-000000000000");
        task.base_branch = Some(base.to_owned());
        let made = project.create(&task).await;
        assert_eq!(made.fork_point_sha.as_ref(), Some(&at_the_tag));
        assert_eq!(made.base_branch.as_deref(), Some(base));
    }
}

#[tokio::test]
async fn cuts_from_origin_unless_the_local_base_is_ahead() {
    let origin = Repository::new();
    origin.commit_file("first");
    let project = Project::of(origin.clone_here()).await;
    let newest = origin.commit_file("on origin");
    let outcomes = Mutex::new(Vec::new());
    let on_fetch_outcome =
        |outcome: &FetchIfStaleOutcome| outcomes.lock().unwrap().push(outcome.clone());
    let options = CreationOptions {
        on_fetch_outcome: Some(&on_fetch_outcome),
        ..CreationOptions::default()
    };
    let made = project
        .manager
        .ensure_worktree(&task(5), &config(true, "main"), options)
        .await;
    assert_eq!(created(made.unwrap()).fork_point_sha, Some(newest));
    assert_eq!(*outcomes.lock().unwrap(), [FetchIfStaleOutcome::Fetched]);

    project
        .repository
        .git(&["merge", "-q", "--ff-only", "origin/main"]);
    let ahead = project.repository.commit_file("not pushed");
    let mut second = task(6);
    second.id = "bbbb2222-0000-4000-8000-000000000000".to_owned();
    assert_eq!(project.create(&second).await.fork_point_sha, Some(ahead));
}

/// The ways a start can go on with what it read before a fetch.
#[tokio::test]
async fn sees_what_a_fetch_brought() {
    let origin = Repository::new();
    origin.commit_file("first");
    let project = Project::of(origin.clone_here()).await;
    // Both went on. The original cuts from origin's then.
    project.repository.commit_file("not pushed");
    let newest = origin.commit_file("on origin");
    assert_eq!(
        project.create(&task(5)).await.fork_point_sha,
        Some(newest.clone())
    );

    // A tag that only origin has, and a branch that an earlier attempt left at it.
    origin.git(&["tag", "v9"]);
    let mut from_tag = task(6);
    from_tag.id = "bbbb2222-0000-4000-8000-000000000000".to_owned();
    from_tag.base_branch = Some("v9".to_owned());
    let left_behind = auto_branch_name(&from_tag.title, &from_tag.id);
    project.repository.git(&["branch", &left_behind, &newest]);
    let outcomes = Mutex::new(0);
    let on_fetch_outcome = |_: &FetchIfStaleOutcome| *outcomes.lock().unwrap() += 1;
    let options = CreationOptions {
        on_fetch_outcome: Some(&on_fetch_outcome),
        ..CreationOptions::default()
    };
    let made = project
        .manager
        .ensure_worktree(&from_tag, &config(true, "main"), options)
        .await;
    let made = created(made.unwrap());
    assert_eq!(made.branch_name, left_behind);
    assert_eq!(made.base_branch.as_deref(), Some("v9"));
    assert_eq!(made.fork_point_sha, Some(newest));
    assert_eq!(*outcomes.lock().unwrap(), 0, "a tag needs no second fetch");
}

/// The card was picked up just before, so the fetch for it can end between the two.
#[tokio::test]
async fn sees_what_a_fetch_brought_that_ended_after_the_refs_were_read() {
    let origin = Repository::new();
    origin.commit_file("first");
    let project = Project::of(origin.clone_here()).await;
    let folder = project.repository.path();
    let git = project.fake.worktrees.git();
    let refs = git.ref_reader(&folder);
    refs.read_commits(&[
        "main",
        "refs/heads/main",
        "refs/remotes/origin/main",
        "origin/main",
    ])
    .await;
    let newest = origin.commit_file("on origin");
    assert!(!refs.is_older_than_a_fetch());
    git.fetch_ahead(&folder, "main");
    let has_ended = async {
        while !git.has_fetched_lately(&folder, "main") {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(LONG_ENOUGH, has_ended).await.unwrap();
    let options = CreationOptions {
        refs: Some(&refs),
        ..CreationOptions::default()
    };
    let made = project
        .manager
        .create_worktree(&task(5), "main", None, options)
        .await
        .unwrap();
    assert_eq!(made.fork_point_sha, Some(newest));
    assert!(!refs.is_older_than_a_fetch());
}

/// 0.74.0 asks origin first. Then this would wait for ever, and the fetch would end after 15 seconds.
#[tokio::test]
async fn checks_out_while_origin_is_asked_and_moves_to_what_it_brings() {
    let origin = Repository::new();
    origin.commit_file("first");
    let clone = origin.clone_here();
    let newest = origin.commit_file("on origin");
    origin_waits_until(&clone, &format!("[ -e {TREE}/first.txt ]"));
    let project = Project::of(clone).await;
    let outcomes = Mutex::new(Vec::new());
    let on_fetch_outcome =
        |outcome: &FetchIfStaleOutcome| outcomes.lock().unwrap().push(outcome.clone());
    let options = CreationOptions {
        on_fetch_outcome: Some(&on_fetch_outcome),
        ..CreationOptions::default()
    };
    let made = project
        .manager
        .ensure_worktree(&task(5), &config(true, "main"), options)
        .await;
    assert_eq!(*outcomes.lock().unwrap(), [FetchIfStaleOutcome::Fetched]);
    let made = created(made.unwrap());
    assert_eq!(made.fork_point_sha, Some(newest.clone()));
    assert_eq!(head_of(&project.tree()), newest);
    assert!(project.repository.exists(&format!("{TREE}/on-origin.txt")));
    assert_eq!(git_in(&project.tree(), &["status", "--porcelain"]), "");
    assert_eq!(
        git_in(&project.tree(), &["branch", "--show-current"]).trim(),
        BRANCH
    );
    assert_eq!(upstream_of(&project), "refs/heads/main");
}

/// The branch the task's branch pulls from.
fn upstream_of(project: &Project) -> String {
    let settings = project.repository.git(&["config", "--local", "--list"]);
    let key = format!("branch.{BRANCH}.merge=");
    let upstream = settings.lines().find_map(|line| line.strip_prefix(&key));
    upstream.unwrap_or_default().to_owned()
}

/// Somebody took a commit back that this computer still has in its own branch, and that one is ahead now.
#[tokio::test]
async fn goes_to_the_branch_here_when_origin_fell_behind_it() {
    let origin = Repository::new();
    origin.commit_file("first");
    let kept = origin.commit_file("second");
    origin.commit_file("third");
    let clone = origin.clone_here();
    clone.git(&["reset", "-q", "--hard", &kept]);
    origin.git(&["reset", "-q", "--hard", "HEAD~2"]);
    let project = Project::of(clone).await;
    let made = project.create(&task(5)).await;
    assert_eq!(made.fork_point_sha, Some(kept));
    assert!(!project.repository.exists(&format!("{TREE}/third.txt")));
    assert_eq!(upstream_of(&project), "");
}

async fn wait_for(is_so: impl Fn() -> bool) {
    let waiting = async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let waited = tokio::time::timeout(LONG_ENOUGH, waiting).await;
    waited.unwrap();
}

/// A line of a hook, after which nobody clears the folder.
const MARKS_FOR_ANOTHER: &str =
    "echo another-task > \"$(git rev-parse --absolute-git-dir)/kangentic-task\"";

fn write_hook(repository: &Repository, script: &str) {
    let hook = ".git/hooks/post-checkout";
    repository.write(hook, &format!("#!/bin/sh\n{script}\n"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(repository.at(hook), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
}

/// A hook changed a file that the new commit changes too, so git does not move the worktree.
#[tokio::test]
async fn a_worktree_that_cannot_move_is_made_again_at_the_right_commit() {
    let origin = Repository::new();
    origin.commit_file("first");
    let clone = origin.clone_here();
    origin.write("first.txt", "newer");
    origin.commit("newer");
    write_hook(&clone, "echo hooked > first.txt");
    origin_waits_until(&clone, &format!("[ -e {TREE}/first.txt ]"));
    let project = Project::of(clone).await;
    let made = project.create(&task(5)).await;
    assert_eq!(made.fork_point_sha, Some(head_of(&origin.path())));
    assert_eq!(head_of(&project.tree()), head_of(&origin.path()));
    assert_eq!(
        git_in(&project.tree(), &["branch", "--show-current"]).trim(),
        BRANCH
    );
}

/// The hook changes a file and fails, so the add counts as failed. The branch stays, as in 0.74.0.
#[tokio::test]
async fn a_checkout_that_fails_leaves_the_branch_at_the_commit_the_fetch_brought() {
    let origin = Repository::new();
    origin.commit_file("first");
    let clone = origin.clone_here();
    let newest = origin.commit_file("on origin");
    write_hook(&clone, "echo hooked > first.txt; exit 1");
    origin_waits_until(&clone, &format!("[ -e {TREE}/first.txt ]"));
    let project = Project::of(clone).await;
    project.ensure(&task(5)).await.unwrap_err();
    let tip = project.repository.git(&["rev-parse", BRANCH]);
    assert_eq!(tip.trim(), newest);
}

/// The hook also marks the folder as another task's, so it is not cleared for a second try.
#[tokio::test]
async fn a_worktree_that_cannot_be_made_again_leaves_the_branch_at_the_right_commit() {
    let origin = Repository::new();
    origin.commit_file("first");
    let clone = origin.clone_here();
    origin.write("first.txt", "newer");
    origin.commit("newer");
    write_hook(
        &clone,
        &format!("echo hooked > first.txt; {MARKS_FOR_ANOTHER}"),
    );
    origin_waits_until(&clone, &format!("[ -e {TREE}/first.txt ]"));
    let project = Project::of(clone).await;
    let error = project.ensure(&task(5)).await.unwrap_err();
    assert!(
        crate::git::remote_worktree::is_worktree_not_ours(&error),
        "{error}"
    );
    let tip = project.repository.git(&["rev-parse", BRANCH]);
    assert_eq!(tip.trim(), head_of(&origin.path()));
}

/// It is called off, and the folder cannot go either.
#[tokio::test]
async fn a_start_that_was_called_off_leaves_no_branch_in_a_folder_that_stays() {
    let origin = Repository::new();
    origin.commit_file("first");
    let clone = origin.clone_here();
    write_hook(&clone, MARKS_FOR_ANOTHER);
    origin_waits_until(&clone, "[ -e let-go ]");
    let project = Project::of(clone).await;
    let signal = CancellationToken::new();
    let options = CreationOptions {
        signal: Some(&signal),
        ..CreationOptions::default()
    };
    let (first_task, on) = (task(5), config(true, "main"));
    let (result, ()) = tokio::join!(
        project.manager.ensure_worktree(&first_task, &on, options),
        async {
            wait_for(|| project.repository.exists(".git/worktrees/5/kangentic-task")).await;
            // The checkout has ended when git gives up its lock, and a call-off then ends only the fetch.
            tokio::time::sleep(Duration::from_millis(500)).await;
            signal.cancel();
        }
    );
    project.repository.write("let-go", "");
    assert!(result.unwrap_err().is_abort());
    assert!(project.repository.exists(&format!("{TREE}/first.txt")));
    assert!(!project.manager.local_branch_exists(BRANCH).await);
    let own = project.repository.git(&["branch", "--show-current"]);
    assert_eq!(
        own.trim(),
        "main",
        "the project's own checkout stays on its branch"
    );
}

/// The first worktree writes the repository's own settings, so it keeps its turn. Of a later one all that is left after
/// the checkout is in its own folder: somebody else holds those settings here, and nothing is missing in the end.
#[tokio::test]
async fn a_later_worktree_leaves_its_turn_once_it_is_checked_out() {
    let project = Project::new().await;
    project
        .repository
        .write(".claude/commands/deploy.md", "deploy");
    project.repository.commit("commands");
    let left_with = Mutex::new(Vec::new());
    let make = async |task: Task, tree: &str| {
        let on_own_folder = || {
            let has = |file: &str| project.repository.exists(&format!("{tree}/{file}"));
            let is_checked_out = has("first.txt") && has(".claude/commands/deploy.md");
            left_with.lock().unwrap().push(is_checked_out);
            project.repository.write(".git/config.lock", "");
        };
        let options = CreationOptions {
            on_own_folder: Some(&on_own_folder),
            ..CreationOptions::default()
        };
        let on = config(true, "main");
        created(
            project
                .manager
                .ensure_worktree(&task, &on, options)
                .await
                .unwrap(),
        )
    };
    make(task(5), TREE).await;
    assert_eq!(*left_with.lock().unwrap(), Vec::<bool>::new());

    let mut second = task(6);
    second.id = "bbbb2222-0000-4000-8000-000000000000".to_owned();
    let made = make(second, ".kangentic/worktrees/6").await;
    assert_eq!(*left_with.lock().unwrap(), [true]);
    assert!(
        !project
            .repository
            .exists(".kangentic/worktrees/6/.claude/commands")
    );
    let base = git_in(
        &made.worktree_path,
        &["config", "--worktree", "kangentic.baseBranch"],
    );
    assert_eq!(base.trim(), "main");
    assert_eq!(git_in(&made.worktree_path, &["status", "--porcelain"]), "");
    assert_eq!(
        made.fork_point_sha,
        Some(head_of(&project.repository.path()))
    );
    assert!(project.fake.reports.all().is_empty());
}

/// It was called off while origin was asked. The next start makes the worktree as if there had been none.
#[tokio::test]
async fn a_start_that_was_called_off_during_the_fetch_can_be_made_again() {
    let origin = Repository::new();
    origin.commit_file("first");
    let clone = origin.clone_here();
    origin_waits_until(&clone, "[ -e let-go ]");
    let project = Project::of(clone).await;
    let signal = CancellationToken::new();
    let options = CreationOptions {
        signal: Some(&signal),
        ..CreationOptions::default()
    };
    let (first_task, on) = (task(5), config(true, "main"));
    let (result, ()) = tokio::join!(
        project.manager.ensure_worktree(&first_task, &on, options),
        async {
            wait_for(|| project.repository.exists(&format!("{TREE}/first.txt"))).await;
            signal.cancel();
        }
    );
    assert!(result.unwrap_err().is_abort());
    assert!(!project.repository.exists(TREE));
    assert!(!project.manager.local_branch_exists(BRANCH).await);
    project.repository.write("let-go", "");
    let newest = origin.commit_file("on origin");
    let outcomes = Mutex::new(Vec::new());
    let on_fetch_outcome =
        |outcome: &FetchIfStaleOutcome| outcomes.lock().unwrap().push(outcome.clone());
    let options = CreationOptions {
        on_fetch_outcome: Some(&on_fetch_outcome),
        ..CreationOptions::default()
    };
    let made = project
        .manager
        .ensure_worktree(&task(5), &on, options)
        .await;
    let made = created(made.unwrap());
    assert_eq!(*outcomes.lock().unwrap(), [FetchIfStaleOutcome::Fetched]);
    assert_eq!(made.fork_point_sha, Some(newest));
    assert_eq!(made.base_branch.as_deref(), Some("main"));
}

#[tokio::test]
async fn a_fetch_that_fails_leaves_the_start_that_was_checked_before() {
    let origin = Repository::new();
    origin.commit_file("first");
    let clone = origin.clone_here();
    // Only origin has it, as far as this clone knows from before.
    origin.git(&["checkout", "-q", "-b", "develop"]);
    origin.commit_file("on develop");
    clone.git(&["fetch", "-q"]);
    clone.git(&["remote", "set-url", "origin", "gone"]);
    let project = Project::of(clone).await;
    let mut from_develop = task(5);
    from_develop.base_branch = Some("develop".to_owned());
    let made = project.create(&from_develop).await;
    assert_eq!(made.fork_point_sha, Some(head_of(&origin.path())));

    let resolve = async |verified_start_point| {
        let options = CreationOptions {
            verified_start_point,
            ..CreationOptions::default()
        };
        project
            .manager
            .resolve_creation_start_point("develop", options)
            .await
            .unwrap()
    };
    assert_eq!(resolve(Some("origin/develop")).await, "origin/develop");
    assert_eq!(resolve(None).await, "develop");
}

#[tokio::test]
async fn an_abort_ends_a_creation_before_git_makes_anything() {
    let project = Project::new().await;
    let signal = CancellationToken::new();
    let on_progress = |phase: &str| {
        if phase == "creating-worktree" {
            signal.cancel();
        }
    };
    let options = CreationOptions {
        on_progress: Some(&on_progress),
        signal: Some(&signal),
        ..CreationOptions::default()
    };
    let result = project
        .manager
        .create_worktree(&task(5), "main", None, options)
        .await;
    assert!(result.unwrap_err().is_abort());
    assert!(!project.repository.exists(TREE));
}

#[tokio::test]
async fn clears_its_own_leftover_while_it_holds_the_path() {
    let project = Project::new().await;
    project
        .repository
        .write(&format!("{TREE}/left.txt"), "left");
    let told = Arc::new(Mutex::new(0));
    let count = Arc::clone(&told);
    project
        .fake
        .worktrees
        .set_worktree_removed_listener(Some(Arc::new(move |_path| {
            *count.lock().unwrap() += 1;
            Box::pin(async { Ok(()) })
        })));
    let _hold = project
        .fake
        .worktrees
        .try_hold_worktree_creation(&project.tree())
        .unwrap();
    let mut husk = task(5);
    husk.worktree_path = Some(project.tree());
    project.create(&husk).await;
    assert!(!project.repository.exists(&format!("{TREE}/left.txt")));
    assert!(project.repository.exists(&format!("{TREE}/first.txt")));
    assert_eq!(*told.lock().unwrap(), 0, "the worktree did not go, it came");
}

#[tokio::test]
async fn a_folder_marked_for_another_task_is_never_cleared() {
    let project = Project::new().await;
    project.create(&task(5)).await;
    let git_folder = git_in(&project.tree(), &["rev-parse", "--absolute-git-dir"]);
    std::fs::write(
        format!("{}/kangentic-task", git_folder.trim()),
        "another-task\n",
    )
    .unwrap();
    std::fs::write(format!("{}/work.txt", project.tree()), "work").unwrap();
    let mut other = task(5);
    other.title = "Another".to_owned();
    let error = project.ensure(&other).await.unwrap_err();
    assert!(crate::git::remote_worktree::is_worktree_not_ours(&error));
    assert_eq!(
        error.to_string(),
        "Worktree folder 5 is marked as another task's, or its mark could not be read, so it was left alone and \
         this task has no worktree."
    );
    assert!(project.repository.exists(&format!("{TREE}/work.txt")));
    assert!(
        crate::error::caught(&error).facts().is_user_configuration,
        "nobody hears of it"
    );
}

/// A creation whose git a test plays, so that the thirty seconds of a removal pass at once.
struct Husk {
    disk: FaultyDisk,
    fake: FakeWorktrees,
    remote: Arc<ScriptedRemote>,
    manager: WorktreeManager,
    tree: String,
}

impl Husk {
    /// Its folder is there and does not go. What is in it goes.
    async fn new() -> Self {
        let remote = ScriptedRemote::playing(|line| {
            if line.contains("worktree remove") || line.contains("--get checkout.workers") {
                Said::Refuses
            } else {
                Said::Prints(String::new())
            }
        });
        let disk = FaultyDisk::default();
        let fake = fake_worktrees_at_host_on(&remote, disk.clone());
        let tree = fake.host_folder(&format!("project/{TREE}"));
        disk.fail_always("rmdir", "5", "EBUSY");
        let manager = fake
            .worktrees
            .manager(&fake.host_folder("project"))
            .await
            .unwrap();
        Self {
            disk,
            fake,
            remote,
            manager,
            tree: Platform::current().join(&[&tree]),
        }
    }

    async fn create(&self) -> Result<WorktreeCreateResult, WorktreeError> {
        self.manager
            .create_worktree(&task(5), "main", None, CreationOptions::default())
            .await
    }
}

#[tokio::test(start_paused = true)]
async fn an_empty_folder_that_stays_is_used() {
    let husk = Husk::new().await;
    husk.create().await.unwrap();
    let asked = husk.remote.asked();
    let add = asked
        .iter()
        .find(|line| line.contains("worktree add"))
        .unwrap();
    assert!(add.contains("worktree add --force"), "{add}");
    let report = &husk.fake.reports.all()[0];
    assert!(
        report.contains("caller=create_clear") && report.contains("timed_out=true"),
        "{report}"
    );
}

#[tokio::test(start_paused = true)]
async fn says_what_keeps_a_folder_that_is_in_the_way() {
    let husk = Husk::new().await;
    std::fs::write(Platform::current().join(&[&husk.tree, "open.txt"]), "open").unwrap();
    husk.disk.fail_always("unlink", "open.txt", "EBUSY");
    let error = husk.create().await.unwrap_err();
    assert!(matches!(error, WorktreeError::StaleDirectory(_)));
    let start = format!(
        "Cannot create worktree: a stale directory at {}",
        husk.manager_tree()
    );
    assert_eq!(
        error.to_string(),
        format!(
            "{start} could not be removed and is not empty. A process is likely holding files in it. Close \
             anything using this path (an open agent terminal or editor, the Kangentic /preview dev server, or \
             antivirus/search indexing) and retry."
        )
    );

    husk.fake.processes.hold(vec![WorktreeHolder {
        pid: 42,
        image: "node.exe".to_owned(),
        command_line: "node server.js".to_owned(),
        from_kangentic: false,
    }]);
    husk.disk.fail_always("scandir", "5", "EPERM");
    let log = Log::listen();
    let error = husk.create().await.unwrap_err().to_string();
    log.assert_has(&format!(
        "WARN [WorktreeManager] Could not inspect stale worktree dir: {} (code=EPERM errno=-{} syscall=scandir): {}",
        husk.manager_tree(),
        if Platform::current().is_windows() { 4048 } else { 1 },
        format_args!("EPERM: operation not permitted, scandir '{}'", husk.manager_tree())
    ));
    assert_eq!(
        error,
        format!(
            "{start} could not be removed and could not be inspected. Held by node.exe (pid 42). Close it and \
             retry."
        )
    );
}

impl Husk {
    fn manager_tree(&self) -> String {
        task_worktree_path_for(&task(5), &self.manager.project_path, Platform::current())
    }
}

#[tokio::test]
async fn names_what_the_user_can_fix_when_git_refuses() {
    let project = Project::new().await;
    let mut named = task(5);
    named.branch_name = Some("main".to_owned());
    let error = project.ensure(&named).await.unwrap_err();
    assert!(matches!(error, WorktreeError::UserState(_)), "{error}");

    let worktrees = &project.fake.worktrees;
    let refusal = |stderr: &str| {
        GitError::from(GitCommandError::new(
            "",
            stderr,
            128,
            &["worktree", "add"],
            None,
        ))
    };
    let plain = worktrees.with_path_length_cause(refusal("fatal: no space"), "5");
    assert!(matches!(plain, WorktreeError::Git(_)));
    if Platform::current().is_windows() {
        let long = format!("C:\\dev\\{}", "x".repeat(200));
        let error =
            worktrees.with_path_length_cause(refusal("error: a.txt: Filename too long"), &long);
        assert!(matches!(error, WorktreeError::UserState(_)));
        assert!(
            error
                .to_string()
                .starts_with("error: a.txt: Filename too long ")
        );
    }
}

#[tokio::test]
async fn a_folder_for_worktrees_that_cannot_be_made_says_so() {
    let project = Project::new().await;
    project.disk.fail_always("mkdir", "worktrees", "EPERM");
    let error = project.ensure(&task(5)).await.unwrap_err();
    let folder = project.repository.at(".kangentic/worktrees");
    let start = format!(
        "Cannot create worktrees directory at {folder}: EPERM: operation not permitted, mkdir"
    );
    assert!(error.to_string().starts_with(&start), "{error}");
    let caught = crate::error::caught(&error);
    assert_eq!(caught.facts().error.name.as_deref(), Some("Error"));
    let cause = caught.cause().unwrap();
    assert_eq!(cause.facts().error.syscall.as_deref(), Some("mkdir"));
}

/// The arguments of the calls that match, without what comes before the command.
fn commands(remote: &ScriptedRemote, command: &str) -> Vec<String> {
    let asked = remote.asked();
    let found = asked
        .iter()
        .filter_map(|line| line.find(command).and_then(|index| line.get(index..)));
    found.map(str::to_owned).collect()
}

#[tokio::test]
async fn leaves_the_commands_out_in_the_words_this_git_knows() {
    let remote = ScriptedRemote::answering(|_| Ok(String::new()));
    let fake = fake_worktrees_at_host(&remote);
    let git = fake
        .worktrees
        .git()
        .git_at(&fake.host_folder("tree"))
        .await
        .unwrap();
    let one_pass = "sparse-checkout set --no-cone /* !/.claude/commands/";
    exclude_commands(&git, Some("2.35.0")).await.unwrap();
    assert_eq!(commands(&remote, "sparse-checkout"), [one_pass]);
    for version in [Some("2.34.9"), None] {
        exclude_commands(&git, version).await.unwrap();
        let asked = commands(&remote, "sparse-checkout");
        let last = &asked[asked.len() - 2..];
        assert_eq!(
            last,
            [
                "sparse-checkout init --no-cone",
                "sparse-checkout set /* !/.claude/commands/"
            ]
        );
    }
}

#[tokio::test]
async fn as_many_checkout_workers_as_the_computer_has_and_the_user_wins() {
    let workers = async |set: Said, threads| {
        let remote = ScriptedRemote::playing(move |_| set.clone());
        let fake = fake_worktrees_at_host(&remote);
        let git = fake
            .worktrees
            .git()
            .git_at(&fake.host_folder("tree"))
            .await
            .unwrap();
        parallel_checkout_config(&git, threads).await
    };
    assert_eq!(
        workers(Said::Refuses, 4).await,
        ["-c", "checkout.workers=4"]
    );
    assert_eq!(
        workers(Said::Refuses, 32).await,
        ["-c", "checkout.workers=8"]
    );
    assert!(workers(Said::Refuses, 1).await.is_empty());
    assert!(workers(Said::Prints("2\n".to_owned()), 8).await.is_empty());
}

#[tokio::test]
async fn a_checkout_that_cannot_note_its_base_goes_on() {
    let remote = ScriptedRemote::playing(|line| {
        if line.contains("sparse-checkout") || line.contains("kangentic.baseBranch") {
            Said::Refuses
        } else {
            Said::Prints(String::new())
        }
    });
    let fake = fake_worktrees_at_host(&remote);
    let tree = fake.host_folder("tree");
    let manager = fake.worktrees.manager(&tree).await.unwrap();
    manager
        .configure_new_worktree(
            &tree,
            "main",
            SharedSettings::default(),
            CreationOptions::default(),
        )
        .await
        .unwrap();
    let notes = commands(&remote, "config --worktree").len();
    assert_eq!(
        (
            notes,
            commands(&remote, "config kangentic.baseBranch").len()
        ),
        (1, 1)
    );
    let reports = fake.reports.all();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].contains("stage=base_branch_write") && reports[0].ends_with(" error"));
}

#[tokio::test]
async fn a_spare_has_no_branch_until_a_task_takes_it() {
    let project = Project::new().await;
    let start = head_of(&project.repository.path());
    let options = CreationOptions::default();
    let spare = project
        .manager
        .create_spare_checkout("spare_0a1b2c3d", "main", options)
        .await
        .unwrap();
    assert_eq!(
        spare,
        project.repository.at(".kangentic/worktrees/spare_0a1b2c3d")
    );
    assert_eq!(git_in(&spare, &["branch", "--show-current"]), "");
    let again = project
        .manager
        .create_spare_checkout("spare_0a1b2c3d", "main", options)
        .await;
    assert_eq!(
        again.unwrap_err().to_string(),
        format!("Cannot build a spare worktree at {spare}: the folder already exists.")
    );

    let newer = project.repository.commit_file("second");
    assert!(!project.manager.local_branch_exists("mine").await);
    let manager = &project.manager;
    // The spare's own setting counts, and not the project's.
    project
        .repository
        .git(&["config", "extensions.worktreeConfig", "true"]);
    git_in(&spare, &["config", "--worktree", "checkout.workers", "3"]);
    assert!(manager.workers_config_at(&spare).await.is_empty());
    git_in(
        &spare,
        &["config", "--worktree", "--unset", "checkout.workers"],
    );
    assert_eq!(manager.workers_config_at(&spare).await.len(), 2);
    let gone = project.repository.at("no such folder");
    assert!(manager.workers_config_at(&gone).await.is_empty());
    let refs = manager.worktrees.git().ref_reader(&manager.project_path);
    manager
        .switch_spare_to_new_branch(&spare, "mine", "main", &refs, &[])
        .await
        .unwrap();
    let tip = manager.finish_spare(&spare, "mine", "main").await;
    assert_eq!(tip.unwrap(), Some(newer.clone()));
    assert_ne!(start, newer);
    assert_eq!(head_of(&spare), newer);
    assert!(project.manager.local_branch_exists("mine").await);
    assert_eq!(
        git_in(&spare, &["config", "kangentic.baseBranch"]).trim(),
        "main"
    );
}

/// The spare is whole, at the commit the base had when it was asked for.
#[tokio::test]
async fn a_spare_is_kept_when_a_hook_moves_the_base_and_fails() {
    let project = Project::new().await;
    let start = head_of(&project.repository.path());
    let moves_the_base = "moved=$(git commit-tree -p HEAD -m moved 'HEAD^{tree}')\n\
                          git update-ref refs/heads/main \"$moved\"\nexit 1";
    write_hook(&project.repository, moves_the_base);
    let spare = project
        .manager
        .create_spare_checkout("spare_0a1b2c3d", "main", CreationOptions::default())
        .await
        .unwrap();
    assert_eq!(head_of(&spare), start);
    assert_ne!(head_of(&project.repository.path()), start);
}

fn setup(init_script: &str) -> WorktreeSetup {
    WorktreeSetup {
        copy_files: vec![".env".to_owned(), "shared".to_owned()],
        init_script: Some(init_script.to_owned()),
        ..WorktreeSetup::default()
    }
}

/// The scripts here only write a file, or end.
#[tokio::test]
async fn copies_then_links_then_runs_the_script() {
    let project = Project::new().await;
    project.repository.write(".env", "secret");
    project.repository.write("shared/deep/file.txt", "shared");
    project
        .repository
        .write("node_modules/package/index.js", "module");
    let tree = project.create(&task(5)).await.worktree_path;
    assert!(
        !project.repository.exists(&format!("{TREE}/.env")),
        "a creation copies nothing"
    );
    let phases = Mutex::new(Vec::new());
    let on_progress = |phase: &str| phases.lock().unwrap().push(phase.to_owned());
    let options = CreationOptions {
        on_progress: Some(&on_progress),
        ..CreationOptions::default()
    };
    let script = if Platform::current().is_windows() {
        "if exist .env if exist shared\\deep\\file.txt if exist node_modules\\package\\index.js echo yes> ran.txt"
    } else {
        "test -e .env && test -e shared/deep/file.txt && test -e node_modules/package/index.js && echo yes > ran.txt"
    };
    project
        .manager
        .set_up_worktree(&tree, &setup(script), options)
        .await
        .unwrap();
    assert!(project.repository.exists(&format!("{TREE}/ran.txt")));
    assert_eq!(*phases.lock().unwrap(), ["init-script"]);

    // An empty script is none, and the link is a setting.
    let mut second = task(6);
    second.id = "bbbb2222-0000-4000-8000-000000000000".to_owned();
    let tree = project.create(&second).await.worktree_path;
    let unlinked = WorktreeSetup {
        link_node_modules: Some(false),
        ..setup("  ")
    };
    project
        .manager
        .set_up_worktree(&tree, &unlinked, options)
        .await
        .unwrap();
    assert!(
        !project
            .repository
            .exists(".kangentic/worktrees/6/node_modules")
    );
    assert_eq!(phases.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_script_that_fails_fails_the_setup_and_says_how_it_ended() {
    let project = Project::new().await;
    let tree = project.create(&task(5)).await.worktree_path;
    let run = async |script: &str, signal: Option<&CancellationToken>| {
        let options = CreationOptions {
            signal,
            ..CreationOptions::default()
        };
        project
            .manager
            .run_worktree_init_script(&tree, Some(script), options)
            .await
    };
    let error = run("exit 3", None).await.unwrap_err();
    assert!(!error.is_abort());
    let WorktreeError::SetupScript(error) = error else {
        panic!("{error}");
    };
    assert_eq!(
        (error.end.exit_code, error.end.timed_out),
        (Some(3), Some(false))
    );

    let refused = "echo fatal: 'main' is already used by worktree at 'x' 1>&2 && exit 1";
    let error = run(refused, None).await.unwrap_err();
    assert!(matches!(error, WorktreeError::UserState(_)), "{error}");
}

/// Programs that start, say nothing and never end. They have no process, so there is none to end either.
#[derive(Default)]
struct Endless(Mutex<Vec<UnboundedSender<ChildEvent>>>);

impl Processes for Endless {
    fn spawn(&self, _command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        let (tells, events) = unbounded_channel();
        self.0.lock().unwrap().push(tells);
        Child {
            handle: Arc::new(WithoutProcess),
            events,
        }
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        Err(SignalError::NoSuchProcess)
    }
}

#[tokio::test(start_paused = true)]
async fn a_script_has_ten_minutes() {
    let programs = Arc::new(Endless::default());
    let disk = FaultyDisk::default();
    let fake = fake_worktrees_starting(programs.clone(), Platform::current(), disk);
    let folder = fake.host_folder("project");
    let manager = fake.worktrees.manager(&folder).await.unwrap();
    let started_at = Instant::now();
    let error = manager
        .run_worktree_init_script(&folder, Some("npm install"), CreationOptions::default())
        .await
        .unwrap_err();
    assert_eq!(started_at.elapsed().as_secs(), 600);
    assert!(
        error.to_string().contains("timeout after 600000ms"),
        "{error}"
    );
    assert_eq!(programs.0.lock().unwrap().len(), 1);
}

/// Its script would write a file, and never gets to.
#[tokio::test]
async fn an_abort_ends_the_setup_where_it_is() {
    let project = Project::new().await;
    project.repository.write(".env", "secret");
    project.repository.write("shared/file.txt", "shared");
    project
        .repository
        .write("node_modules/package/index.js", "module");
    let tree = project.create(&task(5)).await.worktree_path;
    let has = |file: &str| project.repository.exists(&format!("{TREE}/{file}"));
    let set_up = async |signal: &CancellationToken| {
        let options = CreationOptions {
            signal: Some(signal),
            ..CreationOptions::default()
        };
        let result = project
            .manager
            .set_up_worktree(&tree, &setup("echo no> ran.txt"), options)
            .await;
        assert!(result.unwrap_err().is_abort());
    };
    let before = CancellationToken::new();
    before.cancel();
    set_up(&before).await;
    assert!(!has(".env") && !has("node_modules"));

    let during_the_copy = CancellationToken::new();
    let cancel = during_the_copy.clone();
    project.disk.on("copyfile", ".env", move || cancel.cancel());
    set_up(&during_the_copy).await;
    assert!(!has("node_modules") && !has("ran.txt"));

    let during_the_link = CancellationToken::new();
    let cancel = during_the_link.clone();
    project
        .disk
        .on("symlink", "node_modules", move || cancel.cancel());
    set_up(&during_the_link).await;
    assert!(has("node_modules") && !has("ran.txt"));

    let error = WorktreeError::from(ScriptAbortedError);
    assert_eq!(
        error.to_string(),
        "Worktree creation was aborted during the post-worktree script"
    );
    let caught = crate::error::caught(&error);
    assert_eq!(caught.facts().error.name.as_deref(), Some("AbortError"));
}

#[tokio::test]
async fn only_a_list_with_a_folder_or_a_pattern_goes_to_the_worker() {
    let project = Project::new().await;
    project.repository.write(".env", "secret");
    project
        .repository
        .write(".claude/commands/deploy.md", "deploy");
    project.repository.write("odd[1].txt", "odd");
    project.repository.write("shared/file.txt", "shared");
    let needs = async |entries: &[&str]| {
        let entries: Vec<String> = entries.iter().map(|entry| (*entry).to_owned()).collect();
        project.manager.needs_copy_worker(&entries).await
    };
    assert!(
        !needs(&[
            ".env",
            "missing.txt",
            "../outside",
            ".claude/commands",
            "odd[1].txt"
        ])
        .await
    );
    assert!(needs(&[".env", "shared"]).await);
    assert!(needs(&["*.txt"]).await);
}

#[tokio::test]
async fn renames_a_branch_after_its_title() {
    let project = Project::new().await;
    project.repository.git(&["branch", BRANCH]);
    let rename = async |old: &str, title: &str| {
        project
            .manager
            .rename_branch("aaaa1111-0000", old, title)
            .await
    };
    assert_eq!(rename(BRANCH, "Fix the login").await, None);
    assert_eq!(
        rename(BRANCH, "New title").await.as_deref(),
        Some("new-title-aaaa1111")
    );
    assert_eq!(
        rename("new-title-aaaa1111", "!!!").await.as_deref(),
        Some("task-aaaa1111")
    );
    project.repository.git(&["branch", "taken-aaaa1111"]);
    assert_eq!(rename("task-aaaa1111", "Taken").await, None);
    assert_eq!(rename("gone", "Another").await, None);
    assert!(project.fake.reports.all().is_empty(), "those are answers");

    project
        .repository
        .write(".git/refs/heads/locked-aaaa1111.lock", "");
    assert_eq!(rename("task-aaaa1111", "Locked").await, None);
    let reports = project.fake.reports.all();
    assert!(reports[0].contains("stage=branch_rename"), "{reports:?}");
}

#[tokio::test]
async fn removes_a_branch_and_with_care_only_one_that_loses_nothing() {
    let project = Project::new().await;
    let branches = || {
        project
            .repository
            .git(&["branch", "--format=%(refname:short)"])
    };
    project.repository.git(&["branch", "plain"]);
    project.repository.git(&["checkout", "-q", "-b", "worked"]);
    project.repository.commit_file("work");
    project.repository.git(&["checkout", "-q", "main"]);
    let manager = &project.manager;
    assert!(manager.remove_branch_if_nothing_lost("plain").await);
    assert!(!manager.remove_branch_if_nothing_lost("worked").await);
    assert!(!manager.remove_branch_if_nothing_lost("gone").await);
    assert_eq!(branches(), "main\nworked\n");
    manager.remove_branch("worked").await;
    manager.remove_branch("gone").await;
    manager.remove_branch("main").await;
    assert_eq!(branches(), "main\n");
    assert!(project.fake.reports.all().is_empty());

    project.repository.git(&["branch", "held"]);
    project.repository.write(".git/refs/heads/held.lock", "");
    manager.remove_branch("held").await;
    let reports = project.fake.reports.all();
    assert!(reports[0].contains("stage=branch_remove"), "{reports:?}");
}

#[tokio::test]
async fn lists_origins_branches_then_the_ones_a_person_made_here() {
    let origin = Repository::new();
    origin.commit_file("first");
    origin.git(&["branch", "develop"]);
    let project = Project::of(origin.clone_here()).await;
    origin.git(&["checkout", "-q", "-b", "newest"]);
    std::fs::write(origin.at("newest.txt"), "newest").unwrap();
    origin.git(&["add", "-A"]);
    let later = [
        "-c",
        "user.name=Dev",
        "commit",
        "-q",
        "-m",
        "newest",
        "--date=2099-01-01T00:00:00Z",
    ];
    let committed = std::process::Command::new("git")
        .args(later)
        .current_dir(origin.path())
        .envs([
            ("GIT_COMMITTER_NAME", "Dev"),
            ("GIT_COMMITTER_EMAIL", "dev@example.com"),
            ("GIT_COMMITTER_DATE", "2099-01-01T00:00:00Z"),
        ])
        .status();
    assert!(committed.unwrap().success());
    project.repository.git(&["branch", "mine"]);
    project.repository.git(&["branch", "release-20260102"]);
    project.repository.git(&["branch", BRANCH]);
    project.repository.git(&["tag", "mine"]);
    let mut remote = project.manager.list_remote_branches().await.unwrap();
    assert_eq!(
        remote[0], "newest",
        "the last one somebody worked on is the first"
    );
    remote.sort();
    assert_eq!(
        remote,
        ["develop", "main", "newest"],
        "it fetched, and HEAD is no branch"
    );
    let choices = project.manager.list_branch_choices().await.unwrap();
    let mut only_here: Vec<_> = choices
        .iter()
        .filter(|choice| choice.local)
        .map(|choice| choice.name.as_str())
        .collect();
    only_here.sort_unstable();
    assert_eq!(only_here, ["mine", "release-20260102"]);
    assert!(choices.iter().take(3).all(|choice| !choice.local));

    // One that went on origin goes here too, and without a network the known ones do.
    origin.git(&["branch", "-D", "develop"]);
    assert_eq!(
        project.manager.list_remote_branches().await.unwrap().len(),
        2
    );
    project
        .repository
        .git(&["remote", "set-url", "origin", "gone"]);
    assert_eq!(
        project.manager.list_remote_branches().await.unwrap().len(),
        2
    );
}

#[tokio::test]
async fn changes_the_branch_of_the_project_only_when_no_file_is_changed() {
    let project = Project::new().await;
    project.repository.git(&["branch", "work"]);
    let check_out = async |branch: &str| {
        let result = project.manager.checkout_branch(branch).await;
        result.map_err(|error| error.to_string())
    };
    let current = || {
        project
            .repository
            .git(&["rev-parse", "--abbrev-ref", "HEAD"])
            .trim()
            .to_owned()
    };
    project.repository.write("new.txt", "untracked");
    check_out("work").await.unwrap();
    check_out("work").await.unwrap();
    assert_eq!(current(), "work");
    check_out("gone").await.unwrap_err();
    project.repository.git(&["checkout", "-q", "--detach"]);
    check_out("main").await.unwrap();

    project.repository.write("first.txt", "changed");
    for is_staged in [false, true] {
        if is_staged {
            project.repository.git(&["add", "first.txt"]);
        }
        assert_eq!(
            check_out("main").await.unwrap_err(),
            "Cannot start work on 'main': the main repo has uncommitted changes. Commit or stash them, or enable \
             worktree mode for this task."
        );
        assert_eq!(
            check_out("work").await.unwrap_err(),
            "Cannot switch to branch 'work': you have uncommitted changes. Commit or stash your changes, or \
             enable worktree mode for this task."
        );
    }
    assert_eq!(current(), "main");
}

#[tokio::test]
async fn lists_the_worktrees_and_finds_the_one_with_a_branch() {
    let project = Project::new().await;
    project.create(&task(5)).await;
    let manager = &project.manager;
    let same = |left: &str, right: &str| {
        kangentic_agent_common::shared::paths::is_same_path(left, right, Platform::current())
    };
    let paths = manager.list_worktrees().await.unwrap();
    assert!(
        paths.len() == 2
            && same(&paths[0], &project.repository.path())
            && same(&paths[1], &project.tree())
    );
    let holder = manager.find_worktree_holding_branch(BRANCH).await.unwrap();
    assert!(same(&holder.unwrap(), &project.tree()));
    assert_eq!(
        manager
            .find_worktree_holding_branch("nowhere")
            .await
            .unwrap(),
        None
    );
    std::fs::remove_dir_all(project.tree()).unwrap();
    manager.prune_worktrees().await.unwrap();
    assert_eq!(manager.list_worktrees().await.unwrap().len(), 1);
}

#[tokio::test]
async fn links_the_folders_of_the_setup_and_copies_none_of_them() {
    let project = Project::new().await;
    // Only a folder git ignores is linked.
    project.repository.write(".git/info/exclude", "datasets\n");
    project.repository.write("datasets/big.bin", "big");
    project.repository.write(".env", "secret");
    let tree = project.create(&task(5)).await.worktree_path;
    let linked = WorktreeSetup {
        copy_files: vec![".env".to_owned(), "datasets".to_owned()],
        link_folders: vec!["datasets".to_owned()],
        ..WorktreeSetup::default()
    };
    project
        .manager
        .set_up_worktree(&tree, &linked, CreationOptions::default())
        .await
        .unwrap();
    let folder = std::fs::symlink_metadata(format!("{tree}/datasets")).unwrap();
    assert!(folder.file_type().is_symlink());
    assert!(project.repository.exists(&format!("{TREE}/.env")));
    let copied = project.disk.calls("copyfile");
    assert!(
        !copied.iter().any(|path| path.ends_with("big.bin")),
        "{copied:?}"
    );
}

#[tokio::test]
async fn a_setting_without_a_base_means_main() {
    let project = Project::new().await;
    let made = project
        .manager
        .ensure_worktree(&task(5), &config(true, ""), CreationOptions::default())
        .await;
    assert_eq!(created(made.unwrap()).base_branch.as_deref(), Some("main"));
}

/// The folder of the task's worktree is gone, and git will not forget it.
#[tokio::test]
async fn a_prune_that_fails_before_a_worktree_is_made_again_ends_nothing() {
    let remote = ScriptedRemote::playing(|line| {
        if line.contains("worktree prune") || line.contains("--get checkout.workers") {
            Said::Refuses
        } else {
            Said::Prints(String::new())
        }
    });
    let fake = fake_worktrees_at_host(&remote);
    let manager = fake
        .worktrees
        .manager(&fake.host_folder("project"))
        .await
        .unwrap();
    let mut again = task(5);
    again.worktree_path = Some("gone".to_owned());
    // No folder comes of a git that is played, so what follows the add does not matter here.
    let _ = manager
        .create_worktree(&again, "main", None, CreationOptions::default())
        .await;
    let asked = remote.asked();
    let place = |command: &str| {
        asked
            .iter()
            .position(|line| line.contains(command))
            .unwrap()
    };
    assert!(place("worktree prune") < place("worktree add"), "{asked:?}");
}

/// A project in which git still knows a worktree at the path of [`task`] 5, on another branch. Its folder is gone.
async fn project_with_a_stale_registration() -> Project {
    let project = Project::new().await;
    let tree = project.tree();
    let add = [
        "worktree",
        "add",
        "-q",
        "-b",
        "held-by-nobody",
        &tree,
        "main",
    ];
    project.repository.git(&add);
    std::fs::remove_dir_all(project.tree()).unwrap();
    project
}

/// The task's row holds no path, as after a move to Done, so nothing prunes before the add.
#[tokio::test]
async fn a_path_that_git_still_has_registered_is_cleared_and_the_branch_keeps_its_commits() {
    let project = Project::new().await;
    let first = project.create(&task(5)).await;
    std::fs::write(project.repository.at(&format!("{TREE}/done.txt")), "done").unwrap();
    git_in(&first.worktree_path, &["add", "-A"]);
    git_in(&first.worktree_path, &["commit", "-q", "-m", "done"]);
    let tip = head_of(&first.worktree_path);
    std::fs::remove_dir_all(&first.worktree_path).unwrap();
    let log = Log::listen();

    let same = task(5);
    let again =
        project
            .manager
            .create_worktree(&same, "main", Some(BRANCH), CreationOptions::default());
    let second = again.await.unwrap();

    assert_eq!(second.worktree_path, first.worktree_path);
    assert_eq!(head_of(&second.worktree_path), tip);
    let branch = git_in(&second.worktree_path, &["branch", "--show-current"]);
    assert_eq!(branch.trim(), BRANCH);
    // The branch was there before, so nobody knows where it was cut.
    assert_eq!(second.base_branch, None);
    log.assert_has(&format!(
        "INFO [WORKTREE] Cleared a stale registration at {}; adding it again",
        project.tree()
    ));
}

/// The refused `worktree add -b` has made the branch already, and a second `-b` would fail on it.
#[tokio::test]
async fn a_new_branch_on_a_registered_path_still_says_where_it_was_cut() {
    let project = project_with_a_stale_registration().await;
    let made = project.create(&task(5)).await;
    let branch = git_in(&made.worktree_path, &["branch", "--show-current"]);
    assert_eq!(branch.trim(), BRANCH);
    assert_eq!(made.base_branch.as_deref(), Some("main"));
    assert_eq!(
        made.fork_point_sha,
        Some(head_of(&project.repository.path()))
    );
}

#[tokio::test]
async fn a_worktree_that_somebody_locked_stays_and_the_start_fails_with_the_words_of_git() {
    let project = Project::new().await;
    let tree = project.tree();
    let git = |args: &[&str]| project.repository.git(args);
    git(&["worktree", "add", "-q", "-b", "on-a-drive", &tree, "main"]);
    git(&["worktree", "lock", &tree]);
    std::fs::remove_dir_all(&tree).unwrap();
    let error = project.ensure(&task(5)).await.unwrap_err().to_string();
    assert!(error.contains("missing but locked worktree"), "{error}");
    let listed = git(&["worktree", "list", "--porcelain"]);
    assert!(listed.contains("refs/heads/on-a-drive"), "{listed}");
}

/// Of two failures the start names the first, which says what is wrong.
#[tokio::test]
async fn a_prune_that_fails_after_a_refused_add_leaves_the_refusal_of_the_add() {
    let project = project_with_a_stale_registration().await;
    let programs = Programs::without(|line| line.contains("worktree prune"));
    let fake = fake_worktrees_starting(programs, Platform::current(), FaultyDisk::default());
    let manager = fake.worktrees.manager(&project.repository.path()).await;
    let log = Log::listen();
    let made = manager
        .unwrap()
        .ensure_worktree(&task(5), &config(true, "main"), CreationOptions::default())
        .await;
    let error = made.unwrap_err().to_string();
    assert!(
        error.contains("missing but already registered worktree"),
        "{error}"
    );
    log.assert_has(&format!(
        "WARN [WORKTREE] prune of the stale registration at {} failed: spawn git ENOENT",
        project.tree()
    ));
}

/// So a start without trouble costs no process more, and the registrations of other tasks stay.
#[tokio::test]
async fn a_first_creation_prunes_nothing() {
    let project = project_with_a_stale_registration().await;
    project.create(&task(6)).await;
    let listed = project.repository.git(&["worktree", "list", "--porcelain"]);
    assert!(listed.contains("prunable"), "{listed}");
}

/// Git runs nothing until the license is accepted. Here and on a host its words come in the message of the run.
#[tokio::test]
async fn a_branch_that_stays_for_want_of_the_license_of_xcode_is_not_reported() {
    const LICENSE: &str = "You have not agreed to the Xcode license agreements. Please run 'sudo xcodebuild -license'.";
    let project = Project::new().await;
    for (words, reported) in [(LICENSE, 0), ("xcode-select: something else", 1)] {
        let programs = Programs::playing(move |line| {
            line.contains("branch -D")
                .then_some(Played::Refuses(69, words))
        });
        let here = fake_worktrees_starting(programs, Platform::current(), FaultyDisk::default());
        let manager = here.worktrees.manager(&project.repository.path()).await;
        manager.unwrap().remove_branch("any").await;
        assert_eq!(here.reports.all().len(), reported, "{words}");

        let remote = ScriptedRemote::playing(move |_| Said::RefusesWith(69, words));
        let host = fake_worktrees_at_host(&remote);
        let manager = host.worktrees.manager(&host.host_folder("project")).await;
        manager.unwrap().remove_branch("any").await;
        assert!(remote.asked().last().unwrap().contains("branch -D any"));
        assert_eq!(host.reports.all().len(), reported, "{words}");
    }
}

#[tokio::test]
async fn a_branch_whose_commits_a_tag_or_origin_keeps_loses_nothing() {
    let project = Project::new().await;
    let work_on = |branch: &str| {
        project
            .repository
            .git(&["checkout", "-q", "-b", branch, "main"]);
        let commit = project.repository.commit_file(branch);
        project.repository.git(&["checkout", "-q", "main"]);
        commit
    };
    work_on("tagged");
    project.repository.git(&["tag", "v1", "tagged"]);
    let pushed = work_on("pushed");
    project
        .repository
        .git(&["update-ref", "refs/remotes/origin/pushed", &pushed]);
    // Its last commit is only here.
    let half = work_on("half");
    project
        .repository
        .git(&["update-ref", "refs/remotes/origin/half", &half]);
    project.repository.git(&["checkout", "-q", "half"]);
    project.repository.commit_file("not pushed");
    project.repository.git(&["checkout", "-q", "main"]);
    for (branch, is_removed) in [("tagged", true), ("pushed", true), ("half", false)] {
        let removed = project.manager.remove_branch_if_nothing_lost(branch).await;
        assert_eq!(removed, is_removed, "{branch}");
        assert_eq!(
            project.manager.local_branch_exists(branch).await,
            !is_removed
        );
    }
}

/// This clone is told to fetch another branch only, so origin's never lands here.
#[tokio::test]
async fn a_fetch_that_brings_no_branch_of_origin_leaves_the_start_that_was_checked() {
    let origin = Repository::new();
    origin.commit_file("first");
    origin.git(&["branch", "develop"]);
    let clone = origin.clone_here();
    let only_main = "+refs/heads/main:refs/remotes/origin/main";
    clone.git(&["config", "remote.origin.fetch", only_main]);
    clone.git(&["update-ref", "-d", "refs/remotes/origin/develop"]);
    clone.git(&["branch", "develop"]);
    let project = Project::of(clone).await;
    let options = CreationOptions {
        verified_start_point: Some("develop"),
        ..CreationOptions::default()
    };
    let start = project
        .manager
        .resolve_creation_start_point("develop", options);
    assert_eq!(start.await.unwrap(), "develop");
    let refs = project
        .repository
        .git(&["for-each-ref", "--format=%(refname)"]);
    assert!(!refs.contains("origin/develop"), "{refs}");
}

#[cfg(windows)]
#[tokio::test]
async fn git_takes_long_file_names_in_a_new_worktree() {
    let project = Project::new().await;
    let settings = |folder: &str| git_in(folder, &["config", "--local", "--list"]);
    assert!(!settings(&project.repository.path()).contains("core.longpaths"));
    project.create(&task(5)).await;
    assert!(settings(&project.tree()).contains("core.longpaths=true"));
}

/// The clock goes on before the shell starts, and an abort then keeps it from starting at all.
#[tokio::test]
async fn tells_every_half_minute_that_the_script_runs_until_it_is_called_off() {
    let project = Project::new().await;
    let tree = project.create(&task(5)).await.worktree_path;
    for is_called_off in [false, true] {
        let phases = Mutex::new(Vec::new());
        let on_progress = |phase: &str| {
            let mut phases = phases.lock().unwrap();
            phases.push(phase.to_owned());
            if phases.len() == 2 {
                project.repository.write(&format!("{TREE}/told.txt"), "");
            }
        };
        let signal = CancellationToken::new();
        let options = CreationOptions {
            on_progress: Some(&on_progress),
            signal: Some(&signal),
            ..CreationOptions::default()
        };
        // A shell of Linux or macOS can be done before the clock goes on, so there it waits to be told.
        let script = if cfg!(windows) {
            "echo yes> ran.txt".to_owned()
        } else {
            format!("{}; echo yes> ran.txt", waits_until("[ -e told.txt ]"))
        };
        let run = project
            .manager
            .run_worktree_init_script(&tree, Some(&script), options);
        let (ran, ()) = tokio::join!(run, async {
            assert!(project.fake.worktrees.is_any_init_script_running());
            if is_called_off {
                signal.cancel();
            }
            tokio::time::pause();
            tokio::time::advance(INIT_SCRIPT_PROGRESS_HEARTBEAT).await;
            tokio::time::resume();
        });
        let ran_file = format!("{TREE}/ran.txt");
        if is_called_off {
            let error = ran.unwrap_err();
            assert!(error.is_abort());
            assert_eq!(
                error.to_string(),
                "Worktree creation was aborted during the post-worktree script"
            );
            assert_eq!(*phases.lock().unwrap(), ["init-script"]);
            assert!(!project.repository.exists(&ran_file));
        } else {
            ran.unwrap();
            assert_eq!(*phases.lock().unwrap(), ["init-script", "init-script"]);
            std::fs::remove_file(project.repository.at(&ran_file)).unwrap();
        }
    }
}

/// The one line that starts with this.
fn line_of(log: &Log, start: &str) -> String {
    let lines = log.take();
    let found: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with(start))
        .collect();
    assert_eq!(found.len(), 1, "{lines:#?}");
    found[0].clone()
}

#[tokio::test]
async fn a_branch_that_cannot_be_moved_stays_where_it_is() {
    let project = Project::new().await;
    let (manager, repository) = (&project.manager, &project.repository);
    repository.git(&["branch", "mine"]);
    let before = repository.git(&["rev-parse", "mine"]);
    repository.commit_file("second");
    let refs = manager.worktrees.git().ref_reader(&manager.project_path);
    let tip = || repository.git(&["rev-parse", "mine"]);

    manager.point_branch_at("mine", "nowhere", &refs).await;
    assert_eq!(tip(), before, "there is no such start");

    repository.write(".git/refs/heads/mine.lock", "");
    let log = Log::listen();
    manager.point_branch_at("mine", "main", &refs).await;
    line_of(&log, "WARN [WORKTREE] could not move mine to main: ");
    assert_eq!(tip(), before, "another git holds the branch");

    std::fs::remove_file(repository.at(".git/refs/heads/mine.lock")).unwrap();
    manager.point_branch_at("mine", "main", &refs).await;
    assert_eq!(tip(), repository.git(&["rev-parse", "main"]));
}

#[tokio::test]
async fn a_worktree_that_cannot_leave_its_branch_is_only_noted() {
    let project = Project::new().await;
    let tree = project.create(&task(5)).await.worktree_path;
    let branch = || {
        git_in(&tree, &["branch", "--show-current"])
            .trim()
            .to_owned()
    };
    project.manager.take_off_branch(&tree, "another").await;
    assert_eq!(
        branch(),
        BRANCH,
        "it is on another branch than the one to go"
    );

    project.repository.write(".git/worktrees/5/HEAD.lock", "");
    let log = Log::listen();
    project.manager.take_off_branch(&tree, BRANCH).await;
    let start = format!("WARN [WORKTREE] could not take {tree} off {BRANCH}: ");
    line_of(&log, &start);
    assert_eq!(branch(), BRANCH);

    std::fs::remove_file(project.repository.at(".git/worktrees/5/HEAD.lock")).unwrap();
    project.manager.take_off_branch(&tree, BRANCH).await;
    assert_eq!(branch(), "");
}

/// The branch is on origin alone, and came there after the last fetch.
#[tokio::test]
async fn a_base_nobody_here_knew_comes_with_the_fetch() {
    let origin = Repository::new();
    origin.commit_file("first");
    let clone = origin.clone_here();
    origin.git(&["switch", "-q", "-c", "late"]);
    let tip = origin.commit_file("on late");
    let project = Project::of(clone).await;
    let start = project
        .manager
        .resolve_creation_start_point("late", CreationOptions::default())
        .await
        .unwrap();
    assert_eq!(start, "origin/late");
    let here = project.repository.git(&["rev-parse", "origin/late"]);
    assert_eq!(here.trim(), tip);
}

/// A task that needs no worktree hears that at once, unless a job before it may switch the project's branch.
#[tokio::test]
async fn a_start_without_a_worktree_waits_only_for_a_switch_of_the_branch() {
    let project = Project::new().await;
    let (manager, first_task) = (&project.manager, task(5));
    assert_eq!(manager.skip_out_of_turn(&first_task, true).await, None);
    let skip = manager.skip_out_of_turn(&first_task, false).await;
    assert_eq!(
        skip,
        Some(WorktreeSkip::Because(WorktreeSkipReason::Disabled))
    );

    let (go, waits) = tokio::sync::oneshot::channel::<()>();
    let options = GitLockOptions::labeled("checkout-branch:1");
    let switching = manager.with_lock(options, || async {
        let _ = waits.await;
        Ok::<_, WorktreeError>(())
    });
    assert_eq!(manager.skip_out_of_turn(&first_task, false).await, None);
    go.send(()).unwrap();
    switching.await.unwrap();
    let skip = manager.skip_out_of_turn(&first_task, false).await;
    assert_eq!(
        skip,
        Some(WorktreeSkip::Because(WorktreeSkipReason::Disabled))
    );

    // One that has its worktree already takes its turn, because its folder may be gone by then.
    let tree = project.create(&first_task).await.worktree_path;
    let mut placed = task(5);
    placed.worktree_path = Some(tree);
    assert_eq!(manager.skip_out_of_turn(&placed, true).await, None);
}

/// Only the start of a program has an end to tell of.
#[tokio::test]
async fn an_answer_of_git_is_no_end_of_a_script() {
    let project = Project::new().await;
    let git = &project.manager.git;
    let error = git.raw(&["switch", "nowhere"]).await.unwrap_err();
    let end = script_end_of(&error);
    assert!(end.code.is_none() && end.exit_code.is_none() && end.signal.is_none());
    assert_eq!(end.timed_out, None);
}
