//! The notes a person writes on an artifact before they are sent: what each points at, and what the agent gets.
//!
//! Every function that changes a draft gives the next one. It gives the same draft where the original does, and
//! whoever saves it or shows its marks looks at that.

use indexmap::IndexMap;
use kangentic_shared_content::artifacts::local_artifacts::MAX_MESSAGE_IMAGES;
use kangentic_shared_content::artifacts::marks::{box_around, shape_boxes, strokes_box};
use kangentic_shared_content::artifacts::viewer_protocol::{
    VIEWER_MAX_STROKES, ViewerMark, ViewerPoint,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ArtifactBoardSize, ArtifactImageInput, ArtifactNoteInput, ArtifactNoteRect,
    ArtifactPickedElement, Number, ViewerRect, ViewerVersionRef, ViewerVersionRefOriginal,
};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::{
    ArtifactNoteImage, ArtifactNoteMark, ArtifactNotePick, ArtifactNotesDraft, ArtifactViewNote,
};
use serde_json::{Map, Value};

/// The most notes one message takes.
pub const MAX_VIEW_NOTES: usize = 50;
/// The most pictures one message takes.
pub const MAX_VIEW_IMAGES: usize = MAX_MESSAGE_IMAGES;
/// The most elements one note points at.
pub const MAX_MARK_PICKS: usize = 12;

/// How far a box may stick out of another and still count as inside it.
const NEST_SLOP_PX: f64 = 2.0;

/// Adds a drawn line to the waiting mark, or starts a new mark on another board.
#[must_use]
pub fn add_stroke(
    draft: &Shared<ArtifactNotesDraft>,
    board: Number,
    board_title: &str,
    points: Vec<ViewerPoint>,
    board_size: Option<ArtifactBoardSize>,
) -> Shared<ArtifactNotesDraft> {
    if points.is_empty() {
        return draft.clone();
    }
    let mut next = ArtifactNotesDraft::clone(draft);
    match &mut next.pending {
        Some(pending) if pending.board == board => {
            let strokes = pending.strokes.get_or_insert_default();
            if strokes.len() >= VIEWER_MAX_STROKES {
                return draft.clone();
            }
            strokes.push(points);
            if board_size.is_some() {
                pending.board_size = board_size;
            }
        }
        pending => {
            *pending = Some(ArtifactNoteMark {
                board,
                board_title: board_title.to_owned(),
                picks: None,
                strokes: Some(vec![points]),
                board_size,
            });
        }
    }
    Shared::new(next)
}

fn holds(outer: &ViewerRect, inner: &ViewerRect) -> bool {
    inner.x.get() >= outer.x.get() - NEST_SLOP_PX
        && inner.y.get() >= outer.y.get() - NEST_SLOP_PX
        && inner.x.get() + inner.width.get() <= outer.x.get() + outer.width.get() + NEST_SLOP_PX
        && inner.y.get() + inner.height.get() <= outer.y.get() + outer.height.get() + NEST_SLOP_PX
}

fn nests(first: &ViewerRect, second: &ViewerRect) -> bool {
    holds(first, second) || holds(second, first)
}

fn same_pick(first: &ArtifactNotePick, second: &ArtifactNotePick) -> bool {
    if first.selector.is_empty() {
        nests(&first.rect, &second.rect)
    } else {
        first.selector == second.selector
    }
}

fn some_picks(picks: Vec<ArtifactNotePick>) -> Option<Vec<ArtifactNotePick>> {
    (!picks.is_empty()).then_some(picks)
}

fn picks_of(mark: &ArtifactNoteMark) -> &[ArtifactNotePick] {
    mark.picks.as_deref().unwrap_or_default()
}

/// Places a clicked element or a box. It replaces what it nests with on the same board, and one that nests with
/// a note already written joins that note.
#[must_use]
pub fn place_pick(
    draft: &Shared<ArtifactNotesDraft>,
    board: Number,
    board_title: &str,
    pick: ArtifactNotePick,
    shown: &ViewerVersionRef,
) -> Shared<ArtifactNotesDraft> {
    let nested_in = |mark: Option<&ArtifactNoteMark>| {
        mark.is_some_and(|mark| {
            mark.board == board
                && picks_of(mark)
                    .iter()
                    .any(|entry| nests(&entry.rect, &pick.rect))
        })
    };
    let hit_notes: Vec<usize> = draft
        .notes
        .iter()
        .enumerate()
        .filter(|(_, note)| note.version == *shown && nested_in(note.mark.as_ref()))
        .map(|(index, _)| index)
        .collect();
    let hit_pending = nested_in(draft.pending.as_ref());
    let keep_unnested = |mark: &ArtifactNoteMark| -> Vec<ArtifactNotePick> {
        picks_of(mark)
            .iter()
            .filter(|entry| !nests(&entry.rect, &pick.rect))
            .cloned()
            .collect()
    };

    let target = hit_notes
        .split_first()
        .and_then(|(index, merged)| Some((draft.notes.get(*index)?, merged)));
    let Some((target, merged)) = target else {
        let pending = match &draft.pending {
            Some(pending) if pending.board == board => {
                let mut picks: Vec<_> = picks_of(pending)
                    .iter()
                    .filter(|entry| !same_pick(entry, &pick) && !nests(&entry.rect, &pick.rect))
                    .cloned()
                    .collect();
                if !hit_pending && picks.len() >= MAX_MARK_PICKS {
                    return draft.clone();
                }
                picks.push(pick);
                ArtifactNoteMark {
                    picks: some_picks(picks),
                    ..pending.clone()
                }
            }
            _ => ArtifactNoteMark {
                board,
                board_title: board_title.to_owned(),
                picks: Some(vec![pick]),
                strokes: None,
                board_size: None,
            },
        };
        return Shared::new(ArtifactNotesDraft {
            notes: draft.notes.clone(),
            pending: Some(pending),
        });
    };
    let Some(target_mark) = &target.mark else {
        return draft.clone();
    };

    let merged_notes: Vec<&ArtifactViewNote> = merged
        .iter()
        .filter_map(|index| draft.notes.get(*index))
        .collect();
    let folded_marks: Vec<&ArtifactNoteMark> = merged_notes
        .iter()
        .filter_map(|note| note.mark.as_ref())
        .chain(draft.pending.as_ref().filter(|_| hit_pending))
        .collect();
    let mut picks = keep_unnested(target_mark);
    picks.extend(folded_marks.iter().flat_map(|mark| keep_unnested(mark)));
    let mut texts = vec![target.text.as_str()];
    texts.extend(
        merged_notes
            .iter()
            .map(|note| note.text.as_str())
            .filter(|text| !text.is_empty()),
    );
    let text = texts.join("\n");
    picks.push(pick);
    let picks = picks.split_off(picks.len().saturating_sub(MAX_MARK_PICKS));
    let strokes: Vec<Vec<ViewerPoint>> = std::iter::once(target_mark)
        .chain(folded_marks.iter().copied())
        .flat_map(|mark| mark.strokes.iter().flatten().cloned())
        .take(VIEWER_MAX_STROKES)
        .collect();
    let board_size = target_mark
        .board_size
        .or_else(|| folded_marks.iter().find_map(|mark| mark.board_size));
    let mark = ArtifactNoteMark {
        picks: some_picks(picks),
        strokes: if strokes.is_empty() {
            target_mark.strokes.clone()
        } else {
            Some(strokes)
        },
        board_size,
        ..target_mark.clone()
    };
    let notes = draft
        .notes
        .iter()
        .enumerate()
        .filter(|(index, _)| !merged.contains(index))
        .map(|(_, note)| {
            if note.id == target.id {
                ArtifactViewNote {
                    text: text.clone(),
                    mark: Some(mark.clone()),
                    ..note.clone()
                }
            } else {
                note.clone()
            }
        })
        .collect();
    Shared::new(ArtifactNotesDraft {
        notes,
        pending: if hit_pending {
            None
        } else {
            draft.pending.clone()
        },
    })
}

/// A clicked element as a note points at it.
#[must_use]
pub fn note_pick(element: &ArtifactPickedElement) -> ArtifactNotePick {
    ArtifactNotePick {
        rect: element.rect,
        selector: element.selector.clone(),
        element_text: (!element.text.is_empty()).then(|| element.text.clone()),
    }
}

/// Drops the waiting mark.
#[must_use]
pub fn clear_pending(draft: &Shared<ArtifactNotesDraft>) -> Shared<ArtifactNotesDraft> {
    if draft.pending.is_none() {
        return draft.clone();
    }
    Shared::new(ArtifactNotesDraft {
        notes: draft.notes.clone(),
        pending: None,
    })
}

/// Whether this text can become a note.
#[must_use]
pub fn can_add_note(draft: &ArtifactNotesDraft, text: &str) -> bool {
    !js::trim(text).is_empty() && draft.notes.len() < MAX_VIEW_NOTES
}

/// Turns the typed text into a note, which takes the waiting mark.
#[must_use]
pub fn add_note(
    draft: &Shared<ArtifactNotesDraft>,
    text: &str,
    version: &ViewerVersionRef,
    id: &str,
) -> Shared<ArtifactNotesDraft> {
    if !can_add_note(draft, text) {
        return draft.clone();
    }
    let mut notes = draft.notes.clone();
    notes.push(ArtifactViewNote {
        id: id.to_owned(),
        text: js::trim(text).to_owned(),
        image: None,
        version: version.clone(),
        mark: draft.pending.clone(),
    });
    Shared::new(ArtifactNotesDraft {
        notes,
        pending: None,
    })
}

/// Adds a picture as a note of its own.
#[must_use]
pub fn add_image_note(
    draft: &Shared<ArtifactNotesDraft>,
    image: ArtifactNoteImage,
    version: &ViewerVersionRef,
    id: &str,
) -> Shared<ArtifactNotesDraft> {
    let images = draft
        .notes
        .iter()
        .filter(|note| note.image.is_some())
        .count();
    if draft.notes.len() >= MAX_VIEW_NOTES || images >= MAX_VIEW_IMAGES {
        return draft.clone();
    }
    draft.with(|next| {
        next.notes.push(ArtifactViewNote {
            id: id.to_owned(),
            text: String::new(),
            image: Some(image),
            version: version.clone(),
            mark: None,
        });
    })
}

/// The number each picture has in the message, by its note's id.
#[must_use]
pub fn image_numbers(notes: &[ArtifactViewNote]) -> IndexMap<String, usize> {
    notes
        .iter()
        .filter(|note| note.image.is_some())
        .enumerate()
        .map(|(index, note)| (note.id.clone(), index + 1))
        .collect()
}

/// Rewrites a note. A blank text leaves the draft as it was. The text it had already makes a new draft.
#[must_use]
pub fn update_note(
    draft: &Shared<ArtifactNotesDraft>,
    note_id: &str,
    text: &str,
) -> Shared<ArtifactNotesDraft> {
    let trimmed = js::trim(text);
    if trimmed.is_empty() {
        return draft.clone();
    }
    draft.with(|next| {
        for note in next.notes.iter_mut().filter(|note| note.id == note_id) {
            trimmed.clone_into(&mut note.text);
        }
    })
}

fn kept(
    draft: &Shared<ArtifactNotesDraft>,
    stays: impl Fn(&ArtifactViewNote) -> bool,
) -> Shared<ArtifactNotesDraft> {
    if draft.notes.iter().all(&stays) {
        return draft.clone();
    }
    draft.with(|next| next.notes.retain(stays))
}

/// Takes a note out.
#[must_use]
pub fn remove_note(
    draft: &Shared<ArtifactNotesDraft>,
    note_id: &str,
) -> Shared<ArtifactNotesDraft> {
    kept(draft, |note| note.id != note_id)
}

/// The draft without the notes that are on their way.
#[must_use]
pub fn without_notes(
    draft: &Shared<ArtifactNotesDraft>,
    note_ids: &[String],
) -> Shared<ArtifactNotesDraft> {
    kept(draft, |note| !note_ids.contains(&note.id))
}

/// Whether there is something to send: a note, or text that would become one.
#[must_use]
pub fn can_send(draft: &ArtifactNotesDraft, text: &str) -> bool {
    !draft.notes.is_empty() || can_add_note(draft, text)
}

fn mark_rect(mark: &ArtifactNoteMark) -> Option<ViewerRect> {
    let mut rects: Vec<ViewerRect> = picks_of(mark).iter().map(|pick| pick.rect).collect();
    rects.extend(mark.strokes.as_deref().and_then(strokes_box));
    box_around(&rects)
}

fn viewer_mark(number: usize, mark: &ArtifactNoteMark, pending: Option<bool>) -> ViewerMark {
    ViewerMark {
        number: number.into(),
        board: mark.board,
        rects: mark
            .picks
            .as_ref()
            .map(|picks| picks.iter().map(|pick| pick.rect).collect()),
        strokes: mark.strokes.clone(),
        pending,
    }
}

/// The marks the viewer draws: those of the shown version, and the waiting one under the next number.
#[must_use]
pub fn viewer_marks(draft: &ArtifactNotesDraft, shown: &ViewerVersionRef) -> Vec<ViewerMark> {
    let mut marks: Vec<ViewerMark> = draft
        .notes
        .iter()
        .enumerate()
        .filter(|(_, note)| note.version == *shown)
        .filter_map(|(index, note)| Some(viewer_mark(index + 1, note.mark.as_ref()?, None)))
        .collect();
    if let Some(pending) = &draft.pending {
        marks.push(viewer_mark(draft.notes.len() + 1, pending, Some(true)));
    }
    marks
}

fn rounded(rect: &ViewerRect) -> ArtifactNoteRect {
    let round = |value: Number| Number::new(js::round(value.get()));
    ArtifactNoteRect {
        x: round(rect.x),
        y: round(rect.y),
        width: round(rect.width),
        height: round(rect.height),
    }
}

/// The note whose version the message has: the first with a text, else the first.
fn lead_note(draft: &ArtifactNotesDraft) -> Option<&ArtifactViewNote> {
    draft
        .notes
        .iter()
        .find(|note| note.image.is_none())
        .or_else(|| draft.notes.first())
}

/// The pictures of the message, numbered from one.
#[must_use]
pub fn images_to_send(draft: &ArtifactNotesDraft) -> Vec<ArtifactImageInput> {
    draft
        .notes
        .iter()
        .filter_map(|note| note.image.as_ref())
        .enumerate()
        .map(|(index, image)| ArtifactImageInput {
            number: (index + 1).into(),
            path: image.path.clone(),
        })
        .collect()
}

/// `texts.filter(Boolean).join(separator)`, and nothing for an empty result.
fn joined<'text>(texts: impl Iterator<Item = &'text str>, separator: &str) -> Option<String> {
    let texts: Vec<&str> = texts.filter(|text| !text.is_empty()).collect();
    (!texts.is_empty()).then(|| texts.join(separator))
}

/// The notes with a text, as the agent gets them. Each keeps its number in the list.
#[must_use]
pub fn notes_to_send(draft: &ArtifactNotesDraft) -> Vec<ArtifactNoteInput> {
    let message_version = lead_note(draft).map(|note| &note.version);
    let input = |(index, note): (usize, &ArtifactViewNote)| {
        let mark = note.mark.as_ref();
        let picks = mark.map(picks_of).unwrap_or_default();
        let drawn: Vec<ArtifactNoteRect> = mark
            .and_then(|mark| mark.strokes.as_deref())
            .map(|strokes| shape_boxes(strokes).iter().map(rounded).collect())
            .unwrap_or_default();
        let has_drawing = !drawn.is_empty();
        ArtifactNoteInput {
            number: (index + 1).into(),
            text: note.text.clone(),
            board: mark.map(|mark| mark.board),
            board_title: mark.map(|mark| mark.board_title.clone()),
            selector: joined(picks.iter().map(|pick| pick.selector.as_str()), ", "),
            element_text: joined(
                picks.iter().filter_map(|pick| pick.element_text.as_deref()),
                "; ",
            ),
            rect: mark.and_then(mark_rect).map(|rect| ArtifactNoteRect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            }),
            drawn: has_drawing.then_some(drawn),
            board_size: mark
                .and_then(|mark| mark.board_size)
                .filter(|_| has_drawing),
            version: (Some(&note.version) != message_version).then(|| note.version.clone()),
        }
    };
    draft
        .notes
        .iter()
        .enumerate()
        .filter(|(_, note)| note.image.is_none())
        .map(input)
        .collect()
}

/// The version the message is about.
#[must_use]
pub fn notes_version(draft: &ArtifactNotesDraft, shown: &ViewerVersionRef) -> ViewerVersionRef {
    lead_note(draft).map_or(shown, |note| &note.version).clone()
}

fn finite(value: Option<&Value>) -> Option<Number> {
    value
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite())
        .map(Number::new)
}

fn text(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str)
}

fn read_version(value: Option<&Value>) -> Option<ViewerVersionRef> {
    if text(value) == Some("original") {
        return Some(ViewerVersionRef::Original(
            ViewerVersionRefOriginal::Original,
        ));
    }
    finite(value)
        .filter(|number| number.get().fract() == 0.0 && number.get() >= 1.0)
        .map(ViewerVersionRef::Number)
}

fn read_rect(value: Option<&Value>) -> Option<ViewerRect> {
    let rect = value?;
    Some(ViewerRect {
        x: finite(rect.get("x"))?,
        y: finite(rect.get("y"))?,
        width: finite(rect.get("width"))?,
        height: finite(rect.get("height"))?,
    })
}

/// A width and height past zero.
fn read_size(value: &Value) -> Option<(Number, Number)> {
    let size = |key: &str| finite(value.get(key)).filter(|size| size.get() > 0.0);
    Some((size("width")?, size("height")?))
}

fn read_strokes(value: Option<&Value>) -> Option<Vec<Vec<ViewerPoint>>> {
    let strokes: Vec<Vec<ViewerPoint>> = value?
        .as_array()?
        .iter()
        .take(VIEWER_MAX_STROKES)
        .filter_map(Value::as_array)
        .map(|stroke| {
            stroke
                .iter()
                .filter_map(|point| {
                    Some(ViewerPoint {
                        x: finite(point.get("x"))?,
                        y: finite(point.get("y"))?,
                    })
                })
                .collect()
        })
        .collect();
    (!strokes.is_empty()).then_some(strokes)
}

fn read_picks(value: Option<&Value>) -> Option<Vec<ArtifactNotePick>> {
    let read = |pick: &Value| {
        Some(ArtifactNotePick {
            rect: read_rect(pick.get("rect"))?,
            selector: text(pick.get("selector"))?.to_owned(),
            element_text: text(pick.get("elementText")).map(str::to_owned),
        })
    };
    some_picks(
        value?
            .as_array()?
            .iter()
            .take(MAX_MARK_PICKS)
            .filter_map(read)
            .collect(),
    )
}

fn read_mark(value: Option<&Value>) -> Option<ArtifactNoteMark> {
    let mark = value?;
    let board = finite(mark.get("board"))
        .filter(|board| board.get().fract() == 0.0 && board.get() >= 0.0)?;
    let picks = read_picks(mark.get("picks"));
    let strokes = read_strokes(mark.get("strokes"));
    if picks.is_none() && strokes.is_none() {
        return None;
    }
    Some(ArtifactNoteMark {
        board,
        board_title: text(mark.get("boardTitle")).unwrap_or_default().to_owned(),
        picks,
        strokes,
        board_size: mark
            .get("boardSize")
            .and_then(read_size)
            .map(|(width, height)| ArtifactBoardSize { width, height }),
    })
}

fn read_image(value: Option<&Value>) -> Option<ArtifactNoteImage> {
    let image = value?;
    let (width, height) = read_size(image)?;
    Some(ArtifactNoteImage {
        path: text(image.get("path"))?.to_owned(),
        thumbnail: text(image.get("thumbnail"))
            .filter(|url| url.starts_with("data:image/"))?
            .to_owned(),
        width,
        height,
    })
}

fn read_note(note: &Map<String, Value>) -> Option<ArtifactViewNote> {
    let id = text(note.get("id"))?.to_owned();
    let note_text = text(note.get("text"))?;
    let version = read_version(note.get("version"))?;
    if let Some(image) = read_image(note.get("image")) {
        return Some(ArtifactViewNote {
            id,
            text: String::new(),
            image: Some(image),
            version,
            mark: None,
        });
    }
    if js::trim(note_text).is_empty() {
        return None;
    }
    Some(ArtifactViewNote {
        id,
        text: note_text.to_owned(),
        image: None,
        version,
        mark: read_mark(note.get("mark")),
    })
}

/// A saved draft, without what cannot be read.
#[must_use]
pub fn read_notes_draft(value: &Value) -> ArtifactNotesDraft {
    let notes = value
        .get("notes")
        .and_then(Value::as_array)
        .map(|notes| {
            notes
                .iter()
                .take(MAX_VIEW_NOTES)
                .filter_map(|entry| read_note(entry.as_object()?))
                .collect()
        })
        .unwrap_or_default();
    ArtifactNotesDraft {
        notes,
        pending: read_mark(value.get("pending")),
    }
}
