//! The links on a task.

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{TaskArtifact, TaskArtifactInput};
use serde_json::{Value, json};

use crate::CommandError;
use crate::artifacts::artifact_params::{
    already_linked_notes, check_artifact_room, format_artifact_lines, parse_artifact_inputs,
    parse_artifact_renames, parse_artifact_urls, unknown_artifact_urls,
};

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name).into_iter().collect()
}

/// The first argument, which can be missing.
fn list_of(case: &Case) -> Option<Value> {
    case.raw_argument(0)
        .cloned()
        .filter(|value| *value != json!({ "$js": "undefined" }))
}

fn or_error<T: serde::Serialize>(answer: Result<Option<T>, CommandError>) -> Value {
    match answer {
        Ok(answer) => json!(answer),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

#[test]
fn the_links_a_tool_sends_are_checked() {
    for case in cases("parse-artifact-inputs") {
        let list = list_of(&case);
        let answer = parse_artifact_inputs(list.as_ref(), &case.argument::<String>(1));
        case.assert_returns(&or_error(answer));
    }
    for case in cases("parse-artifact-urls") {
        let list = list_of(&case);
        let answer = parse_artifact_urls(list.as_ref(), &case.argument::<String>(1));
        case.assert_returns(&or_error(answer));
    }
    for case in cases("parse-artifact-renames") {
        let list = list_of(&case);
        let renames = parse_artifact_renames(list.as_ref(), &case.argument::<String>(1));
        let as_json =
            |renames: Vec<crate::artifacts::artifact_params::ArtifactRename>| -> Vec<Value> {
                let renames = renames.into_iter();
                renames
                    .map(|rename| json!({ "url": rename.url, "name": rename.name }))
                    .collect()
            };
        case.assert_returns(&or_error(renames.map(|renames| renames.map(as_json))));
    }
}

#[test]
fn added_links_are_compared_with_the_ones_there() {
    for case in cases("already-linked-notes") {
        let held: Vec<TaskArtifact> = case.argument(0);
        let added: Vec<TaskArtifactInput> = case.argument(1);
        case.assert_returns(&already_linked_notes(
            &held,
            &added,
            &case.argument::<Vec<String>>(2),
        ));
    }
    for case in cases("unknown-artifact-urls") {
        let held: Vec<TaskArtifact> = case.argument(0);
        case.assert_returns(&unknown_artifact_urls(
            &held,
            &case.argument::<Vec<String>>(1),
        ));
    }
    for case in cases("artifact-room") {
        let held: Vec<TaskArtifact> = case.argument(0);
        let added: Vec<TaskArtifactInput> = case.argument(1);
        let room = check_artifact_room(&held, &added, &case.argument::<Vec<String>>(2));
        case.assert_returns(&room.err().map(|error| error.to_string()));
    }
    for case in cases("artifact-lines") {
        case.assert_returns(&format_artifact_lines(
            &case.argument::<Vec<TaskArtifact>>(0),
        ));
    }
}
