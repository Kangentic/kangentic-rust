//! The git actions with a real git, each in a temp folder of its own. A remote is a second folder.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use kangentic_shared_types::{GitDiscardFileInput, GitDraftInput, GitStageFilesInput};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{BoardWorld, GitActionFailure, GitActions, ResolvedGitTarget, StepOutcome};
use super::{actions_of, at, read, work_of};
use crate::test_support::real_git;

/// A blank, a quote and letters outside ASCII.
const NAME: &str = "it's a größe 日本.txt";

/// A repository on the branch `main`. Its folder goes with it.
struct Repository(TempDir);

impl Repository {
    /// `args` make it: an `init` or a `clone`.
    fn made_by(args: &[&str]) -> Self {
        let repository = Self(
            tempfile::Builder::new()
                .prefix("pr-git-")
                .tempdir()
                .unwrap(),
        );
        repository.git(args);
        for (name, value) in [
            ("user.email", "dev@example.com"),
            ("user.name", "Dev"),
            ("core.autocrlf", "false"),
            ("commit.gpgsign", "false"),
            ("gpg.format", "openpgp"),
        ] {
            repository.git(&["config", name, value]);
        }
        repository
    }

    fn new() -> Self {
        Self::made_by(&["init", "-q", "-b", "main"])
    }

    fn clone_of(origin: &Self) -> Self {
        Self::made_by(&["clone", "-q", &origin.path(), "."])
    }

    fn path(&self) -> String {
        self.0.path().to_str().unwrap().to_owned()
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::create_dir_all(self.at(name).parent().unwrap()).unwrap();
        std::fs::write(self.at(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.at(name)).unwrap()
    }

    /// Runs git here, and gives what it printed.
    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(self.0.path())
            .output()
            .unwrap();
        let complaint = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {complaint}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// Commits a file with this text, and gives the id of the commit.
    fn commit(&self, name: &str, text: &str) -> String {
        self.write(name, text);
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", text]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    /// The names of what is staged, each with a zero byte after it.
    fn staged(&self) -> String {
        self.git(&["diff", "--cached", "--name-only", "-z"])
    }
}

/// The git actions of a terminal in a checkout.
struct Stand {
    /// The folder of the messages goes with it.
    _world: Arc<BoardWorld>,
    actions: GitActions,
    checkout: Repository,
}

impl Stand {
    fn new(checkout: Repository) -> Self {
        let (world, actions) = actions_of(&json!({ "tasks": [] }), real_git());
        Self {
            _world: world,
            actions,
            checkout,
        }
    }

    fn target(&self) -> ResolvedGitTarget {
        at(&self.actions, &self.checkout.path(), None)
    }

    async fn stage(&self, name: &str, staged: bool) -> Result<(), String> {
        let input: GitStageFilesInput = read(json!({ "paths": [name], "staged": staged }));
        let target = self.target();
        let done = self.actions.stage_files_in_target(&target, &input);
        done.await.map_err(|error| error.to_string())
    }

    /// What git calls the file as it is now.
    async fn snapshot(&self, name: &str) -> Option<String> {
        let target = self.target();
        let snapshot = self.actions.snapshot_file_in_target(&target, name);
        snapshot.await.unwrap().object_id
    }

    async fn discard(&self, name: &str, seen: Option<String>) -> Result<(), String> {
        let input: GitDiscardFileInput = read(json!({ "path": name, "expectedObjectId": seen }));
        let target = self.target();
        let done = self.actions.discard_file_in_target(&target, &input);
        done.await.map_err(|error| error.to_string())
    }

    async fn commit(&self, message: &str) -> StepOutcome {
        let (folder, work) = (self.checkout.path(), work_of(&json!({})));
        let committed = self.actions.commit_changes(&folder, &work, message);
        committed.await.unwrap()
    }

    async fn push(&self, work: Value) -> StepOutcome {
        let (folder, work) = (self.checkout.path(), work_of(&work));
        let pushed = self.actions.push_commits(&folder, &work);
        pushed.await.unwrap()
    }

    /// Pulls this commit of the branch `topic` of `origin`, or of the branch it is told.
    async fn pull(&self, sha: &str, branch: &str) -> StepOutcome {
        let work = work_of(&json!({ "pushTarget": branch, "pullRequestHeadSha": sha }));
        let folder = self.checkout.path();
        let pulled = self
            .actions
            .pull_pull_request_head(&folder, &work, || Ok(()));
        pulled.await.unwrap()
    }
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn stages_and_unstages_a_real_file() {
    let stand = Stand::new(Repository::new());
    let checkout = &stand.checkout;
    let lock = checkout.at(".git/index.lock");
    // Before the first commit, and after it.
    for text in ["first", "second"] {
        checkout.write(NAME, text);
        stand.stage(NAME, true).await.unwrap();
        assert_eq!(checkout.staged(), format!("{NAME}\0"));

        std::fs::write(&lock, "").unwrap();
        for staged in [true, false] {
            let refusal = stand.stage(NAME, staged).await.unwrap_err();
            assert!(refusal.contains("index.lock"), "{refusal}");
        }
        std::fs::remove_file(&lock).unwrap();

        stand.stage(NAME, false).await.unwrap();
        assert_eq!(checkout.staged(), "");
        assert_eq!(checkout.read(NAME), text);
        checkout.commit(NAME, text);
    }
    let refusal = stand.stage("no such file.txt", true).await.unwrap_err();
    assert!(refusal.contains("did not match any files"), "{refusal}");
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn discards_the_real_file_that_is_named_and_no_other() {
    let stand = Stand::new(Repository::new());
    let checkout = &stand.checkout;
    // As a pattern, the first of these names the second.
    let names = ["[a].txt", "a.txt", NAME];
    for name in names {
        checkout.write(name, "kept");
    }
    checkout.commit(NAME, "kept");
    for name in names {
        checkout.write(name, "changed");
    }
    let seen = stand.snapshot("[a].txt").await;
    assert_eq!(seen, Some(checkout.git(&["hash-object", "a.txt"])));
    stand.discard("[a].txt", seen.clone()).await.unwrap();
    assert_eq!(
        names.map(|name| checkout.read(name)),
        ["kept", "changed", "changed"]
    );

    // Git refuses, and the file stays.
    let lock = checkout.at(".git/index.lock");
    std::fs::write(&lock, "").unwrap();
    let refusal = stand.discard(NAME, seen.clone()).await.unwrap_err();
    assert!(refusal.contains("index.lock"), "{refusal}");
    assert_eq!(checkout.read(NAME), "changed");
    std::fs::remove_file(&lock).unwrap();
    stand.discard(NAME, seen).await.unwrap();
    assert_eq!(checkout.read(NAME), "kept");

    // Git does not know these.
    let new = names.map(|name| format!("new/{name}"));
    for name in &new {
        checkout.write(name, "mine");
    }
    let seen = stand.snapshot(&new[0]).await;
    checkout.write(&new[2], "newer");
    let refusal = stand.discard(&new[2], seen.clone()).await.unwrap_err();
    assert!(refusal.contains("changed since it was shown"), "{refusal}");
    stand.discard(&new[0], seen).await.unwrap();
    let stays = new.each_ref().map(|name| checkout.at(name).exists());
    assert_eq!(stays, [false, true, true]);
    assert_eq!(stand.snapshot(&new[0]).await, None);
    let last = stand.snapshot(&new[2]).await;
    stand.discard(&new[2], last).await.unwrap();
    assert!(!checkout.at(&new[2]).exists());
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn commits_with_the_message_as_it_was_written() {
    let stand = Stand::new(Repository::new());
    let checkout = &stand.checkout;
    let no_program = checkout.at("no such program");
    checkout.git(&["config", "gpg.program", no_program.to_str().unwrap()]);
    let message = "feat: it's \"größe\" 日本\n\n$(id) `x` %PATH% \\\n  - the last line";
    // Before the first commit, and after it.
    for text in ["first", "second"] {
        checkout.write(NAME, text);
        checkout.git(&["config", "commit.gpgsign", "true"]);
        let failure = stand.commit(message).await;
        assert!(failure.is_some(), "it could not be signed");
        assert_eq!(checkout.staged(), "", "nothing was staged before");
        assert_eq!(checkout.read(NAME), text);

        checkout.git(&["config", "commit.gpgsign", "false"]);
        assert_eq!(stand.commit(message).await, None);
        assert_eq!(checkout.git(&["log", "-1", "--format=%B"]), message);
        assert_eq!(checkout.git(&["status", "--porcelain"]), "");
    }
    assert_eq!(checkout.git(&["rev-list", "--count", "HEAD"]), "2");
}

// runs-here: it starts only git, in repositories of its own, one a clone of the other.
#[tokio::test]
async fn pulls_a_real_branch_forward_and_never_merges() {
    let origin = Repository::new();
    origin.commit("base.txt", "base");
    let stand = Stand::new(Repository::clone_of(&origin));
    let checkout = &stand.checkout;
    origin.git(&["checkout", "-q", "-b", "topic"]);
    let newest = origin.commit(NAME, "theirs");

    let gone = stand.pull(&newest, "no-such-branch").await;
    let Some(GitActionFailure::User { message, .. }) = gone else {
        panic!("{gone:?}");
    };
    assert!(message.contains("couldn't find remote ref"), "{message}");

    assert_eq!(stand.pull(&newest, "topic").await, None);
    assert_eq!(
        (checkout.head(), checkout.read(NAME)),
        (newest, "theirs".to_owned())
    );

    let mine = checkout.commit("mine.txt", "mine");
    let other = origin.commit("other.txt", "other");
    let apart = stand.pull(&other, "topic").await;
    let Some(GitActionFailure::Agent { output, .. }) = apart else {
        panic!("{apart:?}");
    };
    assert!(output.contains("fast-forward"), "{output}");
    assert_eq!(checkout.head(), mine);
}

// runs-here: it starts only git, in repositories of its own. The remote is a folder.
#[tokio::test]
async fn pushes_to_a_real_remote_and_leaves_what_others_pushed() {
    let origin = Repository::made_by(&["init", "-q", "--bare", "-b", "main"]);
    let checkout = Repository::new();
    checkout.git(&["remote", "add", "origin", &origin.path()]);
    let stand = Stand::new(checkout);
    let checkout = &stand.checkout;
    let on_origin = || origin.git(&["rev-parse", "refs/heads/work"]);

    let first = checkout.commit(NAME, "first");
    assert_eq!(stand.push(json!({})).await, None);
    assert_eq!(on_origin(), first);
    let upstream = ["rev-parse", "--abbrev-ref", "@{upstream}"];
    assert_eq!(checkout.git(&upstream), "origin/work");

    let other = Repository::clone_of(&origin);
    other.git(&["checkout", "-q", "work"]);
    let theirs = other.commit("theirs.txt", "theirs");
    other.git(&["push", "-q", "origin", "work"]);
    checkout.commit(NAME, "second");
    let refused = stand.push(json!({ "pushTarget": "work" })).await;
    assert!(refused.is_some(), "it would throw away what others pushed");
    assert_eq!(on_origin(), theirs);
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn reads_real_changes_for_a_draft() {
    let stand = Stand::new(Repository::new());
    let (actions, checkout) = (&stand.actions, &stand.checkout);
    let folder = checkout.path();
    // With no commit there is nothing to compare with, and the new file is named all the same.
    checkout.write(NAME, "one\n");
    let new = actions.read_commit_diff(&folder, false).await.unwrap();
    assert!(new.contains(&format!("New files:\n{NAME}")), "{new}");
    checkout.git(&["add", "-A"]);
    let staged = actions.read_commit_diff(&folder, true).await.unwrap();
    assert!(staged.contains("+one"), "{staged}");

    checkout.commit("base.txt", "größe: the base");
    checkout.git(&["checkout", "-q", "-b", "task"]);
    checkout.commit(NAME, "feat: it's größer");
    let range = actions.read_base_range(&folder, "main").await.unwrap();
    assert_eq!(range.commits, "feat: it's größer");
    assert!(range.diff.contains("+feat: it's größer"), "{}", range.diff);
    let nothing = actions.read_base_range(&folder, "no such").await.unwrap();
    assert_eq!(
        (nothing.commits, nothing.diff),
        (String::new(), String::new())
    );

    checkout.write("base.txt", "changed");
    let input: GitDraftInput = read(json!({ "kind": "commit-message" }));
    let target = stand.target();
    let prompt = actions.draft_prompt(&target, &input, false);
    let prompt = prompt.await.unwrap().unwrap();
    for part in ["+changed", "feat: it's größer", "größe: the base"] {
        assert!(prompt.contains(part), "{part} is not in {prompt}");
    }
}
