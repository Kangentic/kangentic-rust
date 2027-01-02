//! An agent deletes a project: the app's own answers to the checks, over real databases, folders and a real git. What
//! the checks make of them is proven in `kangentic-agent-mcp-http`.

use std::process::Command;
use std::task::Poll;

use kangentic_agent_mcp_http::request::delete_project::{
    DeletedProject, ProjectDeleteFacts as _, ProjectToDelete, delete_as_agreed,
    describe_project_delete,
};
use kangentic_agent_mcp_http::request::owner_deed::Acted;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases as AppDatabases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;

use super::super::folders::{FaultyDisk, TempFolder, worktrees_on};
use super::super::workflow_app::Boards;
use super::*;
use crate::projects::AppProjectDeletes;

/// The project `b` of a user, with a repository of its own, and the agent of `a` that wants it gone.
struct Place {
    bench: Rc<Bench>,
    app: App,
    boards: Boards,
    folder: TempFolder,
    facts: AppProjectDeletes,
}

fn git(folder: &str, args: &[&str]) {
    let user = ["-c", "user.name=Dev", "-c", "user.email=dev@example.com"];
    let output = Command::new("git")
        .args(user)
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=none"])
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

impl Place {
    fn new(answers: Value) -> Self {
        let folder = TempFolder::new();
        folder.write("mobile/app.ts", "export {};\n");
        let path = folder.at("mobile");
        git(&path, &["init", "-q", "-b", "main"]);
        git(&path, &["add", "."]);
        git(&path, &["commit", "-q", "-m", "First"]);

        let paths = AppPaths::new(&LaunchEnvironment {
            arguments: Vec::new(),
            data_dir: Some(folder.at("data")),
            app_data: Some(folder.at("settings")),
            home: folder.at("home"),
        });
        let databases = Arc::new(AppDatabases::new(
            paths.unwrap(),
            Arc::new(LocalDisk),
            Arc::new(SystemStamps),
            ProjectAccess::Owner,
        ));
        let bench = Bench::new();
        let given = json!({
            "projects": [{ "id": "a", "path": "/a" }, { "id": "b", "name": "mobile", "path": path }],
            "open": { "id": "a", "path": "/a" },
            "answers": answers,
        });
        let app = app(&bench, serde_json::from_value(given).unwrap());
        let boards = Boards::new();
        let facts = AppProjectDeletes {
            messages: app.messages.clone(),
            databases,
            worktrees: worktrees_on(&FaultyDisk::default()),
            workflows: boards.workflows.clone(),
            caught: |error| Caught::named("Error", &error.to_string()),
        };
        let place = Self {
            bench,
            app,
            boards,
            folder,
            facts,
        };
        place.bench.events();
        place
    }

    fn sql(&self, sql: &str) {
        let database = self.facts.databases.project("b").unwrap();
        database.execute_batch(sql).unwrap();
    }

    /// A task on the board, or one in Done that is archived.
    fn add_task(&self, id: &str, number: u32, archived_at: Option<&str>, worktree: Option<&str>) {
        let text =
            |value: Option<&str>| value.map_or("NULL".to_owned(), |value| format!("'{value}'"));
        self.sql(&format!(
            "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id, archived_at, \
             worktree_path) SELECT '{id}', 'Task', id, {number}, 't', 't', {number}, {}, {} FROM swimlanes \
             WHERE role = 'todo'",
            text(archived_at),
            text(worktree)
        ));
    }

    /// A worktree the way the app makes one.
    fn add_worktree(&self, name: &str) -> String {
        let worktree = self
            .folder
            .at(&format!("mobile/.kangentic/worktrees/{name}"));
        let args = ["worktree", "add", "-q", "-b", name, &worktree];
        git(&self.folder.at("mobile"), &args);
        worktree
    }

    async fn describe(&self) -> Result<String, String> {
        let described = describe_project_delete(&self.facts, &asked_by("a")).await;
        let described = described.map(|deed| deed.question);
        described.map_err(|error| error.to_string())
    }
}

fn asked_by(project_id: &str) -> ProjectToDelete {
    ProjectToDelete {
        project_id: "b".to_owned(),
        caller_project_id: project_id.to_owned(),
        caller_session_id: Some("session-1".to_owned()),
    }
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_question_counts_what_the_app_has_of_the_project() {
    let place = Place::new(json!({}));
    let worktree = place.add_worktree("1");
    place.add_task("open", 1, None, Some(&worktree));
    place.add_task("finished", 2, Some("t"), None);
    place.sql(
        "INSERT INTO backlog_tasks (id, title, position, created_at, updated_at) VALUES ('later', 'Later', 0, 't', 't')",
    );
    let folder = place.folder.at("mobile");
    let question = format!(
        "This deletes the project \"mobile\" at {folder}, with its 1 board, 2 tasks, 1 backlog item, 1 worktree. \
         The repository and its branches stay.\nDo you want to delete it?"
    );
    assert_eq!(place.describe().await.unwrap(), question);
}

/// The one in Done names a worktree too, and a task without one names none.
// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_worktrees_are_those_all_tasks_name() {
    let place = Place::new(json!({}));
    for (number, worktree) in [None, Some(""), Some("/w/open")].into_iter().enumerate() {
        let number = u32::try_from(number).unwrap();
        place.add_task(&format!("task-{number}"), number, None, worktree);
    }
    place.add_task("finished", 9, Some("t"), Some("/w/finished"));
    let mut worktrees = place.facts.worktrees_of_tasks("b").unwrap();
    worktrees.sort();
    assert_eq!(worktrees, ["/w/finished", "/w/open"]);
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn work_in_a_worktree_is_found() {
    let place = Place::new(json!({}));
    let worktree = place.add_worktree("1");
    std::fs::write(Platform::current().join(&[&worktree, "new.ts"]), "x").unwrap();
    let refused = place.describe().await.unwrap_err();
    let reason = "These have uncommitted files: 1.";
    assert!(refused.contains(reason), "{refused}");
}

/// Its database says which folder is its own, and a mark of another one stays as it is.
// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_folder_of_another_install_is_found_and_left_alone() {
    let place = Place::new(json!({}));
    place.folder.write("other.db", "");
    let mark = json!({
        "token": "theirs", "database": place.folder.at("other.db"), "projectPath": place.folder.at("mobile"),
    });
    let file = "mobile/.kangentic/project-owner.json";
    place.folder.write(file, &mark.to_string());
    let refused = place.describe().await.unwrap_err();
    let reason = "belongs to another Kangentic install";
    assert!(refused.contains(reason), "{refused}");
    let after = std::fs::read_to_string(place.folder.at(file)).unwrap();
    assert_eq!(after, mark.to_string());
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn what_runs_and_what_is_open_is_asked_of_the_app() {
    for (answers, caller, reason) in [
        (
            json!({ "busy-project": "b" }),
            "a",
            "is running in \"mobile\"",
        ),
        (json!({ "project-of": "b" }), "a", "the project it works in"),
        (json!({}), "b", "the project it works in"),
    ] {
        let place = Place::new(answers);
        let described = describe_project_delete(&place.facts, &asked_by(caller)).await;
        let refused = described.unwrap_err().to_string();
        assert!(refused.contains(reason), "{refused}");
    }
    let place = Place::new(json!({ "busy-project": "a" }));
    place.app.desk.show("b", "/b");
    let refused = place.describe().await.unwrap_err();
    let reason = "\"mobile\" is the project open in Kangentic";
    assert!(refused.contains(reason), "{refused}");
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_plan_of_another_project_keeps_it() {
    let place = Place::new(json!({}));
    let draft = json!({ "links": [], "tasks": [{
        "key": "one", "title": "App part", "project_id": "b", "skipped_swimlane_ids": [], "wait_swimlane_ids": [],
    }] });
    let workflow = format!(
        "INSERT INTO workflows (id, title, created_at, draft_json) VALUES ('w', 'Launch', 't', '{draft}')"
    );
    place.boards.sql("a", &workflow);
    let refused = place.describe().await.unwrap_err();
    let reason = "is used by 1 unfinished workflow: \"Launch\"";
    assert!(refused.contains(reason), "{refused}");

    let broken = "ALTER TABLE workflows RENAME TO elsewhere";
    place.boards.sql("a", broken);
    let refused = place.describe().await.unwrap_err();
    assert!(refused.contains("no such table"), "{refused}");
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_database_that_cannot_be_read_refuses() {
    let place = Place::new(json!({}));
    place.sql("ALTER TABLE backlog_tasks RENAME TO elsewhere");
    let refused = place.describe().await.unwrap_err();
    assert!(refused.contains("no such table"), "{refused}");
}

/// Deletes `b` as agreed. What takes a while is played on to its end.
async fn delete_b(place: &Place) -> Result<Acted<DeletedProject>, String> {
    let asked = asked_by("a");
    let agreed = describe_project_delete(&place.facts, &asked).await;
    let agreed = agreed.unwrap().key;
    let mut deleting = Box::pin(delete_as_agreed(&place.facts, &asked, &agreed));
    let deleted = std::future::poll_fn(|context| {
        let polled = deleting.as_mut().poll(context);
        if polled.is_pending() {
            place.bench.settle();
        }
        polled
    });
    deleted.await.map_err(|error| error.to_string())
}

/// The left panel lists it until it is told, and the folder can take half a minute more.
// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_left_panel_is_told_once_the_project_is_gone() {
    let place = Place::new(json!({}));
    let gone = DeletedProject {
        name: "mobile".to_owned(),
        folder_left: None,
    };
    assert_eq!(delete_b(&place).await.unwrap(), Acted::Done(gone));
    let events = place.bench.events();
    let deleted = json!(["delete", "b"]);
    let after = events.iter().skip_while(|&event| *event != deleted);
    let after: Vec<_> = after.take(2).cloned().collect();
    assert_eq!(after, [deleted, json!(["send", "project:listChanged"])]);
}

/// What was done until then may have taken it out of the list.
// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn the_left_panel_is_told_when_the_delete_stops_partway() {
    let place = Place::new(json!({ "delete": { "$throws": "disk I/O error" } }));
    assert_eq!(delete_b(&place).await.unwrap_err(), "disk I/O error");
    let events = place.bench.events();
    let told = json!(["send", "project:listChanged"]);
    assert_eq!(events.last(), Some(&told));
    assert_eq!(count_asked(&events, "send"), 1, "{events:?}");
}

/// A delete in the left panel that is under way is joined. It tells nobody, because the panel knows of it.
#[test]
fn the_row_of_a_project_is_told_before_its_folder_is_gone_and_once() {
    let bench = Bench::new();
    let slow = json!({ "remove-folder": { "$after": 500 } });
    let app = app(&bench, one_project(slow));
    let told = Rc::<Cell<usize>>::default();
    let delete = || {
        let told = told.clone();
        let tell = move || told.set(told.get() + 1);
        let messages = app.messages.clone();
        Box::pin(async move { messages.delete_and_tell("p", tell).await })
    };
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let (mut first, mut second) = (delete(), delete());
    assert!(first.as_mut().poll(&mut context).is_pending());
    bench.settle();
    assert!(first.as_mut().poll(&mut context).is_pending());
    assert_eq!(told.get(), 1);
    assert!(second.as_mut().poll(&mut context).is_pending());

    bench.tick(500.0);
    bench.settle();
    for work in [&mut first, &mut second] {
        let Poll::Ready(deleted) = work.as_mut().poll(&mut context) else {
            panic!("it goes on");
        };
        assert!(deleted.unwrap().folder_left.is_none());
    }
    assert_eq!(told.get(), 1);
}
