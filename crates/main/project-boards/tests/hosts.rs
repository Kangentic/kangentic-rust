//! A project whose files are on a host, which can stop to answer.

use kangentic_project_boards::CopyTarget;
use serde_json::{Value, json};

use crate::world::{TEAM, World, until};

const NEEDING_WRITE: &str = "SELECT id FROM boards WHERE needs_write <> 0";

/// The first project on a host. This computer has no team's file of it.
fn on_a_host(change: impl FnOnce(&mut Value)) -> World {
    let mut world = World::new();
    world.apply("one");
    let mut team = world.read_json("one", TEAM);
    change(&mut team);
    std::fs::remove_file(world.folder("one").join(TEAM)).unwrap();
    {
        let mut host = world.host.0.lock().unwrap();
        host.project = Some(world.folder("one"));
        host.text = Some(format!("{team:#}"));
    }
    world.restart();
    world
}

/// The names of the boards that the host's file lists beside the first one.
fn names_on_the_host(world: &World) -> Value {
    let host = world.host.0.lock().unwrap();
    let team: Value = serde_json::from_str(host.text.as_deref().unwrap()).unwrap();
    let boards = team["boards"].as_array().into_iter().flatten();
    boards.map(|board| board["name"].clone()).collect()
}

fn has_pulled_column(columns: &Value) -> bool {
    let mut columns = columns.as_array().unwrap().iter();
    columns.any(|column| column["id"] == "pulled")
}

#[tokio::test]
async fn the_hosts_file_is_read_before_its_board_is_copied_or_changed() {
    let world = on_a_host(|team| {
        let columns = team["columns"].as_array_mut().unwrap();
        columns.insert(
            1,
            json!({ "id": "pulled", "name": "Pulled", "color": "#123456" }),
        );
    });
    let target = CopyTarget {
        project_id: "two".to_owned(),
        name: "Copy".to_owned(),
    };
    let home = world.home("one");
    let copied = world.service.copy_to_project("one", home, target).await;
    let board = copied.unwrap().board.id;
    let sql = format!("SELECT name FROM swimlanes WHERE board_id = '{board}'");
    assert!(world.column("two", &sql).contains(&json!("Pulled")));

    let created = world.service.create("one", "Bugfix".to_owned()).await;
    assert_eq!(created.unwrap().not_saved_reason, None);
    until("the host has the board", || {
        names_on_the_host(&world) == json!(["Bugfix"])
    })
    .await;
    let text = world.host.0.lock().unwrap().text.clone().unwrap();
    let team: Value = serde_json::from_str(&text).unwrap();
    assert!(has_pulled_column(&team["columns"]));
}

/// A board counts as written only once the host has it. Else the next open would take the host's old name for the newer one.
#[tokio::test]
async fn a_rename_that_did_not_reach_the_host_still_has_to_be_written() {
    let world = on_a_host(|_| {});
    let created = world.service.create("one", "Bugfix".to_owned()).await;
    let board = created.unwrap().board.id;
    until("the board is noted as written", || {
        world.column("one", NEEDING_WRITE).is_empty()
    })
    .await;
    assert_eq!(names_on_the_host(&world), json!(["Bugfix"]));

    world.host.0.lock().unwrap().writes_fail = true;
    let renamed = world
        .service
        .rename("one", board.clone(), "Bugs".to_owned());
    renamed.await.unwrap();
    until("the write failed", || {
        world.host.0.lock().unwrap().failed_writes > 0
    })
    .await;
    assert_eq!(world.column("one", NEEDING_WRITE), [json!(board)]);
    assert_eq!(names_on_the_host(&world), json!(["Bugfix"]));
}

#[tokio::test]
async fn a_rename_made_while_the_host_was_down_gets_there_with_the_next_change() {
    let world = on_a_host(|_| {});
    let created = world.service.create("one", "Bugfix".to_owned()).await;
    let board = created.unwrap().board.id;
    until("the board is noted as written", || {
        world.column("one", NEEDING_WRITE).is_empty()
    })
    .await;

    world.host.0.lock().unwrap().reads_fail = true;
    let renamed = world.service.rename("one", board, "Bugs".to_owned()).await;
    assert!(renamed.unwrap().not_saved_reason.is_some());

    world.host.0.lock().unwrap().reads_fail = false;
    let created = world.service.create("one", "Spike".to_owned()).await;
    created.unwrap();
    let all = json!(["Default", "Bugs", "Spike"]);
    assert_eq!(world.board_names("one"), all);
    until("the host has both", || {
        names_on_the_host(&world) == json!(["Bugs", "Spike"])
    })
    .await;
}
