//! Which boards an agent has to tell apart, and where a board is that it named without its project.

use kangentic_project_boards::{
    NamedBoard, boards_elsewhere_hint, find_boards_named, is_name_shared, named_boards,
};
use kangentic_shared_types::Project;
use rusqlite::Connection;
use serde_json::json;

use crate::world::World;

const TWO: &str = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugfix', -1, 0, 't')";

fn project(id: &str, name: &str) -> Project {
    serde_json::from_value(json!({
        "id": id, "name": name, "path": "/p", "github_url": null, "default_agent": "claude", "default_model": null,
        "default_effort": null, "group_id": null, "position": 0, "last_opened": "", "created_at": "",
    }))
    .unwrap()
}

fn names(connection: &Connection) -> Vec<String> {
    let boards = named_boards(connection).unwrap().into_iter();
    boards.map(|board| board.name).collect()
}

#[tokio::test]
async fn one_board_has_a_name_only_when_somebody_gave_it_one() {
    let world = World::new();
    let database = world.databases.project("one").unwrap();
    assert_eq!(names(&database), <[&str; 0]>::default());
    database.execute_batch(TWO).unwrap();
    assert_eq!(names(&database), ["Bugfix", "Default"]);
    let only = "DELETE FROM boards WHERE is_home = 0; UPDATE boards SET name = 'Main'";
    database.execute_batch(only).unwrap();
    assert_eq!(names(&database), ["Main"]);
    let no_home = format!("UPDATE boards SET is_home = 0; {TWO}");
    database.execute_batch(&no_home).unwrap();
    assert_eq!(names(&database), <[&str; 0]>::default());
    let old = "PRAGMA foreign_keys = OFF; DROP TABLE boards";
    database.execute_batch(old).unwrap();
    assert_eq!(names(&database), <[&str; 0]>::default());
}

/// The caller's own project was looked in already. It still counts when two projects share a name.
#[tokio::test]
async fn a_board_is_looked_for_in_the_other_projects() {
    let projects = [
        project("p1", "storefront"),
        project("p2", "billing"),
        project("p3", "Billing"),
        project("p4", "docs"),
    ];
    let boards_of = |project: &Project| {
        let name = if project.id == "p4" {
            "Pages"
        } else {
            " refunds"
        };
        vec![NamedBoard {
            id: "b".to_owned(),
            name: name.to_owned(),
        }]
    };
    let hint = |name: &str, except: Option<&str>| {
        boards_elsewhere_hint(&find_boards_named(&projects, name, except, boards_of))
    };
    assert_eq!(
        hint("PAGES", Some("p1")),
        "\"docs\" has one: pass project: \"docs\" and board: \"Pages\"."
    );
    assert!(hint("Refunds", None).contains("project: \"p1\" (storefront)"));
    let others = hint("Refunds", Some("p1"));
    assert!(!others.contains("storefront"), "{others}");
    let rest = &projects[..2];
    let found = find_boards_named(rest, "Refunds", Some("p1"), boards_of);
    assert!(!found[0].is_project_name_shared);
    assert!(is_name_shared(&projects[1], &projects) && !is_name_shared(&projects[1], rest));
}
