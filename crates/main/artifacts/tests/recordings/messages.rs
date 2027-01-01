//! What the Artifacts view tells an agent, and the notes it accepts.

use kangentic_artifacts::artifacts::outside::WireframeBoard;
use kangentic_artifacts::delivery::messages::{
    MessageBrief, MessageFiles, MessageImage, OwnersInput, build_brief_message, build_edit_message,
    build_notes_message, build_publish_message, format_note, wireframe_line,
};
use kangentic_artifacts::delivery::note_input::checked_notes;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{ArtifactNoteInput, LocalArtifact, ViewerVersionRef};
use serde_json::Value;

use super::support::load;

/// The `ArtifactMessageBrief` of a recording.
struct About {
    given: Value,
    files: Option<MessageFiles>,
    wireframes: Vec<WireframeBoard>,
    note_ids: Vec<String>,
}

fn wireframes(boards: &Value) -> Vec<WireframeBoard> {
    let boards = boards.as_array().into_iter().flatten();
    let boards = boards.map(|board| WireframeBoard {
        index: usize::try_from(board["index"].as_u64().unwrap()).unwrap(),
        title: board["title"].as_str().unwrap().to_owned(),
    });
    boards.collect()
}

fn texts(value: &Value) -> Vec<String> {
    let texts = value.as_array().into_iter().flatten();
    texts
        .map(|text| text.as_str().unwrap().to_owned())
        .collect()
}

impl About {
    fn of(case: &Case, index: usize) -> Self {
        let given = case.raw_argument(index).cloned().unwrap_or_default();
        Self {
            files: given["files"]["folder"]
                .as_str()
                .map(|folder| MessageFiles {
                    folder: folder.to_owned(),
                    board_files: texts(&given["files"]["boardFiles"]),
                }),
            wireframes: wireframes(&given["wireframeBoards"]),
            note_ids: texts(&given["noteIds"]),
            given,
        }
    }

    fn brief(&self) -> MessageBrief<'_> {
        let text = |name: &str| self.given[name].as_str();
        let flag = |name: &str| self.given[name] == true;
        MessageBrief {
            brief: text("brief"),
            guide: text("guide"),
            original_boards: usize::try_from(self.given["originalBoards"].as_u64().unwrap_or(0))
                .unwrap(),
            files: self.files.as_ref(),
            drawing_folder: text("drawingFolder"),
            calls_run_in_order: flag("callsRunInOrder"),
            wireframe_boards: &self.wireframes,
            design_kit: text("designKit"),
            relayed_by_task_agent: flag("relayedByTaskAgent"),
            note_ids: &self.note_ids,
        }
    }
}

fn images(case: &Case, index: usize) -> Vec<MessageImage> {
    let images = case.raw_argument(index).and_then(Value::as_array);
    let images = images.into_iter().flatten().map(|image| MessageImage {
        number: serde_json::from_value(image["number"].clone()).unwrap(),
        path: image["path"].as_str().unwrap().to_owned(),
    });
    images.collect()
}

#[test]
fn a_message_reads_as_the_original_one() {
    for case in load("note-lines") {
        let files = case.raw_argument(1).map(texts).unwrap_or_default();
        case.assert_returns(&format_note(&case.argument(0), &files));
    }
    for case in load("wireframe-lines") {
        case.assert_returns(&wireframe_line(&wireframes(case.raw_argument(0).unwrap())));
    }
    for case in load("newer/brief-messages") {
        let about = About::of(&case, 1);
        case.assert_returns(&build_brief_message(
            &case.argument::<String>(0),
            &about.brief(),
        ));
    }
    for case in load("newer/notes-messages") {
        let artifact: LocalArtifact = case.argument(0);
        let version: Option<ViewerVersionRef> = case.argument(1);
        let notes: Vec<ArtifactNoteInput> = case.argument(2);
        let (about, images) = (About::of(&case, 4), images(&case, 5));
        let input = OwnersInput {
            notes: &notes,
            capture: case.raw_argument(3).and_then(Value::as_str),
            images: &images,
        };
        let message = build_notes_message(&artifact, version.as_ref(), &input, &about.brief());
        case.assert_returns(&message);
    }
    for case in load("publish-messages") {
        let brief = case.raw_argument(3).and_then(Value::as_str);
        let calls: Vec<String> = case.argument(2);
        case.assert_returns(&build_publish_message(
            &case.argument(0),
            case.argument(1),
            &calls,
            brief,
        ));
    }
    for case in load("newer/edit-messages") {
        let artifact: LocalArtifact = case.argument(0);
        let notes: Vec<ArtifactNoteInput> = case.argument(1);
        let (about, images) = (About::of(&case, 3), images(&case, 4));
        let input = OwnersInput {
            notes: &notes,
            capture: case.raw_argument(2).and_then(Value::as_str),
            images: &images,
        };
        case.assert_returns(&build_edit_message(&artifact, &input, &about.brief()));
    }
}

#[test]
fn takes_only_notes_that_are_notes() {
    for case in load("checked-notes") {
        case.assert_returns(&checked_notes(case.raw_argument(0)));
    }
}
