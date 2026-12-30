//! The messages about projects, asked of the running core over real databases, folders and git. What is expected is what
//! the handlers of `projects.ts`, `project-relocate.ts` and `project-paused-tasks.ts` do.

use std::path::PathBuf;

use kangentic_artifact_viewer::bridge::messages::board_config;
use kangentic_artifact_viewer::bridge::messages::projects::{SetDefaultEffort, SetDefaultModel};
use kangentic_config::config::BoardConfigManager;
use kangentic_ipc_task_handlers::projects::ProjectRows;
use kangentic_shared_types::{Project, ProjectEnsureGitResult, ProjectPathProbe};

use super::git_messages::{fill_repository, git};
use super::original::until_written;
use super::*;
use kangentic_workflows::app::Projects;

use crate::log::tests::hears;
use crate::messages::AppStarted;
use crate::shared::AppProjects;
use crate::startup::app_program::is_played;

impl Desktop {
    async fn current(&self) -> Project {
        let current = self.send::<project_messages::GetCurrent>(json!({})).await;
        current.unwrap().unwrap()
    }

    /// An empty folder beside the test project.
    async fn folder(&self, name: &str) -> PathBuf {
        let folder = Path::new(&self.project_path().await).with_file_name(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    pub async fn made(&self, name: &str) -> Project {
        let folder = self.folder(name).await;
        let input = json!({ "name": name, "path": folder.display().to_string() });
        self.send::<project_messages::Create>(json!({ "input": input }))
            .await
            .unwrap()
    }

    /// One value of the global database.
    async fn global(&self, sql: &'static str) -> Option<String> {
        let read = move |desk: &Desk| {
            let global = desk.databases.global()?;
            Ok(global.query_row(sql, [], |row| row.get(0)).unwrap())
        };
        self.desk.ask(read).await.unwrap()
    }

    /// Keeps the work with the boards' files waiting until the answer is dropped, and does `more` on the core's thread.
    pub async fn hold_board_files(
        &self,
        more: fn(&BoardConfigManager),
    ) -> std::sync::mpsc::Sender<()> {
        let (release, released) = std::sync::mpsc::channel::<()>();
        let hold = move |desk: &Desk| {
            drop(desk.board_files.later(move |_| released.recv()));
            more(&desk.board_files);
            Ok(())
        };
        self.desk.ask(hold).await.unwrap();
        release
    }

    fn database_file(&self, project: &Project) -> PathBuf {
        let folder = self.guard.data_dir().join("projects");
        folder.join(format!("{}.db", project.id))
    }
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_folder_is_looked_at_gets_git_and_becomes_a_project() {
    let desktop = start();
    let folder = desktop.folder("fresh").await;
    let asked = json!({ "path": text(&folder) });
    let probe = desktop
        .send::<project_messages::ProbePath>(asked.clone())
        .await;
    let expected = ProjectPathProbe {
        exists: true,
        is_directory: true,
        is_git_repo: false,
        is_inside_worktree: false,
        has_commits: false,
        current_branch: None,
        suggested_name: "fresh".to_owned(),
        already_registered_project_id: None,
    };
    assert_eq!(probe.unwrap(), expected);

    let made = desktop
        .send::<project_messages::EnsureGit>(asked.clone())
        .await;
    let ProjectEnsureGitResult { ok, created, error } = made.unwrap();
    assert_eq!((ok, created, error), (true, true, None));
    assert!(folder.join(".git").is_dir());
    let again = desktop
        .send::<project_messages::EnsureGit>(asked.clone())
        .await;
    assert!(!again.unwrap().created, "it has git");

    let project = desktop.made("fresh").await;
    assert_eq!(
        desktop
            .global("SELECT path FROM projects WHERE name = 'fresh'")
            .await,
        Some(text(&folder))
    );
    let probe = desktop
        .send::<project_messages::ProbePath>(asked)
        .await
        .unwrap();
    assert!(probe.is_git_repo);
    assert_eq!(probe.already_registered_project_id, Some(project.id));
}

#[tokio::test]
async fn a_folder_outside_the_test_projects_never_becomes_one() {
    let desktop = start();
    let outside = tempfile::tempdir().unwrap();
    let path = text(outside.path());
    let input = json!({ "name": "Outside", "path": path });
    let made = desktop
        .send::<project_messages::Create>(json!({ "input": input }))
        .await;
    let opened = desktop
        .send::<project_messages::OpenByPath>(json!({ "path": path, "overrides": null }))
        .await;
    let current = desktop.current().await;
    let moved = desktop
        .send::<project_messages::Relocate>(
            json!({ "id": current.id, "newPath": path, "options": null }),
        )
        .await;
    let ensured = desktop
        .send::<project_messages::EnsureGit>(json!({ "path": path }))
        .await;
    for refused in [
        made.unwrap_err(),
        opened.unwrap_err(),
        moved.unwrap_err(),
        ensured.unwrap_err(),
    ] {
        assert!(
            refused.message.contains("is not a project inside"),
            "{refused}"
        );
    }
    assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none());
    assert_eq!(desktop.current().await, current);
}

/// The folder of a project that is recorded outside the test projects is not touched when the project is deleted.
#[tokio::test]
async fn a_project_that_is_recorded_outside_is_not_deleted() {
    let desktop = start();
    let outside = tempfile::tempdir().unwrap();
    let own = outside
        .path()
        .join(".kangentic")
        .join("worktrees")
        .join("work");
    std::fs::create_dir_all(&own).unwrap();
    let project = desktop.made("other").await;
    let (id, path) = (project.id.clone(), text(outside.path()));
    let moved = move |desk: &Desk| desk.projects(|projects| projects.update_path(&id, &path));
    desktop.desk.ask(moved).await.unwrap();
    let asked = json!({ "id": project.id });
    let refused = desktop
        .send::<project_messages::Delete>(asked)
        .await
        .unwrap_err();
    assert!(
        refused.message.contains("is not a project inside"),
        "{refused}"
    );
    assert!(own.is_dir());
}

/// The original applies the files of an opened project before it looks at the next message.
#[tokio::test]
async fn a_message_waits_until_the_files_of_an_opened_project_are_applied() {
    let desktop = start();
    let release = desktop
        .hold_board_files(|files| drop(files.later_but_first(|_| ())))
        .await;
    let mut asks = std::pin::pin!(desktop.columns());
    let waits = tokio::time::timeout(Duration::from_millis(300), &mut asks).await;
    assert!(waits.is_err(), "it would show the board from before");
    drop(release);
    assert!(!asks.await.is_empty());
}

/// That one folder was allowed in a turn of the core's thread says nothing of another, also when both belong to one
/// project.
#[tokio::test]
async fn a_project_that_moves_outside_is_refused_at_once() {
    let desktop = start();
    let outside = tempfile::tempdir().unwrap();
    let project = desktop.made("other").await;
    let path = text(outside.path());
    let in_one_turn = move |desk: &Desk| {
        let projects = AppProjects::new(desk);
        assert!(Projects::get(&projects, &project.id).unwrap().is_some());
        desk.projects(|projects| projects.update_path(&project.id, &path))?;
        Ok(Projects::get(&projects, &project.id)
            .unwrap_err()
            .to_string())
    };
    let refused = desktop.desk.ask(in_one_turn).await.unwrap();
    assert!(refused.contains("is not a project inside"), "{refused}");
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_saved_prompt_goes_to_the_project_it_was_picked_in() {
    // Another project may be open by the time the message arrives.
    let desktop = start();
    let first = desktop.current().await;
    let other = desktop.made("other").await;
    let columns = desktop
        .send::<swimlanes::List>(json!({ "projectId": other.id }))
        .await
        .unwrap();
    let input = json!({ "title": "one", "description": "", "swimlane_id": columns[0].id });
    let task = desktop
        .send::<task_messages::Create>(json!({ "input": input, "projectId": other.id }))
        .await
        .unwrap();
    let prompt = json!({ "id": "p", "name": "Say it", "body": "Say it there.", "icon": "code" });
    let change = json!({ "kind": "create", "prompt": prompt, "scope": "team" });
    let asked = json!({ "projectPath": other.path, "change": change });
    desktop
        .send::<board_config::ApplyPromptChange>(asked)
        .await
        .unwrap();
    let saved = desktop
        .send::<board_config::GetPrompts>(json!({ "projectPath": other.path }))
        .await
        .unwrap();
    let prompt_id = serde_json::to_value(saved).unwrap()["team"][0]["id"].clone();

    assert_eq!(desktop.current().await.id, first.id);
    let asked = json!({ "taskId": task.id, "promptId": prompt_id, "projectId": other.id });
    desktop
        .send::<task_messages::SendBoardPrompt>(asked)
        .await
        .unwrap();
    let held = move |desk: &Desk| {
        let in_project = |id: &str| -> i64 {
            let sql = "SELECT COUNT(*) FROM session_messages_sent WHERE message = 'Say it there.'";
            let project = desk.project(Some(id)).unwrap();
            let count = project.database().query_row(sql, [], |row| row.get(0));
            count.unwrap()
        };
        Ok([&first.id, &other.id].map(|id| in_project(id)))
    };
    assert_eq!(desktop.desk.ask(held).await.unwrap(), [0, 1]);
}

#[tokio::test]
async fn a_project_whose_database_is_broken_leaves_a_crash_record() {
    let desktop = start_without(services::PROGRAM);
    let other = desktop.made("other").await;
    desktop.desk.finish().await;
    let name = format!("{}.db", other.id);
    let database = desktop.guard.data_dir().join("projects").join(name);
    for beside in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{beside}", database.display()));
    }
    std::fs::write(&database, "this is no database".repeat(100)).unwrap();

    let desk = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    let crashes = Path::new(&other.path).join(".kangentic/logs/crashes");
    // The start has shown the project, and only an opening writes one.
    assert!(!crashes.exists());
    let open: project_messages::Open = message(json!({ "id": other.id }));
    desk.tell(open).await.unwrap();
    let written = async {
        loop {
            let first = std::fs::read_dir(&crashes)
                .ok()
                .and_then(|mut files| files.next());
            if let Some(file) = first {
                let text = std::fs::read(file.unwrap().path()).unwrap();
                if let Ok(record) = serde_json::from_slice::<Value>(&text) {
                    break record;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let record = tokio::time::timeout(Duration::from_secs(60), written);
    let record = record.await.unwrap();
    assert_eq!(record["kind"], "main-unhandled-rejection");
    let said = record["message"].as_str().unwrap();
    assert!(said.contains("not a database"), "{said}");
    desk.finish().await;
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn an_opened_project_is_shown_and_brought_in_order() {
    // The program opens every other project 5 s after its start, as the original does. When that comes before the task is
    // made, nothing claims the folder, and the opening below is no longer the first one.
    let desktop = start_without(services::PROGRAM);
    let first = desktop.current().await;
    let other = desktop.made("other").await;
    let folder = PathBuf::from(&other.path);
    git(&folder, &["init", "-q", "-b", "main"]);
    // Only a database with a task claims the folder of its project.
    let columns = desktop
        .send::<swimlanes::List>(json!({ "projectId": other.id }))
        .await
        .unwrap();
    let input = json!({ "title": "one", "description": "", "swimlane_id": columns[0].id });
    desktop
        .send::<task_messages::Create>(json!({ "input": input, "projectId": other.id }))
        .await
        .unwrap();
    let asked = json!({ "id": other.id });
    desktop.send::<project_messages::Open>(asked).await.unwrap();
    assert_eq!(desktop.current().await.id, other.id);
    // The board writes its file, the folder says whose it is, and git leaves both out.
    until_written(&folder.join("kangentic.json"), "columns").await;
    let marker = folder.join(".kangentic").join("project-owner.json");
    until_written(&marker, "token").await;
    let exclude = folder.join(".git").join("info").join("exclude");
    let excluded = async {
        while !std::fs::read_to_string(&exclude)
            .unwrap_or_default()
            .contains(".kangentic")
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), excluded)
        .await
        .unwrap();

    let nobody = json!({ "id": "nobody" });
    let refused = desktop
        .send::<project_messages::Open>(nobody)
        .await
        .unwrap_err();
    assert_eq!(refused.message, "PROJECT_NOT_FOUND:nobody");
    // On Windows a folder that git still reads for the board cannot be moved.
    let moves = async {
        while std::fs::rename(&first.path, Path::new(&first.path).with_file_name("away")).is_err() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), moves)
        .await
        .unwrap();
    let asked = json!({ "id": first.id });
    let refused = desktop
        .send::<project_messages::Open>(asked)
        .await
        .unwrap_err();
    assert_eq!(
        refused.message,
        format!("PROJECT_PATH_MISSING:{}", first.path)
    );
    assert_eq!(desktop.current().await.id, other.id);

    // The last one that was open is the one the next start opens.
    desktop.desk.finish().await;
    let again = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    let current = again
        .tell::<project_messages::GetCurrent>(message(json!({})))
        .await;
    assert_eq!(current.unwrap().unwrap().id, other.id);
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_folder_is_opened_as_a_project_of_its_own() {
    let desktop = start();
    let folder = desktop.folder("by-path").await;
    let asked = json!({ "path": text(&folder), "overrides": { "name": "By path" } });
    let opened = desktop
        .send::<project_messages::OpenByPath>(asked)
        .await
        .unwrap();
    assert_eq!(
        (opened.name.as_str(), opened.path),
        ("By path", text(&folder))
    );
    assert_eq!(desktop.current().await.id, opened.id);
    let asked = json!({ "path": text(&folder), "overrides": null });
    let again = desktop
        .send::<project_messages::OpenByPath>(asked)
        .await
        .unwrap();
    assert_eq!((again.id, again.name.as_str()), (opened.id, "By path"));
    let listed = desktop
        .send::<project_messages::List>(json!({}))
        .await
        .unwrap();
    assert_eq!(listed.len(), 2);
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_moved_project_takes_its_worktree_along() {
    let desktop = start();
    let project = desktop.current().await;
    let from = PathBuf::from(&project.path);
    fill_repository(&from);
    let task = desktop.create("work", "Planning").await;
    desktop.give_worktree(&task, &from).await;
    let to = from.with_file_name("moved");
    let asked = json!({ "id": project.id, "newPath": text(&to), "options": { "mode": "move" } });
    let moved = desktop
        .send::<project_messages::Relocate>(asked)
        .await
        .unwrap();
    assert_eq!(
        (moved.project.path, moved.warnings),
        (text(&to), Vec::new())
    );
    assert!(!from.exists());
    assert_eq!(desktop.current().await.path, text(&to));
    let worktree = to.join(".kangentic").join("worktrees").join("work");
    let tasks = desktop
        .send::<task_messages::List>(json!({ "swimlaneId": null }))
        .await
        .unwrap();
    assert_eq!(tasks[0].worktree_path, Some(text(&worktree)));
    assert_eq!(
        git(&worktree, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "work",
        "git knows where it is now"
    );

    let nowhere = json!({ "id": project.id, "newPath": text(&from), "options": null });
    let refused = desktop.send::<project_messages::Relocate>(nowhere).await;
    let why = format!(
        "New project location is not a directory: {}",
        from.display()
    );
    assert_eq!(refused.unwrap_err().message, why);
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_deleted_project_leaves_the_users_files_and_nothing_of_the_app() {
    let desktop = start();
    let project = desktop.current().await;
    let folder = PathBuf::from(&project.path);
    fill_repository(&folder);
    let task = desktop.create("work", "Planning").await;
    let worktree = desktop.give_worktree(&task, &folder).await;
    desktop.team_file().await;
    assert!(desktop.database_file(&project).exists());

    let asked = json!({ "id": project.id });
    let deleted = desktop
        .send::<project_messages::Delete>(asked)
        .await
        .unwrap();
    assert_eq!(deleted.folder_left, None);
    assert!(!worktree.exists() && !folder.join(".kangentic").exists());
    assert!(!folder.join("kangentic.json").exists());
    // It stayed twice, on a busy computer, and nobody knows why.
    let database = desktop.database_file(&project);
    if let Ok(about) = std::fs::metadata(&database) {
        let now = std::fs::remove_file(&database);
        panic!(
            "still there, {} bytes, and removing it now gives {now:?}",
            about.len()
        );
    }
    assert_eq!(
        std::fs::read_to_string(folder.join("changed.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(git(&folder, &["log", "-1", "--format=%s"]), "first");
    let listed = desktop
        .send::<project_messages::List>(json!({}))
        .await
        .unwrap();
    assert!(listed.is_empty());
    let current = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await;
    assert_eq!(current.unwrap(), None);
}

#[tokio::test]
async fn a_project_keeps_its_defaults_its_place_and_its_group() {
    let desktop = start();
    let first = desktop.current().await;
    let other = desktop.made("other").await;
    let ids = json!({ "ids": [other.id, first.id] });
    desktop
        .send::<project_messages::Reorder>(ids)
        .await
        .unwrap();
    let listed = desktop
        .send::<project_messages::List>(json!({}))
        .await
        .unwrap();
    let listed: Vec<&str> = listed.iter().map(|project| project.id.as_str()).collect();
    assert_eq!(listed, [&other.id, &first.id]);

    let asked = json!({ "id": first.id, "agentName": "nobody" });
    let refused = desktop
        .send::<project_messages::SetDefaultAgent>(asked)
        .await;
    assert_eq!(refused.unwrap_err().message, "Unknown agent: \"nobody\"");
    let asked = json!({ "id": first.id, "agentName": "codex" });
    let changed = desktop
        .send::<project_messages::SetDefaultAgent>(asked)
        .await;
    assert_eq!(changed.unwrap().default_agent, "codex");
    for value in [Some("own"), None] {
        let asked = json!({ "id": first.id, "model": value });
        let changed = desktop.send::<SetDefaultModel>(asked).await.unwrap();
        assert_eq!(changed.default_model.as_deref(), value);
        let asked = json!({ "id": first.id, "effort": value });
        let changed = desktop.send::<SetDefaultEffort>(asked).await.unwrap();
        assert_eq!(changed.default_effort.as_deref(), value);
    }

    let mut groups = Vec::new();
    for name in ["Work", "Home"] {
        let asked = json!({ "input": { "name": name } });
        groups.push(
            desktop
                .send::<project_groups::Create>(asked)
                .await
                .unwrap()
                .id,
        );
    }
    let asked = json!({ "id": groups[0], "name": "Office" });
    desktop.send::<project_groups::Update>(asked).await.unwrap();
    let asked = json!({ "ids": [groups[1], groups[0]] });
    desktop
        .send::<project_groups::Reorder>(asked)
        .await
        .unwrap();
    let asked = json!({ "id": groups[0], "collapsed": true });
    desktop
        .send::<project_groups::SetCollapsed>(asked)
        .await
        .unwrap();
    let listed = desktop
        .send::<project_groups::List>(json!({}))
        .await
        .unwrap();
    let listed: Vec<(&str, bool)> = listed
        .iter()
        .map(|group| (group.name.as_str(), group.is_collapsed))
        .collect();
    assert_eq!(listed, [("Home", false), ("Office", true)]);

    let asked = json!({ "projectId": first.id, "groupId": groups[0] });
    desktop
        .send::<project_messages::SetGroup>(asked)
        .await
        .unwrap();
    let asked = json!({ "id": groups[0] });
    desktop.send::<project_groups::Delete>(asked).await.unwrap();
    assert_eq!(desktop.current().await.group_id, None);
    let ask = move |desk: &Desk| {
        let sql = "UPDATE projects SET remote_host_id = 'host' WHERE name = 'other'";
        desk.databases.global()?.execute(sql, []).unwrap();
        let listed = |host| AppProjects::new(desk).on_host(host).unwrap().len();
        Ok((listed("host"), listed("another")))
    };
    assert_eq!(desktop.desk.ask(ask).await.unwrap(), (1, 0));
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_files_of_a_project_are_found_by_name() {
    let desktop = start();
    let folder = PathBuf::from(desktop.project_path().await);
    fill_repository(&folder);
    let input = json!({ "cwd": text(&folder), "query": "chang", "limit": 10 });
    let found = desktop
        .send::<project_messages::SearchEntries>(json!({ "input": input }))
        .await
        .unwrap();
    let found: Vec<&str> = found
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(found, ["changed.txt"]);
}

/// The original counts the sessions it holds, not the rows of the database, and this core holds none.
#[tokio::test]
async fn a_row_of_a_paused_session_alone_counts_for_nothing() {
    let desktop = start();
    let id = desktop.create("waits", "Planning").await.id;
    let pause = move |desk: &Desk| {
        let sql = "INSERT INTO sessions (id, task_id, session_type, command, cwd, status, started_at, suspended_by)
                   VALUES ('s', ?1, 'claude_agent', 'agent', '.', 'suspended', '2026-12-25T00:00:00.000Z', 'user')";
        assert_eq!(
            desk.project(None)?.database().execute(sql, [&id]).unwrap(),
            1
        );
        Ok(())
    };
    desktop.desk.ask(pause).await.unwrap();
    let paused = desktop
        .send::<project_messages::PausedTasks>(json!({}))
        .await;
    assert!(paused.unwrap().is_empty());
}

/// The page has a dialog for it, which offers the folder's new place.
#[tokio::test]
async fn a_start_without_the_folder_of_the_last_project_says_which_one_is_gone() {
    let mut desktop = start();
    let project = desktop.current().await;
    let gone = Path::new(&project.path)
        .with_file_name("gone")
        .display()
        .to_string();
    let (id, path) = (project.id.clone(), gone.clone());
    let lose = move |desk: &Desk| {
        let sql = "UPDATE projects SET path = ?1 WHERE id = ?2";
        assert_eq!(
            desk.databases.global()?.execute(sql, [&path, &id]).unwrap(),
            1
        );
        Ok(())
    };
    desktop.desk.ask(lose).await.unwrap();
    desktop.desk.finish().await;
    desktop.desk = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    let none = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await;
    assert_eq!(none.unwrap(), None);
    let is_told = |push: &SentPush| push.read::<project_messages::OnPathMissing>().is_some();
    let heard = desktop
        .heard(async { start_services(&desktop.desk) }, is_told)
        .await;
    let missing: project_messages::OnPathMissing = heard.last().unwrap().read().unwrap();
    assert_eq!(
        (missing.project.id, missing.project.path),
        (project.id, gone)
    );
    let trouble = desktop
        .desk
        .pushes
        .state()
        .read(|started| started.trouble.clone());
    assert_eq!(trouble, None, "the page shows no text of its own beside it");
}

/// The page says why. Nothing is mended by reading the databases again, so nothing asks for that.
#[tokio::test]
async fn a_start_whose_last_project_is_refused_does_not_load_the_page_again() {
    let mut desktop = start();
    desktop.current().await;
    let move_away = |desk: &Desk| {
        let sql = "UPDATE projects SET path = '/elsewhere'";
        desk.databases.global()?.execute_batch(sql).unwrap();
        Ok(())
    };
    desktop.desk.ask(move_away).await.unwrap();
    desktop.desk.finish().await;
    desktop.desk = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    let pushes = &desktop.desk.pushes;
    assert!(!pushes.take_unread());
    assert!(pushes.state().read(|started| started.trouble.is_some()));
}

/// The page shows its board already, so only the log says it.
#[tokio::test]
async fn a_project_that_is_lost_before_the_services_start_is_logged() {
    let desktop = start_without(services::OPEN_PROJECT);
    let (heard, lines) = hears();
    let lose = |desk: &Desk| {
        // For as long as the thread of this core lives.
        std::mem::forget(tracing::subscriber::set_default(heard));
        let sql = "UPDATE projects SET path = '/elsewhere'";
        desk.databases.global()?.execute_batch(sql).unwrap();
        Ok(())
    };
    desktop.desk.ask(lose).await.unwrap();
    desktop.desk.start_service(services::OPEN_PROJECT);
    desktop.desk.ask(|_: &Desk| Ok(())).await.unwrap();
    let lines = lines.lock().unwrap();
    let why = "[start] the project did not open: ";
    assert!(lines.contains(why), "{lines}");
}

/// The original's own tests start the app without a project.
// runs-here: it starts only this test program again, which ends by itself
#[tokio::test]
async fn a_start_as_the_originals_tests_do_it_opens_no_project() {
    if !is_played() {
        // The variable is of the whole program, so another one plays this.
        let (_, module) = module_path!().split_once("::").unwrap();
        let name = "a_start_as_the_originals_tests_do_it_opens_no_project";
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args([&format!("{module}::{name}"), "--exact", "--nocapture"])
            .env("NODE_ENV", "test")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ended.stdout);
        assert!(
            ended.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return;
    }
    let desktop = start();
    let none = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await;
    assert_eq!(none.unwrap(), None);
    let trouble = |started: &AppStarted| started.trouble.clone();
    assert_eq!(desktop.desk.pushes.state().read(trouble), None);
}

#[tokio::test]
async fn a_project_that_a_person_opens_first_stays_open_when_the_services_start() {
    let mut desktop = start();
    let first = desktop.current().await;
    let last = desktop.made("last").await;
    desktop.desk.finish().await;
    desktop.desk = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    assert_eq!(desktop.current().await.id, last.id);
    let asked = json!({ "id": first.id });
    desktop.send::<project_messages::Open>(asked).await.unwrap();
    start_services(&desktop.desk);
    desktop.team_file().await;
    assert_eq!(desktop.current().await.id, first.id);
}

#[tokio::test]
async fn a_project_whose_folder_is_gone_can_be_deleted() {
    let desktop = start();
    let project = desktop.made("gone").await;
    // Windows keeps the name of a deleted file while another program, such as a virus scanner, has it open.
    let removed = async {
        while Path::new(&project.path).exists() {
            let _ = std::fs::remove_dir_all(&project.path);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), removed)
        .await
        .unwrap();
    let asked = json!({ "id": project.id });
    desktop
        .send::<project_messages::Delete>(asked)
        .await
        .unwrap();
    assert!(!desktop.database_file(&project).exists());
    let listed = desktop
        .send::<project_messages::List>(json!({}))
        .await
        .unwrap();
    assert!(listed.iter().all(|listed| listed.id != project.id));
}

/// A board of somebody else, as in a repo that was cloned: the ids of its columns are its own.
async fn with_a_board_of_its_own(desktop: &Desktop, folder: &Path) {
    let team = std::fs::read_to_string(desktop.team_file().await).unwrap();
    let mut team: Value = serde_json::from_str(&team).unwrap();
    for (place, column) in team["columns"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        column["id"] = json!(format!("00000000-0000-4000-8000-00000000000{place}"));
    }
    std::fs::write(folder.join("kangentic.json"), team.to_string()).unwrap();
}

/// The original applies the board's file in a `setImmediate`, which is over before the next message. Here the next one
/// is in the queue already, as when the thread was held up right after its answer.
#[tokio::test]
async fn a_new_projects_board_has_its_files_columns_when_the_next_message_asks() {
    let desktop = start();
    let project = desktop.made("cloned").await;
    with_a_board_of_its_own(&desktop, Path::new(&project.path)).await;

    let (go_on, may_go_on) = std::sync::mpsc::channel::<()>();
    let held = desktop.desk.ask(move |_: &Desk| {
        may_go_on.recv().unwrap();
        Ok(())
    });
    let opening = desktop.desk.tell(message::<project_messages::Open>(
        json!({ "id": project.id }),
    ));
    let listing = desktop
        .desk
        .tell(message::<swimlanes::List>(json!({ "projectId": null })));
    go_on.send(()).unwrap();
    held.await.unwrap();
    opening.await.unwrap();
    let columns = listing.await.unwrap();
    let shown: Vec<String> = columns.into_iter().map(|column| column.id).collect();
    let kept: Vec<String> = desktop
        .columns()
        .await
        .into_iter()
        .map(|column| column.id)
        .collect();
    assert_eq!(
        shown, kept,
        "the page keeps the ids it got, and makes tasks with them"
    );
    assert_eq!(kept[0], "00000000-0000-4000-8000-000000000000");
}
