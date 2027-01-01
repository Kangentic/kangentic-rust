//! The notes of the Artifacts view, checked before any of them reaches an agent's prompt.

use kangentic_shared_content::artifacts::viewer_protocol::VIEWER_MAX_STROKES;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    ArtifactBoardSize, ArtifactNoteInput, ArtifactNoteRect, Number, ViewerVersionRef,
    ViewerVersionRefOriginal,
};
use serde_json::Value;

use crate::js::cut;

const MAX_NOTES: usize = 50;
const MAX_NOTE_CHARACTERS: usize = 4_000;

fn number(value: Option<&Value>) -> Option<f64> {
    value?.as_f64()
}

fn floored(value: f64) -> Number {
    Number::new(value.floor())
}

/// The start of a text. `None` for anything else.
fn short(value: Option<&Value>, units: usize) -> Option<String> {
    Some(cut(value?.as_str()?, units).into_owned())
}

/// `original`, or the number of a version. `None` for anything else.
pub(crate) fn checked_version(value: Option<&Value>) -> Option<ViewerVersionRef> {
    if value?.as_str() == Some("original") {
        return Some(ViewerVersionRef::Original(
            ViewerVersionRefOriginal::Original,
        ));
    }
    let version = number(value).filter(|version| *version >= 1.0)?;
    Some(ViewerVersionRef::Number(floored(version)))
}

fn checked_rect(value: Option<&Value>) -> Option<ArtifactNoteRect> {
    let side = |name| number(value?.get(name)).map(Number::new);
    Some(ArtifactNoteRect {
        x: side("x")?,
        y: side("y")?,
        width: side("width")?,
        height: side("height")?,
    })
}

fn checked_board_size(value: Option<&Value>) -> Option<ArtifactBoardSize> {
    let side = |name| {
        number(value?.get(name))
            .filter(|side| *side > 0.0)
            .map(Number::new)
    };
    Some(ArtifactBoardSize {
        width: side("width")?,
        height: side("height")?,
    })
}

fn checked_note(note: &Value) -> Option<ArtifactNoteInput> {
    let field = |name| note.get(name);
    let text = field("text")?
        .as_str()
        .filter(|text| !trim(text).is_empty())?;
    let shapes = field("drawn")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    let drawn: Vec<_> = shapes
        .take(VIEWER_MAX_STROKES)
        .filter_map(|shape| checked_rect(Some(shape)))
        .collect();
    let drew = !drawn.is_empty();
    Some(ArtifactNoteInput {
        number: floored(number(field("number"))?),
        text: cut(text, MAX_NOTE_CHARACTERS).into_owned(),
        board: number(field("board"))
            .filter(|board| *board >= 0.0)
            .map(floored),
        board_title: short(field("boardTitle"), 200),
        selector: short(field("selector"), 300),
        element_text: short(field("elementText"), 120),
        rect: checked_rect(field("rect")),
        drawn: drew.then_some(drawn),
        board_size: checked_board_size(field("boardSize")).filter(|_| drew),
        version: checked_version(field("version")),
    })
}

/// `checkedNotes(value)`: the notes that are notes, in their order.
#[must_use]
pub fn checked_notes(value: Option<&Value>) -> Vec<ArtifactNoteInput> {
    let notes = value.and_then(Value::as_array).into_iter().flatten();
    notes.take(MAX_NOTES).filter_map(checked_note).collect()
}
