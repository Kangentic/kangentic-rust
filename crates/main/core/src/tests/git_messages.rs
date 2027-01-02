//! The messages about git, asked by a window, against a real repository in a test project.

use std::path::PathBuf;
use std::process::Command;

use kangentic_agent_common::process::{ChildEvent, Processes, SpawnOptions, SystemProcesses};
use kangentic_shared_types::{
    GitActionResult, GitDiffStatus, GitResolveRefFailure, GitResolveRefResult,
};

use super::*;
use crate::paths::plain;
use kangentic_git_worktrees::git::only_git::OnlyGit;

/// No maintenance, because a newer git prunes worktrees behind a commit, and takes one that is only
/// half made.
const SETTINGS: &str = "[user]\n\temail = dev@example.com\n\tname = Dev\n\
                        [core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n\
                        [maintenance]\n\tauto = false\n";

/// Runs git beside the app, and gives what it printed.
pub fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    let complaint = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {complaint}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A repository with one commit on `main`, pushed to a remote beside it. Then one file changed and one is new.
pub fn fill_repository(project: &Path) {
    let remote = project.with_file_name("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "-q", "--bare", "-b", "main"]);
    git(project, &["init", "-q", "-b", "main"]);
    let config = project.join(".git").join("config");
    let before = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("{before}{SETTINGS}")).unwrap();
    std::fs::write(
        project.join(".git").join("info").join("exclude"),
        ".kangentic/\nkangentic.json\n",
    )
    .unwrap();
    std::fs::write(project.join("changed.txt"), "one\n").unwrap();
    git(project, &["add", "changed.txt"]);
    git(project, &["commit", "-q", "-m", "first"]);
    git(
        project,
        &["remote", "add", "origin", &remote.display().to_string()],
    );
    git(project, &["push", "-q", "-u", "origin", "main"]);
    std::fs::write(project.join("changed.txt"), "two\n").unwrap();
    std::fs::write(project.join("new.txt"), "new\n").unwrap();
}

impl Desktop {
    /// What the start of the task's agent does: a worktree on a branch of its own.
    pub async fn give_worktree(&self, task: &Task, project: &Path) -> PathBuf {
        let folder = project.join(".kangentic").join("worktrees").join("work");
        let path = folder.display().to_string();
        git(
            project,
            &["worktree", "add", "-q", "-b", "work", &path, "main"],
        );
        let id = task.id.clone();
        let write = move |desk: &Desk| {
            let sql = "UPDATE tasks SET worktree_path = ?1, branch_name = 'work' WHERE id = ?2";
            let changed = desk
                .project(None)?
                .database()
                .execute(sql, [&path, &id])
                .unwrap();
            assert_eq!(changed, 1);
            Ok(())
        };
        self.desk.ask(write).await.unwrap();
        folder
    }

    /// Runs `work` with a window that is connected to the whole core.
    pub async fn with_window(&self, work: impl AsyncFnOnce(Window)) {
        let claim = claim(&self.guard, Role::Core).unwrap();
        let works = async { work(Window::connect(&self.guard, Role::Core).await.unwrap()).await };
        tokio::select! {
            ended = serve(claim, &self.desk, "this build".to_owned()) => panic!("the core ended: {ended:?}"),
            done = tokio::time::timeout(Duration::from_mins(5), works) => done.unwrap(),
        }
    }
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn git_reaches_a_remote_folder_only_inside_the_test_projects() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(&folder.path().join("data")).unwrap();
    let project = plain(&guard.test_projects_dir().join("sample"));
    std::fs::create_dir_all(&project).unwrap();
    fill_repository(&project);
    let outside = folder.path().join("outside.git");
    std::fs::rename(project.with_file_name("remote.git"), &outside).unwrap();
    git(
        &outside,
        &[
            "clone",
            "-q",
            "--bare",
            ".",
            &project.with_file_name("inside.git").display().to_string(),
        ],
    );

    let programs = OnlyGit::new(
        guard,
        folder.path().join("texts"),
        Arc::new(SystemProcesses),
    );
    let fetches = async |remote: &Path| {
        git(
            &project,
            &["remote", "set-url", "origin", &remote.display().to_string()],
        );
        let options = SpawnOptions {
            cwd: Some(project.display().to_string()),
            env: std::env::vars().collect(),
            windows_hide: true,
            ..SpawnOptions::default()
        };
        let args = ["fetch", "origin"].map(str::to_owned);
        let mut child = programs.spawn("git", &args, &options);
        let mut said = Vec::new();
        loop {
            match child.events.recv().await.unwrap() {
                ChildEvent::Stderr(more) => said.extend(more),
                ChildEvent::Close(status) => break (status.code, String::from_utf8(said).unwrap()),
                _ => {}
            }
        }
    };
    let (code, said) = fetches(&project.with_file_name("inside.git")).await;
    assert_eq!(code, Some(0), "{said}");
    let (code, said) = fetches(&outside).await;
    assert_ne!(code, Some(0));
    assert!(said.contains("transport 'file' not allowed"), "{said}");
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_window_reads_a_repository_and_commits_to_it() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    let task = desktop.create("work", "To Do").await;
    let checkout = desktop.give_worktree(&task, folder).await;
    desktop.move_to(&task, "Planning", None).await;
    let checkout = checkout.as_path();
    std::fs::write(checkout.join("changed.txt"), "three\n").unwrap();
    desktop
        .with_window(async |window| {
            let asked: git::ListBranches = message(json!({ "projectId": null }));
            let branches = window.request(&asked).await.unwrap();
            let names: Vec<&str> = branches.iter().map(|branch| branch.name.as_str()).collect();
            assert_eq!(names, ["main", "work"]);

            let asked: git::ResolveRef =
                message(json!({ "ref": "main", "projectId": null, "options": null }));
            let GitResolveRefResult::Ok { sha, .. } = window.request(&asked).await.unwrap() else {
                panic!("main is a branch");
            };
            assert_eq!(sha, git(folder, &["rev-parse", "main"]));

            let input = json!({ "projectPath": project, "baseBranch": "main", "scope": "working" });
            let asked: git::DiffFiles = message(json!({ "input": input }));
            let files = window.request(&asked).await.unwrap().files;
            let mut files: Vec<_> = files
                .iter()
                .map(|file| (file.path.as_str(), file.status))
                .collect();
            files.sort_by_key(|file| file.0);
            assert_eq!(
                files,
                [
                    ("changed.txt", GitDiffStatus::M),
                    ("new.txt", GitDiffStatus::U)
                ]
            );

            let input = json!({ "projectPath": project, "baseBranch": "main", "scope": "working",
                "filePath": "changed.txt", "status": "M" });
            let asked: git::FileContent = message(json!({ "input": input }));
            let sides = window.request(&asked).await.unwrap();
            assert_eq!(
                (sides.original.as_str(), sides.modified.as_str()),
                ("one\n", "two\n")
            );

            let target = json!({ "kind": "task", "taskId": task.id });
            let input = json!({ "paths": ["changed.txt"], "staged": true });
            let asked: git::StageFiles =
                message(json!({ "target": target, "input": input, "projectId": null }));
            window.request(&asked).await.unwrap();
            assert_eq!(
                git(checkout, &["diff", "--cached", "--name-only"]),
                "changed.txt"
            );

            let input = json!({ "message": "second", "pushAfter": true });
            let asked: git::Commit =
                message(json!({ "target": target, "input": input, "projectId": null }));
            let done = window.request(&asked).await.unwrap();
            assert!(matches!(done, GitActionResult::Done { .. }), "{done:?}");
            assert_eq!(git(checkout, &["log", "-1", "--format=%s"]), "second");
            let remote = folder.with_file_name("remote.git");
            assert_eq!(
                git(&remote, &["rev-parse", "work"]),
                git(checkout, &["rev-parse", "HEAD"])
            );
        })
        .await;
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_window_says_that_a_task_will_start_and_its_branch_is_fetched() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    // Somebody else pushes a commit.
    let remote = folder.with_file_name("remote.git");
    let newest = git(
        &remote,
        &[
            "-c",
            "user.name=Dev",
            "-c",
            "user.email=dev@example.com",
            "commit-tree",
            "-p",
            "main",
            "-m",
            "theirs",
            "main^{tree}",
        ],
    );
    git(&remote, &["update-ref", "refs/heads/main", &newest]);
    let project_id = desktop.project_id().await;
    desktop
        .with_window(async |window| {
            let asked: messages::own::ReadyBaseBranch =
                message(json!({ "projectId": project_id, "taskId": null }));
            window.request(&asked).await.unwrap();
            // Nobody waits for the fetch, so its answer comes before it has ended.
            while git(folder, &["rev-parse", "origin/main"]) != newest {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_window_hears_that_a_checkout_it_watches_changed() {
    let desktop = start();
    let project = desktop.project_path().await;
    fill_repository(Path::new(&project));
    desktop
        .with_window(async |window| {
            let mut follower = window.follow::<AppPushes>().await.unwrap();
            let asked: git::SubscribeDiff = message(json!({ "worktreePath": project }));
            window.request(&asked).await.unwrap();
            // The watcher starts by itself after the answer, so the change is made until somebody hears it.
            let changes = async {
                for number in 0.. {
                    let text = format!("change {number}\n");
                    std::fs::write(Path::new(&project).join("changed.txt"), text).unwrap();
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            };
            let hears = async {
                loop {
                    if let Update::Change { change, .. } = follower.next().await.unwrap()
                        && let Some(told) = SentPush::read::<git::OnDiffChanged>(&change)
                    {
                        break told;
                    }
                }
            };
            tokio::select! {
                () = changes => unreachable!("it goes on for ever"),
                told = hears => assert_eq!(told.worktree_path, project),
            }
        })
        .await;
}

#[tokio::test]
async fn a_window_cannot_point_git_outside_the_test_projects() {
    let desktop = start();
    let outside = tempfile::tempdir().unwrap();
    let outside = outside.path().display().to_string();
    desktop
        .with_window(async |window| {
            let input = json!({ "projectPath": outside, "baseBranch": "main" });
            let asked: git::DiffFiles = message(json!({ "input": input }));
            let refused = window.request(&asked).await.unwrap_err();
            assert!(
                refused.to_string().contains("is not a project inside"),
                "{refused}"
            );
        })
        .await;
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_typed_base_is_checked_before_the_project_is() {
    let desktop = start();
    let long = "é".repeat(1024);
    let too_long = format!("{long}é");
    let cases = [
        (
            "",
            GitResolveRefFailure::Empty,
            "Type a branch, tag or commit.",
        ),
        (
            " \u{feff}\n",
            GitResolveRefFailure::Empty,
            "Type a branch, tag or commit.",
        ),
        (
            &too_long,
            GitResolveRefFailure::NotABase,
            "Not a branch, tag or commit SHA.",
        ),
        (
            &long,
            GitResolveRefFailure::NotARepo,
            "This project is not a git repository.",
        ),
    ];
    desktop
        .with_window(async |window| {
            let asked: git::ListBranches = message(json!({ "projectId": null }));
            assert!(
                window.request(&asked).await.unwrap().is_empty(),
                "it has no git"
            );
            for (typed, expected, text) in cases {
                for project in [json!(null), json!(""), json!("nobody")] {
                    let asked: git::ResolveRef =
                        message(json!({ "ref": typed, "projectId": project, "options": null }));
                    let answer = window.request(&asked).await.unwrap();
                    let GitResolveRefResult::Failed { reason, error, .. } = answer else {
                        panic!("the project has no git: {answer:?}");
                    };
                    assert_eq!((reason, error.as_str()), (expected, text));
                }
            }
        })
        .await;
}
