//! What an agent's tools do to boards, with the real service, real databases and a real `kangentic.json`.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_core::project_context::{
    BoardsOfTools, ContextApp, ProjectContext, ToolCommands, ToolContexts, app_thread,
};
use kangentic_agent_launch::running_work::{ApprovalDeed, ProjectInQuestion};
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::request::board_changes::{
    BoardAsked, BoardChanges, BoardPlace, BoardToDelete, BoardUpdate, DeletedBoard, NewBoard,
};
use kangentic_agent_mcp_http::request::context::{
    CallFacts, CommandResponse, ProjectMove, ProjectMoveAsker,
};
use kangentic_agent_mcp_http::request::owner_deed::Acted;
use kangentic_shared_types::ProjectBoard;
use serde_json::{Map, Value, json};
use tokio::task::LocalSet;

use super::bench::Log;
use super::world::World;
use crate::board_world::World as Boards;

/// Only looks for boards, and answers with the first one of the project.
#[derive(Clone, Default)]
struct Finds(Rc<RefCell<Vec<(String, BoardAsked)>>>);

impl ToolCommands for Finds {
    fn run(
        &self,
        _: ProjectContext,
        _: String,
        _: Map<String, Value>,
        _: CallFacts,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>> {
        unreachable!("no command runs here")
    }

    fn describe_project_move(
        &self,
        _: ProjectContext,
        _: ProjectContext,
        _: ProjectMove,
        _: ProjectMoveAsker,
    ) -> LocalBoxFuture<'static, Result<Option<ApprovalDeed>, ToolError>> {
        unreachable!("no task moves here")
    }

    fn move_task_to_project(
        &self,
        _: ProjectContext,
        _: ProjectContext,
        _: ProjectMove,
        _: bool,
    ) -> LocalBoxFuture<'static, Result<CommandResponse, ToolError>> {
        unreachable!("no task moves here")
    }

    fn find_board(
        &self,
        project: ProjectContext,
        asked: BoardAsked,
    ) -> LocalBoxFuture<'static, Result<ProjectBoard, ToolError>> {
        let folder = project.project_path().to_owned();
        self.0.borrow_mut().push((folder, asked));
        let board = json!({
            "id": "found", "name": null, "position": 0, "is_home": true, "created_at": "",
        });
        Box::pin(async move { Ok(serde_json::from_value(board).unwrap()) })
    }
}

struct Setup {
    boards: Boards,
    tools: BoardsOfTools,
    finds: Finds,
}

impl Setup {
    async fn create(&self, project: &str, name: &str, source: Option<BoardPlace>) -> NewBoard {
        let made = self
            .tools
            .create(project.to_owned(), name.to_owned(), source);
        made.await.unwrap()
    }

    /// The only board of this name.
    fn place(&self, project: &str, name: &str) -> BoardPlace {
        let sql = format!("SELECT id FROM boards WHERE name = '{name}'");
        let ids = self.boards.column(project, &sql);
        assert_eq!(ids.len(), 1, "{name}");
        BoardPlace {
            project_id: project.to_owned(),
            board_id: ids[0].as_str().unwrap().to_owned(),
        }
    }

    /// Puts a task on the first column of a board, or on its Done.
    fn add_task(&self, id: &str, number: u32, board: &str, is_done: bool) {
        let board_id = self.place("one", board).board_id;
        let role = if is_done { "done" } else { "todo" };
        let archived = if is_done { "'t'" } else { "NULL" };
        self.boards.sql("one", &format!(
            "INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, archived_at, created_at, updated_at)
             SELECT '{id}', {number}, '{id}', '', id, 0, {archived}, 't', 't' FROM swimlanes WHERE board_id = '{board_id}' AND role = '{role}'"
        ));
    }

    fn to_delete(&self, board: &str) -> BoardToDelete {
        BoardToDelete {
            place: self.place("one", board),
            project: ProjectInQuestion {
                name: "Project one".to_owned(),
                folder_if_name_shared: None,
            },
        }
    }

    async fn describe(&self, board: &str) -> Result<ApprovalDeed, String> {
        let described = self.tools.describe_delete(self.to_delete(board)).await;
        described.map_err(|error| error.to_string())
    }

    async fn delete(&self, board: &str, key: &str) -> Result<Acted<DeletedBoard>, String> {
        let deleting = self.tools.delete(self.to_delete(board), key.to_owned());
        deleting.await.map_err(|error| error.to_string())
    }

    fn board_names(&self, project: &str) -> Value {
        self.boards.board_names(project)
    }

    fn tasks(&self) -> Vec<Value> {
        self.boards
            .column("one", "SELECT id FROM tasks ORDER BY id")
    }
}

/// Plays a test beside the app's thread, which is this one.
async fn with_boards(test: impl AsyncFnOnce(Setup)) {
    let boards = Boards::new();
    let (thread, work) = app_thread();
    let projects = boards.projects.clone();
    let contexts = ToolContexts {
        platform: Platform::current(),
        projects: projects.clone(),
        databases: boards.databases.clone(),
        thread,
    };
    let (finds, service) = (Finds::default(), boards.service.clone());
    let app = ContextApp {
        projects,
        commands: Rc::new(finds.clone()),
        project_boards: Rc::new(move || service.clone()),
        ..World::new(&json!({}), Log::default()).app()
    };
    let setup = Setup {
        boards,
        tools: BoardsOfTools(contexts),
        finds,
    };
    let playing = async {
        tokio::task::spawn_local(work.serve(app));
        test(setup).await;
    };
    LocalSet::new().run_until(playing).await;
}

fn asked(project: &str) -> BoardAsked {
    BoardAsked {
        project_id: project.to_owned(),
        board: Some("main".to_owned()),
        own_task_id: Some("t1".to_owned()),
        consequence: "No board was created.",
    }
}

#[tokio::test]
async fn a_board_is_looked_for_in_the_project_that_was_named() {
    with_boards(async |setup| {
        let found = setup.tools.find(asked("two")).await.unwrap();
        assert_eq!(found.id, "found");
        let folder = setup.boards.folder("two").to_string_lossy().into_owned();
        assert_eq!(setup.finds.0.take(), [(folder, asked("two"))]);

        // Its project went in the meantime.
        let gone = setup.tools.find(asked("gone")).await.unwrap_err();
        assert_eq!(gone.to_string(), "Project gone not found");
        setup
            .boards
            .list_fails
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let failed = setup.tools.find(asked("one")).await.unwrap_err();
        assert!(
            failed.to_string().contains("no list of projects"),
            "{failed}"
        );
        assert!(setup.finds.0.borrow().is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_new_board_has_to_do_and_done_and_a_copy_none_of_the_tasks() {
    with_boards(async |setup| {
        let made = setup.create("one", "Bugfix", None).await;
        assert_eq!(made.columns, ["To Do", "Done"]);
        assert!(made.created.named_first_board);
        assert_eq!(setup.board_names("one"), json!(["Default", "Bugfix"]));

        setup.add_task("t1", 1, "Default", false);
        let source = || Some(setup.place("one", "Default"));
        let here = setup.create("one", "Copy", source()).await;
        let there = setup.create("two", "From one", source()).await;
        assert!(here.columns.len() > 2, "{:?}", here.columns);
        assert_eq!(here.columns, there.columns);
        assert_eq!(
            setup.board_names("one"),
            json!(["Default", "Bugfix", "Copy"])
        );
        assert_eq!(setup.board_names("two"), json!(["Default", "From one"]));
        assert_eq!(setup.tasks(), ["t1"]);
        assert!(
            setup
                .boards
                .column("two", "SELECT id FROM tasks")
                .is_empty()
        );

        let taken = setup
            .tools
            .create("one".to_owned(), "bugfix".to_owned(), None);
        let taken = taken.await.unwrap_err().to_string();
        assert!(taken.contains("Bugfix"), "{taken}");
        assert_eq!(
            setup.board_names("one"),
            json!(["Default", "Bugfix", "Copy"])
        );
    })
    .await;
}

#[tokio::test]
async fn a_board_gets_another_name_and_another_place() {
    with_boards(async |setup| {
        setup.create("one", "Bugfix", None).await;
        setup.create("one", "Spike", None).await;
        let update = async |board: &str, name: Option<&str>, position| {
            let update = BoardUpdate {
                name: name.map(str::to_owned),
                position,
            };
            let changing = setup.tools.update(setup.place("one", board), update);
            changing.await.unwrap()
        };
        let updated = update("Spike", Some("Research"), Some(1)).await;
        assert_eq!(updated.names, ["Research", "Default", "Bugfix"]);
        assert_eq!(updated.not_saved_reason, None);
        let updated = update("Research", None, Some(99)).await;
        assert_eq!(updated.names, ["Default", "Bugfix", "Research"]);
        assert_eq!(setup.board_names("one"), json!(updated.names));

        // The team's file cannot be written, and the change stands all the same.
        *setup.boards.disk.0.lock().unwrap() = Some("kangentic.json");
        let updated = update("Research", Some("Lab"), None).await;
        assert_eq!(updated.names, ["Default", "Bugfix", "Lab"]);
        assert!(updated.not_saved_reason.is_some());
    })
    .await;
}

#[tokio::test]
async fn a_board_goes_with_the_tasks_the_user_was_told_of_and_no_other() {
    with_boards(async |setup| {
        setup.create("one", "Bugfix", None).await;
        setup.add_task("kept", 1, "Default", false);
        setup.add_task("open", 2, "Bugfix", false);
        setup.add_task("finished", 3, "Bugfix", true);
        let deed = setup.describe("Bugfix").await.unwrap();
        let words =
            "This deletes the board \"Bugfix\" in the project \"Project one\" and its 2 tasks,";
        assert!(deed.question.starts_with(words), "{}", deed.question);
        assert_eq!(setup.tasks().len(), 3);

        // One more arrives while the user answers.
        setup.add_task("new", 4, "Bugfix", false);
        let Acted::Changed(again) = setup.delete("Bugfix", &deed.key).await.unwrap() else {
            panic!("the user was not told of the new task");
        };
        assert!(again.question.contains("its 3 tasks"), "{}", again.question);
        assert_eq!(setup.tasks().len(), 4);
        assert_eq!(setup.board_names("one"), json!(["Default", "Bugfix"]));

        let gone = setup.delete("Bugfix", &again.key).await.unwrap();
        let Acted::Done(gone) = gone else {
            panic!("the user said yes to this");
        };
        assert_eq!((gone.task_count, gone.not_saved_reason), (3, None));
        assert_eq!(setup.tasks(), ["kept"]);
        assert_eq!(setup.board_names("one"), json!(["Default"]));
    })
    .await;
}

#[tokio::test]
async fn a_board_with_an_agent_at_work_stays_before_and_after_the_yes() {
    let refusal = "The board was not deleted. An agent is working on #7.";
    with_boards(async |setup| {
        setup.create("one", "Bugfix", None).await;
        setup.add_task("busy", 7, "Bugfix", false);
        let key = setup.describe("Bugfix").await.unwrap().key;
        let agents = json!({ "agents": ["busy"] });
        *setup.boards.facts.borrow_mut() = serde_json::from_value(agents).unwrap();
        for answer in [
            setup.describe("Bugfix").await.map(drop),
            setup.delete("Bugfix", &key).await.map(drop),
        ] {
            let why = answer.unwrap_err();
            assert!(why.starts_with(refusal), "{why}");
        }
        assert_eq!(setup.tasks(), ["busy"]);
    })
    .await;
}

/// The second task cannot be deleted.
#[tokio::test]
async fn a_delete_that_stops_partway_says_how_many_tasks_are_gone() {
    with_boards(async |setup| {
        setup.create("one", "Bugfix", None).await;
        setup.add_task("first", 1, "Bugfix", false);
        setup.add_task("second", 2, "Bugfix", false);
        let key = setup.describe("Bugfix").await.unwrap().key;
        let during = json!({ "during": { "second": { "fails": "It is held." } } });
        *setup.boards.facts.borrow_mut() = serde_json::from_value(during).unwrap();
        let why = setup.delete("Bugfix", &key).await.map(drop).unwrap_err();
        assert!(why.starts_with("The board was not deleted. "), "{why}");
        assert!(why.contains("It is held."), "{why}");
        assert!(why.contains("1 task"), "{why}");
        assert_eq!(setup.tasks(), ["second"]);
        assert_eq!(setup.board_names("one"), json!(["Default", "Bugfix"]));
    })
    .await;
}

#[tokio::test]
async fn the_last_board_of_a_project_and_one_that_is_gone_are_refused() {
    with_boards(async |setup| {
        setup.create("one", "Bugfix", None).await;
        let bugfix = setup.to_delete("Bugfix");
        let key = setup.describe("Bugfix").await.unwrap().key;
        setup.delete("Bugfix", &key).await.unwrap();
        let gone = setup.tools.describe_delete(bugfix).await.unwrap_err();
        assert_eq!(gone.to_string(), "This board no longer exists.");
        let why = setup.describe("Default").await.unwrap_err();
        let refusal = "The board was not deleted. A project keeps at least one board.";
        assert_eq!(why, refusal);
    })
    .await;
}
