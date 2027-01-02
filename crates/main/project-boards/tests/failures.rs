//! What is left when a part of a change fails, or when two come at once.

use std::sync::atomic::Ordering;

use kangentic_project_boards::ProjectBoardError;
use kangentic_shared_types::ProjectBoardDeleteResult;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::world::{LOCAL, TEAM, World};

const COLUMNS: &str = "SELECT COUNT(*) FROM swimlanes";

/// A world whose first project has this computer's own model for `Build`, and a Board Profile with a setting for it.
fn with_own_settings() -> World {
    let world = World::new();
    let team = json!({
        "version": 1,
        "columns": [
            { "id": "todo", "name": "To Do", "role": "todo" },
            { "id": "build", "name": "Build", "color": "#ff0000" },
            { "id": "done", "name": "Done", "role": "done" },
        ],
        "profiles": [{ "id": "fast", "name": "Fast", "columns": { "build": { "modelOverride": "haiku" } } }],
    });
    let local =
        json!({ "columns": [{ "id": "build", "name": "Build", "modelOverride": "my-own-model" }] });
    world.write("one", TEAM, &team.to_string());
    world.write("one", LOCAL, &local.to_string());
    world.apply("one");
    world
}

/// The boards, columns, files and Board Profiles of the first project.
fn all_of(world: &World) -> Value {
    json!([
        world.board_names("one"),
        world.column("one", COLUMNS),
        world.column("one", "SELECT id FROM swimlanes"),
        world.read("one", LOCAL),
        world.read_json("one", TEAM)["profiles"],
    ])
}

/// Two windows, or a window and an agent, can ask at the same time. Both would find the name free if the check and the
/// write were two pieces of work.
#[tokio::test]
async fn two_boards_made_at_once_cannot_have_one_name() {
    let world = World::new();
    let (first, second) = tokio::join!(
        world.service.create("one", "Bugfix".to_owned()),
        world.service.create("one", "bugfix".to_owned()),
    );
    // Either call can reach the database first.
    let (made, refusal, winner) = match (first, second) {
        (Ok(made), Err(refusal)) => (made, refusal, "Bugfix"),
        (Err(refusal), Ok(made)) => (made, refusal, "bugfix"),
        both => panic!("one has to be made and the other refused: {both:?}"),
    };
    assert_eq!(made.board.name.as_deref(), Some(winner));
    assert!(
        matches!(&refusal, ProjectBoardError::NameTaken(name) if name == winner),
        "{refusal:?}"
    );
    assert_eq!(world.board_names("one"), json!(["Default", winner]));
    assert_eq!(world.told.take().len(), 1, "a refusal is no change");
}

#[tokio::test]
async fn a_board_whose_columns_fail_is_not_there_and_names_no_first_board() {
    let world = World::new();
    world.apply("one");
    let before = all_of(&world);
    world.sql(
        "one",
        "CREATE TRIGGER refuses BEFORE INSERT ON swimlanes BEGIN SELECT RAISE(ABORT, 'no room'); END",
    );
    let failed = world.service.create("one", "Bugfix".to_owned()).await;
    let Err(ProjectBoardError::Database(error)) = failed else {
        panic!("{failed:?}");
    };
    assert!(error.to_string().contains("no room"), "{error}");
    assert_eq!(all_of(&world), before);
    assert_eq!(world.board_names("one"), json!([null]));
    assert!(world.told.take().is_empty());
}

/// Another version of the app can have the same database open.
#[tokio::test]
async fn a_board_is_not_made_while_another_program_holds_the_database() {
    let world = World::new();
    world.apply("one");
    world.attach("one");
    let before = all_of(&world);
    world.sql("one", "PRAGMA busy_timeout = 0");
    let other = Connection::open(world.database_folder.join("one.db")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let failed = world.service.create("one", "Bugfix".to_owned()).await;
    let Err(ProjectBoardError::Database(error)) = failed else {
        panic!("{failed:?}");
    };
    assert!(error.to_string().contains("locked"), "{error}");
    other.execute_batch("ROLLBACK").unwrap();
    assert_eq!(all_of(&world), before);
    world
        .service
        .create("one", "Bugfix".to_owned())
        .await
        .unwrap();
}

/// What the team's file will have for the copy is kept in the database until the file is written.
#[tokio::test]
async fn a_copy_whose_team_settings_cannot_be_kept_leaves_nothing_behind() {
    let world = with_own_settings();
    let before = all_of(&world);
    world.sql(
        "one",
        "CREATE TRIGGER refuses BEFORE UPDATE OF unwritten_team_columns ON boards WHEN NEW.unwritten_team_columns IS NOT NULL
         BEGIN SELECT RAISE(ABORT, 'no room'); END",
    );
    let home = world.home("one");
    let failed = world.service.duplicate("one", home, "Copy".to_owned());
    let failed = failed.await;
    let Err(ProjectBoardError::Database(error)) = failed else {
        panic!("{failed:?}");
    };
    assert!(error.to_string().contains("no room"), "{error}");
    assert_eq!(all_of(&world), before);
    assert!(world.told.take().is_empty());
}

/// Without its own entries in the local file the copy's next write would put the user's own model in the team's file.
#[tokio::test]
async fn a_copy_whose_own_settings_cannot_be_written_leaves_nothing_behind() {
    let world = with_own_settings();
    let (before, home) = (all_of(&world), world.home("one"));
    *world.disk.0.lock().unwrap() = Some(LOCAL);
    let copy = || {
        world
            .service
            .duplicate("one", home.clone(), "Copy".to_owned())
    };
    let failed = copy().await;
    assert!(
        matches!(failed, Err(ProjectBoardError::File(_))),
        "{failed:?}"
    );
    assert_eq!(all_of(&world), before);
    assert!(world.told.take().is_empty());

    // With room on the disk the same call works.
    *world.disk.0.lock().unwrap() = None;
    let copied = copy().await.unwrap();
    assert_eq!(copied.not_saved_reason, None);
    let profile = &world.read_json("one", TEAM)["profiles"][0];
    assert_eq!(profile["columns"].as_object().unwrap().len(), 2);
}

#[tokio::test]
async fn a_copy_is_refused_before_anything_exists_when_its_profiles_cannot_be_written() {
    let world = with_own_settings();
    let (before, home) = (all_of(&world), world.home("one"));
    *world.disk.0.lock().unwrap() = Some(TEAM);
    let failed = world.service.duplicate("one", home, "Copy".to_owned());
    let failed = failed.await;
    assert!(
        matches!(failed, Err(ProjectBoardError::File(_))),
        "{failed:?}"
    );
    assert_eq!(all_of(&world), before);
}

/// Read as a file without Board Profiles, it would leave the copy without its settings and nobody would be told.
#[tokio::test]
async fn a_board_is_not_copied_while_the_teams_file_cannot_be_read() {
    let world = World::new();
    world.apply("one");
    world.write("one", TEAM, r#"{ "columns": ["#);
    let home = world.home("one");
    let failed = world.service.duplicate("one", home, "Copy".to_owned());
    let message = failed.await.unwrap_err().to_string();
    let begins = "kangentic.json could not be read, so this change was not saved to it.";
    assert!(message.starts_with(begins), "{message}");
    assert_eq!(world.board_names("one"), json!([null]));
    assert_eq!(
        world.read("one", TEAM).unwrap(),
        r#"{ "columns": ["#,
        "the user's text stays"
    );
}

/// The board is there, so the answer is no error. It says that the team has not got it.
#[tokio::test]
async fn a_change_stays_and_says_so_when_the_teams_file_cannot_be_written() {
    let world = World::new();
    world.apply("one");
    let (text, home) = (world.read("one", TEAM), world.home("one"));
    *world.disk.0.lock().unwrap() = Some(TEAM);
    let service = &world.service;
    let created = service.create("one", "Bugfix".to_owned()).await.unwrap();
    let board = created.board.id;
    let renamed = service.rename("one", board.clone(), "Bugs".to_owned());
    let renamed = renamed.await.unwrap();
    let reordered = service.reorder("one", vec![board, home]).await.unwrap();
    let reasons = [
        created.not_saved_reason,
        renamed.not_saved_reason,
        reordered.not_saved_reason,
    ];
    for reason in reasons {
        assert!(reason.is_some_and(|reason| !reason.is_empty()));
    }
    assert_eq!(world.read("one", TEAM), text);
    assert_eq!(world.board_names("one"), json!(["Bugs", "Default"]));

    *world.disk.0.lock().unwrap() = None;
    assert_eq!(world.apply("one"), None);
    let team = world.read_json("one", TEAM);
    assert_eq!(team["boards"][0]["name"], "Bugs");
}

/// The board is gone, and a later open of its database has to find no half of it.
#[tokio::test]
async fn a_delete_that_the_database_refuses_keeps_the_whole_board() {
    let world = with_own_settings();
    let second = world.service.create("one", "Bugfix".to_owned()).await;
    let second = second.unwrap().board.id;
    world.told.take();
    let (before, home) = (all_of(&world), world.home("one"));
    world.sql(
        "one",
        "CREATE TRIGGER refuses BEFORE DELETE ON boards BEGIN SELECT RAISE(ABORT, 'no'); END",
    );
    for board in [&second, &home] {
        let failed = world.service.delete("one", board, None).await;
        assert!(
            matches!(failed, Err(ProjectBoardError::Database(_))),
            "{failed:?}"
        );
        assert_eq!(all_of(&world), before);
        assert_eq!(world.home("one"), home);
    }
    assert!(world.told.take().is_empty());
}

/// The write after it can work, and a Board Profile then still names a column that is gone.
#[tokio::test]
async fn a_delete_says_when_only_the_profiles_could_not_be_written() {
    let world = with_own_settings();
    let copy = world
        .service
        .duplicate("one", world.home("one"), "Copy".to_owned());
    let board = copy.await.unwrap().board.id;
    world.disk.fails_once(TEAM);
    let deleted = world.service.delete("one", &board, None).await.unwrap();
    let ProjectBoardDeleteResult::Deleted {
        not_saved_reason, ..
    } = deleted
    else {
        panic!("{deleted:?}");
    };
    assert!(not_saved_reason.is_some_and(|reason| !reason.is_empty()));
    assert_eq!(world.board_names("one"), json!(["Default"]));
    assert_eq!(world.read_json("one", TEAM)["boards"], json!([]));
}

#[tokio::test]
async fn work_that_panics_is_an_error_and_the_next_one_still_runs() {
    let world = World::new();
    world.stamps.breaks.store(true, Ordering::Relaxed);
    let failed = world.service.create("one", "Bugfix".to_owned()).await;
    assert!(
        matches!(failed, Err(ProjectBoardError::NotDone)),
        "{failed:?}"
    );
    assert!(!ProjectBoardError::NotDone.is_refusal());
    world
        .service
        .create("one", "Bugfix".to_owned())
        .await
        .unwrap();
}

#[tokio::test]
async fn nothing_changes_when_the_projects_cannot_be_looked_up() {
    let world = World::new();
    world.list_fails.store(true, Ordering::Relaxed);
    let failed = world.service.create("one", "Bugfix".to_owned()).await;
    let error = failed.unwrap_err();
    assert_eq!(error.to_string(), "no list of projects");
    assert!(matches!(error, ProjectBoardError::Project(_)));
    assert_eq!(world.board_names("one"), json!([null]));
}
