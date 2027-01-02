//! What the left panel says and does after it changed a board: the cases of the original's
//! `tests/unit/sidebar-board-actions.test.ts`, and the ways from one board to another.

use std::future::{Future, ready};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::ProjectBoardCreateInput;
use kangentic_ui_hooks::projects::sidebar_app::SidebarApp;
use kangentic_ui_sidebar::sidebar::project_sidebar::sidebar_board_actions::{
    create_board, delete_board, edit_board_columns, open_board, rename_board, reorder_boards,
    show_new_board,
};
use serde_json::{Value, json};

use crate::shared::FakeApp;
use crate::shared::dialogs::{Queue, Wait, project};

const PROJECT: &str = "project-a";
const NOT_SAVED: &str = "The file is read-only.";

struct Actions {
    app: FakeApp,
    queue: Queue,
}

fn board(id: &str, name: &str) -> Value {
    json!({ "id": id, "name": name, "isHome": id == "home", "taskCount": 0 })
}

/// What a rename answers: the board's own row.
fn renamed(name: &str, reason: Option<&str>) -> Value {
    let row = json!({
        "id": "bugs", "name": name, "position": 1, "is_home": false, "created_at": "2026-11-02T09:00:00.000Z",
    });
    json!({ "board": row, "notSavedReason": reason })
}

impl Actions {
    fn new() -> Self {
        let queue = Queue::default();
        let app = FakeApp::new(queue.spawn_work());
        let boards = json!({ PROJECT: {
            "boards": [board("home", "Default"), board("bugs", "Bugfix")], "boardIdByTaskId": {},
        } });
        app.dialogs
            .window
            .answer("projectBoards.list", boards.clone());
        let listed = serde_json::from_value(boards).unwrap();
        app.app.projects.set(|state| {
            state.projects = vec![project(PROJECT, "Shop", "/projects/shop")].into();
            state.apply_boards(listed);
        });
        Self { app, queue }
    }

    fn open_the_project(&self) {
        let open = self.app.app.projects.get().projects.first().cloned();
        self.app
            .app
            .projects
            .set(|state| state.current_project = open);
    }

    fn answer(&self, name: &str, answer: Value) {
        self.app.dialogs.window.answer(name, answer);
    }

    fn run(&self, action: impl Future<Output = ()> + 'static) {
        self.queue.spawn_work()(Box::pin(action));
        self.queue.run();
    }

    fn rename(&self, name: &str) {
        let (project_id, board_id) = (PROJECT.to_owned(), "bugs".to_owned());
        self.run(rename_board(
            self.app.app.clone(),
            project_id,
            board_id,
            name.to_owned(),
        ));
    }

    fn reorder(&self) {
        let ids = ["bugs", "home"].map(str::to_owned).to_vec();
        self.run(reorder_boards(
            self.app.app.clone(),
            PROJECT.to_owned(),
            ids,
        ));
    }

    fn delete(&self) {
        self.run(delete_board(
            self.app.app.clone(),
            PROJECT.to_owned(),
            "bugs".to_owned(),
        ));
    }

    /// The toasts that came since the last call.
    fn toasts(&self) -> Vec<Value> {
        let shown = self.app.shown_toasts();
        let toasts = &self.app.app.toasts;
        for toast in toasts.get().toasts.iter() {
            toasts.set(|state| state.dismiss_toast(&toast.id));
        }
        shown
    }

    /// The names of the messages since the last call.
    fn asked(&self) -> Vec<String> {
        let asked = self.app.asked().into_iter();
        asked
            .map(|message| message[0].as_str().unwrap().to_owned())
            .collect()
    }
}

fn not_saved() -> Vec<Value> {
    vec![json!([
        "warning",
        "Couldn't update kangentic.json",
        NOT_SAVED
    ])]
}

#[test]
fn a_change_the_team_does_not_get_is_told() {
    let actions = Actions::new();
    actions.answer("projectBoards.rename", renamed("Fixes", Some(NOT_SAVED)));
    actions.rename("Fixes");
    assert_eq!(actions.toasts(), not_saved());

    actions.answer(
        "projectBoards.create",
        json!({
            "board": renamed("New", None)["board"], "namedFirstBoard": false, "notes": [],
            "notSavedReason": NOT_SAVED,
        }),
    );
    let app = actions.app.app.clone();
    actions.run(async move {
        let input = ProjectBoardCreateInput {
            name: "New".to_owned(),
            source_board_id: None,
        };
        let made = create_board(app, PROJECT.to_owned(), input).await;
        assert_eq!(made.as_deref(), Some("bugs"));
    });
    assert_eq!(actions.toasts(), not_saved());

    actions.answer(
        "projectBoards.reorder",
        json!({ "notSavedReason": NOT_SAVED }),
    );
    actions.reorder();
    assert_eq!(actions.toasts(), not_saved());

    actions.answer(
        "projectBoards.delete",
        json!({ "deleted": true, "notSavedReason": NOT_SAVED }),
    );
    actions.delete();
    assert_eq!(actions.toasts(), not_saved());

    actions.answer("projectBoards.rename", renamed("Fixes", None));
    actions.answer("projectBoards.reorder", json!({ "notSavedReason": null }));
    actions.answer(
        "projectBoards.delete",
        json!({ "deleted": true, "notSavedReason": null }),
    );
    actions.rename("Fixes");
    actions.reorder();
    actions.delete();
    assert_eq!(actions.toasts(), Vec::<Value>::new());
}

#[test]
fn a_taken_name_is_refused_before_the_core_is_asked_and_a_board_may_change_its_own_case() {
    let actions = Actions::new();
    actions.rename(" default ");
    assert_eq!(actions.asked(), Vec::<String>::new());
    let message = "A board named \"default\" already exists.";
    assert_eq!(
        actions.toasts(),
        [json!(["error", "Couldn't rename board", message])]
    );

    actions.answer("projectBoards.rename", renamed("BUGFIX", None));
    actions.rename("BUGFIX");
    assert_eq!(
        actions.asked(),
        ["projectBoards.rename", "projectBoards.list"]
    );
}

#[test]
fn a_delete_that_stops_says_how_many_tasks_went() {
    let actions = Actions::new();
    for (count, rest) in [
        (0, ""),
        (1, " 1 task was already deleted."),
        (3, " 3 tasks were already deleted."),
    ] {
        let block = json!({ "kind": "tasks-added" });
        let kept = json!({ "deleted": false, "block": block, "deletedTaskCount": count });
        actions.answer("projectBoards.delete", kept);
        actions.delete();
        let message = format!("A task was added to this board while it was being deleted.{rest}");
        assert_eq!(
            actions.toasts(),
            [json!(["error", "Couldn't delete board", message])]
        );
    }
}

/// Some of its tasks can be gone, so the open project is read again whatever the answer was.
#[test]
fn the_open_project_is_read_again_after_a_delete_that_failed() {
    let actions = Actions::new();
    actions
        .app
        .dialogs
        .window
        .fail("projectBoards.delete", "The disk is full.");
    actions.delete();
    assert!(!actions.asked().contains(&"tasks.list".to_owned()));
    assert_eq!(actions.toasts().len(), 1);

    actions.open_the_project();
    actions.delete();
    assert!(actions.asked().contains(&"tasks.list".to_owned()));
    let toasts = actions.toasts();
    assert_eq!(toasts[0][1], "Couldn't delete board");
}

#[test]
fn a_failed_change_is_told_and_makes_no_board() {
    let actions = Actions::new();
    let window = &actions.app.dialogs.window;
    for name in ["create", "rename", "reorder"] {
        window.fail(format!("projectBoards.{name}"), "The disk is full.");
    }
    let app = actions.app.app.clone();
    actions.run(async move {
        let input = ProjectBoardCreateInput {
            name: "New".to_owned(),
            source_board_id: None,
        };
        let made = create_board(app, PROJECT.to_owned(), input).await;
        assert_eq!(made, None);
    });
    actions.rename("Fixes");
    actions.reorder();
    let titles: Vec<Value> = actions
        .toasts()
        .iter()
        .map(|toast| toast[1].clone())
        .collect();
    let expected = ["create board", "rename board", "reorder boards"];
    assert_eq!(
        titles,
        expected.map(|what| json!(format!("Couldn't {what}")))
    );
}

fn saved_board(actions: &Actions) -> Option<String> {
    let configs = actions.app.app.configs.get();
    let boards = configs.global_config.open_board_by_project.clone();
    boards.and_then(|boards| boards.get(PROJECT).cloned())
}

#[test]
fn a_board_of_the_open_project_opens_without_opening_the_project_again() {
    let actions = Actions::new();
    actions.open_the_project();
    let app = actions.app.app.clone();
    actions.run(open_board(app, PROJECT.to_owned(), "bugs".to_owned()));
    assert_eq!(saved_board(&actions).as_deref(), Some("bugs"));
    let board = actions.app.app.board.get();
    assert_eq!(board.open_board_id.as_deref(), Some("bugs"));
    assert!(!actions.asked().contains(&"projects.open".to_owned()));
}

/// The board would be saved as the other project's, and its columns shown for editing in that one.
#[test]
fn a_project_that_opens_while_the_board_is_read_keeps_what_it_shows() {
    type Act = fn(SidebarApp) -> LocalBoxFuture<'static, ()>;
    let edits: Act = |app| {
        let board = Some("bugs".to_owned());
        Box::pin(edit_board_columns(app, PROJECT.to_owned(), board))
    };
    let shows: Act = |app| Box::pin(show_new_board(app, PROJECT.to_owned(), "bugs".to_owned()));
    for (act, opens_manager) in [(edits, true), (shows, false)] {
        for is_left in [false, true] {
            let actions = Actions::new();
            actions.open_the_project();
            actions.answer("tasks.list", json!([]));
            actions.answer("swimlanes.list", json!([]));
            let archive = json!({
                "tasks": [], "totalCount": 0, "olderLabelCounts": [], "olderCountByBoard": {},
            });
            actions.answer("tasks.listArchivedPreview", archive);
            if is_left {
                let projects = actions.app.app.projects.clone();
                let wait: Wait = Rc::new(move || {
                    let other = project("project-b", "Blog", "/projects/blog");
                    projects.set(|state| state.current_project = Some(other));
                    Box::pin(ready(()))
                });
                let waits = &actions.app.dialogs.window.waits;
                waits.borrow_mut().insert("tasks.list".to_owned(), wait);
            }
            actions.run(act(actions.app.app.clone()));
            let board = actions.app.app.board.get();
            let shown = board.open_board_id.as_deref();
            assert_eq!(shown, (!is_left).then_some("bugs"));
            assert_eq!(board.board_manager_open, opens_manager && !is_left);
        }
    }
}

/// The project that opens for a board reads which one to show from what was saved.
#[test]
fn a_board_of_another_project_is_saved_before_its_project_opens() {
    let actions = Actions::new();
    actions
        .app
        .dialogs
        .window
        .fail("projects.open", "The folder is gone.");
    let app = actions.app.app.clone();
    actions.run(open_board(app, PROJECT.to_owned(), "bugs".to_owned()));
    let asked = actions.asked();
    let place = |name: &str| asked.iter().position(|asked| asked == name);
    assert!(place("config.set").unwrap() < place("projects.open").unwrap());
    // A project that did not open shows no board, and no Column Manager.
    let app = actions.app.app.clone();
    let columns = edit_board_columns(app.clone(), PROJECT.to_owned(), Some("bugs".to_owned()));
    actions.run(columns);
    actions.run(show_new_board(app, PROJECT.to_owned(), "bugs".to_owned()));
    let board = actions.app.app.board.get();
    assert_eq!(board.open_board_id, None);
    assert!(!actions.asked().contains(&"tasks.list".to_owned()));
}
