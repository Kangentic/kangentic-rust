//! What is read of the boards for an agent: their order, their columns, and what a delete would take.

use kangentic_project_boards::ProjectBoardError;
use kangentic_shared_types::ProjectBoardDeleteBlock as Block;
use serde_json::json;

use crate::world::{TEAM, World};

const TWO: &str = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugfix', -1, 0, 't');
    INSERT INTO swimlanes (id, board_id, name, position, color, created_at) VALUES ('b', 'bugs', 'Later', 1, '#fff', 't'), ('a', 'bugs', 'First', 0, '#fff', 't');";

#[tokio::test]
async fn boards_and_columns_are_read_in_their_order() {
    let world = World::new();
    world.sql("one", TWO);
    let boards = world.service.boards("one").await.unwrap();
    let ids: Vec<_> = boards.into_iter().map(|board| board.id).collect();
    assert_eq!(ids, ["bugs".to_owned(), world.home("one")]);
    let columns = world.service.column_names("one", "bugs".to_owned()).await;
    assert_eq!(columns.unwrap(), ["First", "Later"]);
    let gone = world.service.boards("gone").await.unwrap_err();
    assert!(gone.is_refusal(), "{gone}");
}

/// A pull brought a board to the file of a project that is not open.
#[tokio::test]
async fn a_board_that_a_pull_brought_is_read_too() {
    let mut world = World::new();
    world
        .service
        .create("one", "Bugfix".to_owned())
        .await
        .unwrap();
    let pulled = world.read("one", TEAM).unwrap();
    let pulled = pulled.replace("\"Bugfix\"", "\"Pulled\"");
    world.write("one", TEAM, &pulled);
    world.restart();
    let boards = world.service.boards("one").await.unwrap();
    let names: Vec<_> = boards.into_iter().filter_map(|board| board.name).collect();
    assert_eq!(names, ["Default", "Pulled"]);
}

/// The file still has the old name, and reading it again would bring that back.
#[tokio::test]
async fn a_change_that_the_file_does_not_have_is_read_as_it_was_made() {
    let world = World::new();
    let made = world.service.create("one", "Bugfix".to_owned()).await;
    let id = made.unwrap().board.id;
    *world.disk.0.lock().unwrap() = Some(TEAM);
    let renamed = world.service.rename("one", id, "Lab".to_owned()).await;
    assert!(renamed.unwrap().not_saved_reason.is_some());
    let boards = world.service.boards_after_change("one").await.unwrap();
    let names: Vec<_> = boards.into_iter().filter_map(|board| board.name).collect();
    assert_eq!(names, ["Default", "Lab"]);
}

#[tokio::test]
async fn what_a_delete_would_take_is_read_and_nothing_goes() {
    let world = World::new();
    world.sql("one", TWO);
    world.sql("one", "INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, archived_at, created_at, updated_at) VALUES
        ('open', 1, 'T', '', 'a', 0, NULL, 't', 't'), ('done', 2, 'T', '', 'b', 0, 't', 't', 't')");
    let goes = world
        .service
        .what_goes("one", "bugs")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(goes.board.name.as_deref(), Some("Bugfix"));
    let mut task_ids = goes.task_ids;
    task_ids.sort_unstable();
    assert_eq!(task_ids, ["done", "open"]);
    assert_eq!(world.board_names("one"), json!(["Bugfix", null]));
    assert_eq!(world.column("one", "SELECT id FROM tasks").len(), 2);
    assert!(world.told.take().is_empty());

    let agents = json!({ "agents": ["open"] });
    *world.facts.borrow_mut() = serde_json::from_value(agents).unwrap();
    let block = world
        .service
        .what_goes("one", "bugs")
        .await
        .unwrap()
        .unwrap_err();
    assert!(matches!(block, Block::Agents { .. }), "{block:?}");
    let last = world.service.what_goes("two", &world.home("two")).await;
    let block = last.unwrap().unwrap_err();
    assert!(matches!(block, Block::LastBoard), "{block:?}");
    let gone = world.service.what_goes("one", "nope").await.unwrap_err();
    assert!(matches!(gone, ProjectBoardError::BoardGone), "{gone}");
}
