//! Repeats the lists of steps in `fixtures/newer/record.ts`.

use std::collections::{BTreeSet, HashSet};

use kangentic_config::config::BoardFileError;
use kangentic_db_repositories::RepositoryError;
use kangentic_port_fixtures::load;
use kangentic_project_boards::{CopyTarget, ProjectBoardError, read_boards};
use serde_json::{Map, Value, json};

use crate::world::{LOCAL, PROJECTS, State, TEAM, World};

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

/// What is another than before. A table is given by its rows that are new or changed, and the number of them all.
fn changed(before: &State, after: State) -> Value {
    let mut changed = Map::new();
    for ((name, was), (_, now)) in before.iter().zip(after) {
        if *was == now {
            continue;
        }
        let now = match (was, now) {
            (Value::Array(was), Value::Array(now)) => {
                let known: HashSet<String> = was.iter().map(Value::to_string).collect();
                let count = now.len();
                let is_new = |row: &Value| !known.contains(&row.to_string());
                let new: Vec<Value> = now.into_iter().filter(is_new).collect();
                json!([count, new])
            }
            (_, now) => now,
        };
        changed.insert((*name).to_owned(), now);
    }
    changed.into()
}

/// Whether the original throws a `RefusalError` for it, here or in one of the parts below.
fn is_refusal(error: &ProjectBoardError) -> bool {
    let is_refused_below = matches!(
        error,
        ProjectBoardError::File(BoardFileError::Unreadable(_))
            | ProjectBoardError::Database(RepositoryError::Refused(_))
    );
    error.is_refusal() || is_refused_below
}

/// A step that prepares the next ones. False for one that is recorded.
fn prepare(world: &mut World, step: &[Value]) -> bool {
    let text = |index: usize| step.get(index).and_then(Value::as_str);
    let project = text(1).unwrap_or_default();
    match text(0).unwrap() {
        "file" => {
            let name = if text(2) == Some("team") { TEAM } else { LOCAL };
            world.write(project, name, text(3).unwrap());
        }
        "sql" => {
            for index in 2..step.len() {
                world.sql(project, text(index).unwrap());
            }
        }
        "apply" => {
            world.apply(project);
        }
        "attach" => world.attach(project),
        "restart" => world.restart(),
        "tasks" => {
            let facts = serde_json::from_value(step[1].clone()).unwrap();
            world.facts.replace(facts);
        }
        _ => return false,
    }
    true
}

async fn call(world: &World, step: &[Value]) -> Result<Value, ProjectBoardError> {
    let text = |index: usize| step[index].as_str().unwrap();
    let owned = |index: usize| text(index).to_owned();
    let (service, project) = (&world.service, text(1));
    Ok(match text(0) {
        "create" => json!(service.create(project, owned(2)).await?),
        "duplicate" => json!(service.duplicate(project, owned(2), owned(3)).await?),
        "copy" => {
            let target = CopyTarget {
                project_id: owned(3),
                name: owned(4),
            };
            json!(service.copy_to_project(project, owned(2), target).await?)
        }
        "rename" => json!(service.rename(project, owned(2), owned(3)).await?),
        "reorder" => {
            let order = serde_json::from_value(step[2].clone()).unwrap();
            json!(service.reorder(project, order).await?)
        }
        "delete" => {
            let agreed = step.get(3).cloned();
            let agreed = agreed.map(|ids| serde_json::from_value(ids).unwrap());
            json!(service.delete(project, text(2), agreed.as_ref()).await?)
        }
        "deleteBoth" => {
            let (one, other) = tokio::join!(
                service.delete(project, text(2), None),
                service.delete(project, text(3), None),
            );
            json!([one?, other?])
        }
        "writeBack" => {
            let folder = world.folder(project);
            json!(world.files.write_back_for_project(project, &folder))
        }
        step => panic!("no step {step}"),
    })
}

/// Each list makes its boards with real files and real databases, and leaves the same rows, the same text in both files and
/// the same words for the user as 0.77.0.
#[tokio::test]
async fn a_change_of_a_board_leaves_what_0_77_0_leaves() {
    for case in load(CRATE, "newer/project-board-service") {
        let mut world = World::new();
        let mut recorded = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            if prepare(&mut world, &step) {
                continue;
            }
            let before = PROJECTS.map(|project| world.state(project));
            let answer = match call(&world, &step).await {
                Ok(answer) => answer,
                Err(error) => {
                    let name = if is_refusal(&error) {
                        "RefusalError"
                    } else {
                        "Error"
                    };
                    json!([name, error.to_string()])
                }
            };
            let told = world.told.take().into_iter().flat_map(|change| {
                let reload = json!(["reload", change[0]]);
                [change, reload]
            });
            let told: Vec<Value> = told.collect();
            let after = PROJECTS.iter().zip(&before).map(|(project, before)| {
                let changed = changed(before, world.state(project));
                ((*project).to_owned(), changed)
            });
            let after: Map<String, Value> = after.collect();
            recorded.push(json!([answer, told, after]));
        }
        world.files.detach();
        case.assert_returns(&recorded);
    }
}

#[tokio::test]
async fn reads_the_boards_of_a_database_as_0_77_0_does() {
    for case in load(CRATE, "newer/read-boards") {
        let world = World::new();
        for statements in case.argument::<Vec<String>>(0) {
            world.sql("one", &statements);
        }
        let connection = world.databases.project("one").unwrap();
        let tasks: BTreeSet<String> = case.argument(1);
        case.assert_returns(&read_boards(&connection, &tasks).unwrap());
    }
}
