//! The messages about tasks, asked of the running core over a real board, real folders and git. What is expected is what
//! the handlers of `task-crud.ts`, `task-archive.ts` and `task-branch.ts` do, but that no agent starts.

use kangentic_shared_types::{ResolveIssueLinkResult, TaskUpdateFromBaseResult};

use super::board_messages::cell;
use super::git_messages::{fill_repository, git};
use super::*;

fn branches(project: &Path) -> Vec<String> {
    let listed = git(project, &["branch", "--format=%(refname:short)"]);
    listed.lines().map(str::to_owned).collect()
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_task_gets_a_worktree_that_follows_its_title_and_goes_with_it() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    let file = json!({ "filename": "note.txt", "data": "YWJj", "media_type": "text/plain" });
    let input = json!({ "title": "First name", "description": "", "swimlane_id": desktop.column("Planning").await,
        "pendingAttachments": [file] });
    let asked = json!({ "input": input, "projectId": null });
    let task = desktop.send::<task_messages::Create>(asked).await.unwrap();

    // The start of its agent would come next. Until then nothing is told of a start any more.
    assert_eq!(task.session_id, None);
    assert_eq!(cell(&desktop, "SELECT id FROM sessions").await, None);
    let worktree = task.worktree_path.clone().unwrap();
    assert!(Path::new(&worktree).join("changed.txt").is_file());
    let branch = task.branch_name.clone().unwrap();
    assert!(branch.starts_with("first-name-"), "{branch}");
    assert_eq!(
        git(Path::new(&worktree), &["branch", "--show-current"]),
        branch
    );
    let kept = cell(&desktop, "SELECT file_path FROM task_attachments")
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "abc");

    let link = json!({ "url": "https://example.com/page", "name": "The page" });
    let input =
        json!({ "id": task.id, "title": "Second name", "artifactChanges": { "add": [link] } });
    let asked = json!({ "input": input, "projectId": null });
    let changed = desktop.send::<task_messages::Update>(asked).await.unwrap();
    let renamed = changed.branch_name.unwrap();
    assert!(renamed.starts_with("second-name-"), "{renamed}");
    assert_eq!(branches(folder), ["main", renamed.as_str()]);
    assert_eq!(
        changed.worktree_path.as_deref(),
        Some(worktree.as_str()),
        "its folder stays"
    );
    let stored = cell(&desktop, "SELECT branch_name FROM tasks").await;
    assert_eq!(stored.as_deref(), Some(renamed.as_str()));
    let artifacts = cell(&desktop, "SELECT artifacts FROM tasks").await.unwrap();
    assert!(
        artifacts.contains("https://example.com/page"),
        "{artifacts}"
    );

    let asked = json!({ "id": task.id, "projectId": null });
    desktop.send::<task_messages::Delete>(asked).await.unwrap();
    assert!(!Path::new(&worktree).exists());
    assert!(!Path::new(&kept).exists());
    assert_eq!(branches(folder), ["main"]);
    assert_eq!(cell(&desktop, "SELECT id FROM tasks").await, None);
    assert_eq!(
        cell(&desktop, "SELECT id FROM task_attachments").await,
        None
    );
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_worktree_gets_the_files_and_the_shared_folders_of_the_settings() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    for shared in ["node_modules", "heavy", "alone"] {
        std::fs::create_dir(folder.join(shared)).unwrap();
        std::fs::write(folder.join(shared).join("in.txt"), shared).unwrap();
    }
    std::fs::write(folder.join(".env"), "KEY=1\n").unwrap();
    // Only a folder that git ignores is shared.
    std::fs::write(folder.join(".gitignore"), "node_modules\nheavy\nalone\n").unwrap();
    let made_with = async |title: &str, git: Value| {
        desktop
            .send::<config::Set>(json!({ "config": { "git": git } }))
            .await
            .unwrap();
        let input = json!({ "title": title, "description": "", "swimlane_id": desktop.column("Planning").await });
        let asked = json!({ "input": input, "projectId": null });
        let task = desktop.send::<task_messages::Create>(asked).await.unwrap();
        std::path::PathBuf::from(task.worktree_path.unwrap())
    };

    let settings =
        json!({ "copyFiles": [".env"], "linkNodeModules": true, "linkFolders": ["heavy"] });
    let first = made_with("All of them", settings).await;
    let read = |path: std::path::PathBuf| std::fs::read_to_string(path).ok();
    assert_eq!(read(first.join(".env")).as_deref(), Some("KEY=1\n"));
    assert_eq!(
        read(first.join("node_modules").join("in.txt")).as_deref(),
        Some("node_modules")
    );
    assert_eq!(
        read(first.join("heavy").join("in.txt")).as_deref(),
        Some("heavy")
    );
    assert!(!first.join("alone").exists());
    // A copy is its own, and a shared folder is the same one.
    std::fs::write(folder.join(".env"), "KEY=2\n").unwrap();
    std::fs::write(folder.join("heavy").join("in.txt"), "heavier").unwrap();
    assert_eq!(read(first.join(".env")).as_deref(), Some("KEY=1\n"));
    assert_eq!(
        read(first.join("heavy").join("in.txt")).as_deref(),
        Some("heavier")
    );

    let settings = json!({ "copyFiles": [], "linkNodeModules": false, "linkFolders": [] });
    let second = made_with("None of them", settings).await;
    assert!(second.join("changed.txt").is_file());
    for left_out in [".env", "node_modules", "heavy"] {
        assert!(!second.join(left_out).exists(), "{left_out}");
    }
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn an_item_of_the_backlog_gets_a_worktree_on_the_board() {
    let desktop = start();
    let project = desktop.project_path().await;
    fill_repository(Path::new(&project));
    let item = json!({ "input": { "title": "later", "description": "" } });
    let item = desktop
        .send::<messages::backlog::Create>(item)
        .await
        .unwrap();
    let input = json!({ "backlogTaskIds": [item.id], "targetSwimlaneId": desktop.column("Planning").await });
    let asked = json!({ "input": input });
    desktop
        .send::<messages::backlog::Promote>(asked)
        .await
        .unwrap();
    // The answer does not wait for it, as in the original.
    let made = async {
        loop {
            if let Some(worktree) = cell(&desktop, "SELECT worktree_path FROM tasks").await {
                break worktree;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let worktree = tokio::time::timeout(Duration::from_secs(60), made)
        .await
        .unwrap();
    assert!(Path::new(&worktree).join("changed.txt").is_file());
    assert_eq!(cell(&desktop, "SELECT id FROM sessions").await, None);
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_task_takes_open_changes_to_its_worktree_and_pulls_from_its_base() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    git(folder, &["branch", "release"]);
    git(folder, &["push", "-q", "origin", "release"]);
    let task = desktop.create("work", "To Do").await;
    assert_eq!(task.worktree_path, None);
    let asked = json!({ "input": { "taskId": task.id }, "projectId": null });
    let refused = desktop
        .send::<task_messages::UpdateFromBase>(asked.clone())
        .await;
    assert_eq!(
        refused.unwrap_err().message,
        "This task has no worktree to update."
    );

    let input = json!({ "taskId": task.id, "newBaseBranch": "release", "enableWorktree": true });
    let switch = json!({ "input": input, "projectId": null });
    let switched = desktop
        .send::<task_messages::SwitchBranch>(switch)
        .await
        .unwrap();
    assert_eq!(switched.base_branch.as_deref(), Some("release"));
    let worktree = switched.worktree_path.unwrap();
    let worktree = Path::new(&worktree);
    let carried = ["changed.txt", "new.txt"]
        .map(|name| std::fs::read_to_string(worktree.join(name)).unwrap());
    assert_eq!(carried, ["two\n", "new\n"]);
    let mine = std::fs::read_to_string(folder.join("changed.txt")).unwrap();
    assert_eq!(mine, "two\n", "the project's own folder stays as it was");

    // Somebody else pushes to the base.
    git(folder, &["checkout", "-q", "release"]);
    std::fs::write(folder.join("later.txt"), "later\n").unwrap();
    git(folder, &["add", "later.txt"]);
    git(folder, &["commit", "-q", "-m", "later"]);
    git(folder, &["push", "-q", "origin", "release"]);
    let pulled = desktop
        .send::<task_messages::UpdateFromBase>(asked.clone())
        .await
        .unwrap();
    let dirty = TaskUpdateFromBaseResult::DirtyTree {
        base_branch: "release".to_owned(),
    };
    assert_eq!(pulled, dirty);
    git(worktree, &["checkout", "-q", "HEAD", "--", "changed.txt"]);
    let pulled = desktop
        .send::<task_messages::UpdateFromBase>(asked)
        .await
        .unwrap();
    let updated = TaskUpdateFromBaseResult::Updated {
        base_branch: "release".to_owned(),
        commit_count: Number::new(1.0),
    };
    assert_eq!(pulled, updated);
    assert!(worktree.join("later.txt").is_file());
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn open_changes_that_do_not_fit_the_new_base_stay_in_the_projects_folder() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    git(folder, &["checkout", "-q", "-b", "other"]);
    std::fs::write(folder.join("changed.txt"), "theirs\n").unwrap();
    git(folder, &["commit", "-q", "-a", "-m", "theirs"]);
    git(folder, &["push", "-q", "origin", "other"]);
    git(folder, &["checkout", "-q", "main"]);
    std::fs::write(folder.join("changed.txt"), "two\n").unwrap();
    let task = desktop.create("work", "To Do").await;

    let input = json!({ "taskId": task.id, "newBaseBranch": "other", "enableWorktree": true });
    let switched = desktop
        .send::<task_messages::SwitchBranch>(json!({ "input": input, "projectId": null }))
        .await
        .unwrap();
    let worktree = switched.worktree_path.unwrap();
    let read = |folder: &Path, name| std::fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(read(folder, "changed.txt"), "two\n");
    assert_eq!(read(folder, "new.txt"), "new\n");
    let worktree = Path::new(&worktree);
    assert_eq!(read(worktree, "new.txt"), "new\n", "a new file fits always");
    let both = read(worktree, "changed.txt");
    assert!(
        both.contains("theirs\n") && both.contains("two\n"),
        "{both}"
    );
    assert_eq!(
        git(worktree, &["diff", "--name-only", "--diff-filter=U"]),
        "changed.txt"
    );
}

#[tokio::test]
async fn a_text_that_is_no_issue_is_refused_in_the_answer() {
    let desktop = start();
    let asked = json!({ "text": "hello", "projectId": null, "taskId": null });
    let answer = desktop
        .send::<task_messages::ResolveIssueLink>(asked)
        .await
        .unwrap();
    assert!(
        matches!(answer, ResolveIssueLinkResult::Failed { .. }),
        "{answer:?}"
    );
}

#[tokio::test]
async fn everybody_hears_of_a_move_and_a_task_that_starts_over_forgets_its_last_work() {
    let desktop = start();
    let task = desktop.create("Goes", "Planning").await;
    let last_work =
        "UPDATE tasks SET branch_name = 'a', pr_number = 7, pr_url = 'https://example.com/7',
         detail_view_state = '{\"artifactsOpen\":true}'";
    desktop.sql(last_work).await;
    let is_told = |push: &SentPush| {
        push.read::<task_messages::OnChangedInOtherWindow>()
            .is_some()
    };
    // It is not the main window that asks here.
    let heard = desktop
        .heard(desktop.move_to(&task, "Executing", None), is_told)
        .await;
    let told = heard.last().unwrap();
    let told = told
        .read::<task_messages::OnChangedInOtherWindow>()
        .unwrap();
    assert_eq!(told.project_id, Some(desktop.project_id().await));
    let view = "SELECT detail_view_state FROM tasks";
    assert_eq!(cell(&desktop, view).await.as_deref(), Some("{}"));
    let number = "SELECT CAST(pr_number AS TEXT) FROM tasks";
    assert_eq!(cell(&desktop, number).await.as_deref(), Some("7"));
    desktop.move_to(&task, "To Do", None).await;
    assert_eq!(cell(&desktop, number).await, None);
}

#[tokio::test]
async fn a_move_waits_for_the_change_before_it() {
    let desktop = start();
    let task = desktop.create("Waits", "To Do").await;
    let asked = |column: String| -> task_messages::Move {
        let input = json!({ "taskId": task.id, "targetSwimlaneId": column });
        message(json!({ "input": input, "projectId": null }))
    };
    let (planning, done) = (
        desktop.column("Planning").await,
        desktop.column("Done").await,
    );
    let moves = [asked(planning.clone()), asked(done), asked(planning)];
    let moves = moves.map(|asked| desktop.desk.tell(asked));
    for moved in futures_util::future::join_all(moves).await {
        moved.unwrap();
    }
    assert_eq!(desktop.titles("Planning").await, ["Waits"]);
    assert!(desktop.finished().await.is_empty());
}
