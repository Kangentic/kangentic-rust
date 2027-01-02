//! When the boards of a project are read again, and what stays when they cannot be read. A change behind the tracker's back
//! shows whether it read.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;

use kangentic_project_boards::ProjectBoardsTracker;
use kangentic_shared_types::{BoardsByProject, Session};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::world::World;

const SECOND: &str = "UPDATE boards SET id = 'home'; UPDATE swimlanes SET board_id = 'home';
    INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugfix', 1, 0, 't');
    INSERT INTO swimlanes (id, board_id, name, position, color, created_at) VALUES ('b', 'bugs', 'B', 0, '#111111', 't');
    INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at) VALUES ('t', 't', 'b', 0, 't', 't')";

struct Sidebar {
    world: World,
    tracker: ProjectBoardsTracker,
    projects: Vec<String>,
    sessions: Vec<Session>,
    failures: Cell<usize>,
}

impl Sidebar {
    /// The second project has two boards. Neither is open.
    fn new() -> Self {
        let world = World::new();
        world.sql("two", SECOND);
        world.databases.close_all();
        let tracker = ProjectBoardsTracker::new(Arc::clone(&world.databases));
        Self {
            world,
            tracker,
            projects: ["one", "two"].map(str::to_owned).to_vec(),
            sessions: Vec::new(),
            failures: Cell::default(),
        }
    }

    async fn current(&self) -> BoardsByProject {
        let failed = |_: &_| self.failures.set(self.failures.get() + 1);
        let current = self.tracker.current(&self.projects, &self.sessions, failed);
        current.await
    }

    /// The names of each project's boards.
    async fn names(&self) -> Value {
        let names = self.current().await.into_iter().map(|(project, boards)| {
            let names = boards.boards.into_iter().map(|board| json!(board.name));
            (project, names.collect::<Value>())
        });
        names.collect()
    }

    /// Writes as another program would. The project stays closed here.
    fn behind_its_back(&self, project: &str, statements: &str) {
        let file = self.world.database_folder.join(format!("{project}.db"));
        let connection = Connection::open(file).unwrap();
        connection.execute_batch(statements).unwrap();
    }

    fn add_session(&mut self, project: &str, task: &str, is_transient: bool) {
        let mut session = json!({
            "id": "s", "taskId": task, "projectId": project, "pid": null, "status": "running", "shell": "", "cwd": "",
            "startedAt": "", "exitCode": null, "resuming": false, "agentSessionId": null,
        });
        if is_transient {
            session["transient"] = true.into();
        }
        self.sessions.push(serde_json::from_value(session).unwrap());
    }
}

fn rename_home(name: &str) -> String {
    format!("UPDATE boards SET name = '{name}' WHERE is_home = 1")
}

#[tokio::test]
async fn a_project_is_read_again_after_a_write_or_when_its_tasks_with_sessions_are_others() {
    let mut sidebar = Sidebar::new();
    let first = json!({ "one": [null], "two": [null, "Bugfix"] });
    assert_eq!(sidebar.names().await, first);
    for project in ["one", "two"] {
        sidebar.behind_its_back(project, &rename_home("New"));
    }
    assert_eq!(sidebar.names().await, first, "nobody said that it changed");

    // A Command Terminal is on no board, and with one board nobody asks where a task is.
    sidebar.add_session("one", "t", false);
    sidebar.add_session("two", "terminal", true);
    sidebar.add_session("two", "", false);
    assert_eq!(sidebar.names().await, first);

    sidebar.add_session("two", "t", false);
    let boards = sidebar.current().await;
    assert_eq!(
        json!(boards["two"].board_id_by_task_id),
        json!({ "t": "bugs" })
    );
    assert_eq!(boards["two"].boards[0].name.as_deref(), Some("New"));
    assert_eq!(boards["one"].boards[0].name, None);

    sidebar.tracker.mark_changed("one");
    let all = json!({ "one": ["New"], "two": ["New", "Bugfix"] });
    assert_eq!(sidebar.names().await, all);
    sidebar.behind_its_back("one", &rename_home("Newer"));
    assert_eq!(sidebar.names().await, all, "one change is one read");
}

/// The open project's connection has what is not in the file yet, and it is the one to ask.
#[tokio::test]
async fn an_open_project_is_read_through_its_own_connection() {
    let sidebar = Sidebar::new();
    sidebar.names().await;
    sidebar.world.sql("one", &rename_home("Open"));
    sidebar.tracker.mark_changed("one");
    assert_eq!(sidebar.names().await["one"], json!(["Open"]));
}

#[tokio::test]
async fn boards_that_cannot_be_read_stay_and_are_reported_once() {
    let sidebar = Sidebar::new();
    let first = sidebar.names().await;
    sidebar.behind_its_back("two", "ALTER TABLE swimlanes RENAME TO away");
    sidebar.tracker.mark_changed("two");
    assert_eq!(sidebar.names().await, first);
    assert_eq!(sidebar.names().await, first);
    assert_eq!(sidebar.failures.get(), 1);

    sidebar.behind_its_back("two", "ALTER TABLE away RENAME TO swimlanes");
    sidebar.behind_its_back("two", &rename_home("Back"));
    sidebar.tracker.mark_changed("two");
    assert_eq!(sidebar.names().await["two"], json!(["Back", "Bugfix"]));
    assert_eq!(sidebar.failures.get(), 1);
}

#[tokio::test]
async fn a_project_that_could_never_be_read_is_left_out_and_reported_once() {
    let sidebar = Sidebar::new();
    sidebar.behind_its_back("two", "ALTER TABLE swimlanes RENAME TO away");
    for _ in 0..2 {
        assert_eq!(sidebar.names().await, json!({ "one": [null] }));
        assert_eq!(sidebar.failures.get(), 1);
    }

    sidebar.behind_its_back("two", "ALTER TABLE away RENAME TO swimlanes");
    assert_eq!(sidebar.names().await, json!({ "one": [null] }));
    sidebar.tracker.mark_changed("two");
    let all = json!({ "one": [null], "two": [null, "Bugfix"] });
    assert_eq!(sidebar.names().await, all);
    assert_eq!(sidebar.failures.get(), 1);
}

/// Opening a project adds the table, and no write says so.
#[tokio::test]
async fn a_database_from_before_boards_is_left_out_until_its_project_is_open() {
    let sidebar = Sidebar::new();
    let old =
        "PRAGMA foreign_keys = OFF; DROP TABLE boards; ALTER TABLE swimlanes DROP COLUMN board_id";
    sidebar.behind_its_back("one", old);
    assert_eq!(sidebar.names().await, json!({ "two": [null, "Bugfix"] }));

    drop(sidebar.world.databases.project("one").unwrap());
    let all = json!({ "one": [null], "two": [null, "Bugfix"] });
    assert_eq!(sidebar.names().await, all);
    sidebar.world.sql("one", &rename_home("Later"));
    assert_eq!(sidebar.names().await, all, "only once");
    assert_eq!(sidebar.failures.get(), 0);
}

#[tokio::test]
async fn a_project_that_was_deleted_or_has_no_database_is_not_listed() {
    let mut sidebar = Sidebar::new();
    sidebar.names().await;
    sidebar.projects = vec!["two".to_owned(), "without-a-file".to_owned()];
    assert_eq!(sidebar.names().await, json!({ "two": [null, "Bugfix"] }));
    // One that comes back is read, and not taken from before.
    sidebar.behind_its_back("one", &rename_home("New"));
    sidebar.projects = vec!["one".to_owned()];
    assert_eq!(sidebar.names().await, json!({ "one": ["New"] }));
    assert_eq!(sidebar.failures.get(), 0);
}

/// The sidebar lists projects that nobody opened, also those of another program. A look at one brings nothing up to date
/// and leaves no file beside it.
#[tokio::test]
async fn a_look_at_a_closed_project_changes_no_file() {
    let sidebar = Sidebar::new();
    let files = || {
        let entries = std::fs::read_dir(&sidebar.world.database_folder).unwrap();
        let files = entries.map(|entry| {
            let path = entry.unwrap().path();
            let content = std::fs::read(&path).unwrap();
            (path, content)
        });
        files.collect::<BTreeMap<_, _>>()
    };
    let before = files();
    assert!(before.len() >= 2);
    sidebar.names().await;
    assert!(files() == before, "a file changed or is new");
    assert!(sidebar.world.databases.open_project("one").is_none());
}
