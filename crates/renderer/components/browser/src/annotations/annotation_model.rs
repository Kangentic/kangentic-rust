//! The annotations of a pane, with every edit a function from one state to the next.
//!
//! An annotation holds any number of selected elements and drawings under one note. One is active, and every
//! selection and stroke joins it until the next one starts.
//!
//! An edit that changes nothing gives back the same session, equal by [`Shared`]'s identity. The pane saves and
//! draws again only when it gets another one.

use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    BrowserAnnotation, BrowserAnnotationDraft, BrowserAnnotationItem, BrowserAnnotationPoint,
    BrowserAnnotationStroke, BrowserPickedElement, Number,
};
use kangentic_ui_stores_board::Shared;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most annotations one Send carries.
pub const MAX_ANNOTATIONS: usize = 20;

/// A stroke that starts or passes this close to a drawing's ink joins that drawing.
pub const STROKE_JOIN_DISTANCE: f64 = 24.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationSession {
    pub annotations: Vec<Shared<BrowserAnnotation>>,
    pub active_id: Option<String>,
}

/// The session as the pane holds it.
pub type SharedSession = Shared<AnnotationSession>;

impl AnnotationSession {
    fn find(&self, annotation_id: &str) -> Option<&Shared<BrowserAnnotation>> {
        self.annotations
            .iter()
            .find(|annotation| annotation.id == annotation_id)
    }

    /// `activeAnnotation`
    #[must_use]
    pub fn active(&self) -> Option<&Shared<BrowserAnnotation>> {
        self.find(self.active_id.as_deref()?)
    }

    fn is_active(&self, annotation: &BrowserAnnotation) -> bool {
        self.active_id.as_ref() == Some(&annotation.id)
    }

    /// The same session with this annotation in the place of the one with its id.
    fn replacing(&self, next: BrowserAnnotation) -> Self {
        let next = Shared::new(next);
        let put = |annotation: &Shared<BrowserAnnotation>| {
            if annotation.id == next.id {
                next.clone()
            } else {
                annotation.clone()
            }
        };
        Self {
            annotations: self.annotations.iter().map(put).collect(),
            active_id: self.active_id.clone(),
        }
    }

    /// Whether an annotation other than the active one has nothing in it.
    fn has_empty(&self) -> bool {
        self.annotations
            .iter()
            .any(|annotation| !self.is_active(annotation) && is_annotation_empty(annotation))
    }

    /// Drops empty annotations other than the active one.
    fn pruned(mut self) -> Self {
        if self.has_empty() {
            let active_id = self.active_id.clone();
            self.annotations.retain(|annotation| {
                active_id.as_ref() == Some(&annotation.id) || !is_annotation_empty(annotation)
            });
        }
        self
    }
}

/// The session of a saved draft.
#[must_use]
pub fn session_from_draft(draft: Option<BrowserAnnotationDraft>) -> SharedSession {
    let Some(draft) = draft else {
        return SharedSession::default();
    };
    let annotations: Vec<_> = draft
        .annotations
        .into_iter()
        .take(MAX_ANNOTATIONS)
        .map(Shared::new)
        .collect();
    let Some(last) = annotations.last() else {
        return SharedSession::default();
    };
    let named = draft
        .active_id
        .filter(|id| annotations.iter().any(|annotation| annotation.id == *id));
    let active_id = Some(named.unwrap_or_else(|| last.id.clone()));
    Shared::new(AnnotationSession {
        annotations,
        active_id,
    })
}

#[must_use]
pub fn session_to_draft(session: &AnnotationSession) -> BrowserAnnotationDraft {
    let annotations = session.annotations.iter();
    BrowserAnnotationDraft {
        version: Number::from(1),
        annotations: annotations
            .map(|annotation| BrowserAnnotation::clone(annotation))
            .collect(),
        active_id: session.active_id.clone(),
    }
}

#[must_use]
pub fn is_annotation_empty(annotation: &BrowserAnnotation) -> bool {
    annotation.items.is_empty() && trim(&annotation.note).is_empty()
}

fn new_annotation(id: String, note: &str, url: &str) -> BrowserAnnotation {
    BrowserAnnotation {
        id,
        note: note.to_owned(),
        url: url.to_owned(),
        items: Vec::new(),
        capture_id: None,
    }
}

/// The active annotation, and the session with one started when there was none. `None` at the most there can be.
///
/// `pending_note` is what the person typed before the first mark. It becomes the first annotation's note.
fn with_active(
    session: &AnnotationSession,
    url: &str,
    create_id: &mut dyn FnMut() -> String,
    pending_note: &str,
) -> Option<(AnnotationSession, BrowserAnnotation)> {
    if let Some(active) = session.active() {
        return Some((session.clone(), BrowserAnnotation::clone(active)));
    }
    if session.annotations.len() >= MAX_ANNOTATIONS {
        return None;
    }
    let note = if session.annotations.is_empty() {
        pending_note
    } else {
        ""
    };
    let created = new_annotation(create_id(), note, url);
    let mut started = session.clone();
    started.active_id = Some(created.id.clone());
    started.annotations.push(Shared::new(created.clone()));
    Some((started, created))
}

/// Adds a selected element to the active annotation, or takes it out when it is there already.
#[must_use]
pub fn toggle_element(
    session: &SharedSession,
    element: BrowserPickedElement,
    url: &str,
    create_id: &mut dyn FnMut() -> String,
    pending_note: &str,
) -> SharedSession {
    let Some((started, mut active)) = with_active(session, url, create_id, pending_note) else {
        return session.clone();
    };
    if active.items.is_empty() {
        url.clone_into(&mut active.url);
    }
    let held = active.items.iter().position(|item| {
        matches!(item, BrowserAnnotationItem::Element { element: held, .. } if held.selector == element.selector)
    });
    if let Some(place) = held {
        active.items.remove(place);
    } else {
        let id = create_id();
        active
            .items
            .push(BrowserAnnotationItem::Element { id, element });
    }
    Shared::new(started.replacing(active).pruned())
}

fn distance_to_stroke(point: &BrowserAnnotationPoint, stroke: &BrowserAnnotationStroke) -> f64 {
    let distance = |other: &BrowserAnnotationPoint| {
        let x = (other.x - point.x).get();
        let y = (other.y - point.y).get();
        // Not `hypot`, which rounds the last digit differently.
        (x * x + y * y).sqrt()
    };
    stroke.iter().map(distance).fold(f64::INFINITY, f64::min)
}

/// Whether any point of a new stroke comes within the join distance of the drawing's ink.
#[must_use]
pub fn stroke_joins_drawing(
    stroke: &BrowserAnnotationStroke,
    drawing: &[BrowserAnnotationStroke],
) -> bool {
    stroke.iter().any(|point| {
        drawing
            .iter()
            .any(|existing| distance_to_stroke(point, existing) <= STROKE_JOIN_DISTANCE)
    })
}

/// Adds a stroke to the active annotation. One that touches a drawing joins it, so an arrow's head and its shaft
/// have one badge. Any other starts a drawing of its own.
#[must_use]
pub fn add_stroke(
    session: &SharedSession,
    stroke: BrowserAnnotationStroke,
    url: &str,
    create_id: &mut dyn FnMut() -> String,
    pending_note: &str,
) -> SharedSession {
    if stroke.is_empty() {
        return session.clone();
    }
    let Some((started, mut active)) = with_active(session, url, create_id, pending_note) else {
        return session.clone();
    };
    if active.items.is_empty() {
        url.clone_into(&mut active.url);
    }
    let joined = active.items.iter().position(|item| {
        matches!(item, BrowserAnnotationItem::Drawing { strokes, .. } if stroke_joins_drawing(&stroke, strokes))
    });
    let mut drawing = match joined {
        // It moves to the end, so that Undo takes it first.
        Some(place) => active.items.remove(place),
        None => BrowserAnnotationItem::Drawing {
            id: create_id(),
            strokes: Vec::new(),
        },
    };
    if let BrowserAnnotationItem::Drawing { strokes, .. } = &mut drawing {
        strokes.push(stroke);
    }
    active.items.push(drawing);
    Shared::new(started.replacing(active))
}

/// Takes the last mark of the active annotation: the last stroke of its last drawing, or its last element.
///
/// An annotation left with nothing and no note goes with it, and the one before it becomes active. A new one
/// with nothing in it holds no mark, so Undo goes past it to the last mark before.
#[must_use]
pub fn undo_last_mark(session: &SharedSession) -> SharedSession {
    let Some(active) = session.active().or(session.annotations.last()) else {
        return session.clone();
    };
    let mut undone = BrowserAnnotation::clone(active);
    let Some(last) = undone.items.last_mut() else {
        if !is_annotation_empty(active) || session.annotations.len() < 2 {
            return session.clone();
        }
        let without_empty = remove_annotation(session, &active.id);
        let undone = undo_last_mark(&without_empty);
        return if undone == without_empty {
            session.clone()
        } else {
            undone
        };
    };
    match last {
        BrowserAnnotationItem::Drawing { strokes, .. } if strokes.len() > 1 => {
            strokes.pop();
        }
        _ => {
            undone.items.pop();
        }
    }
    let annotation_id = undone.id.clone();
    let mut next = session.replacing(undone);
    next.active_id = Some(annotation_id.clone());
    drop_if_empty(Shared::new(next), &annotation_id)
}

/// Whether Undo has a mark to take.
#[must_use]
pub fn can_undo_last_mark(session: &SharedSession) -> bool {
    undo_last_mark(session) != *session
}

fn drop_if_empty(session: SharedSession, annotation_id: &str) -> SharedSession {
    if session
        .find(annotation_id)
        .is_some_and(|annotation| is_annotation_empty(annotation))
    {
        remove_annotation(&session, annotation_id)
    } else {
        session
    }
}

#[must_use]
pub const fn is_element(item: &BrowserAnnotationItem) -> bool {
    matches!(item, BrowserAnnotationItem::Element { .. })
}

/// The id of an item.
#[must_use]
pub fn item_id(item: &BrowserAnnotationItem) -> Option<&str> {
    match item {
        BrowserAnnotationItem::Element { id, .. } | BrowserAnnotationItem::Drawing { id, .. } => {
            Some(id)
        }
        BrowserAnnotationItem::Unknown(value) => value.get("id").and_then(Value::as_str),
    }
}

#[must_use]
pub fn remove_item(
    session: &SharedSession,
    annotation_id: &str,
    item_id_to_remove: &str,
) -> SharedSession {
    let Some(annotation) = session.find(annotation_id) else {
        return session.clone();
    };
    let mut next = BrowserAnnotation::clone(annotation);
    next.items
        .retain(|item| item_id(item) != Some(item_id_to_remove));
    drop_if_empty(Shared::new(session.replacing(next)), annotation_id)
}

#[must_use]
pub fn remove_annotation(session: &SharedSession, annotation_id: &str) -> SharedSession {
    let place = session
        .annotations
        .iter()
        .position(|annotation| annotation.id == annotation_id);
    let Some(place) = place else {
        return session.clone();
    };
    let mut next = AnnotationSession::clone(session);
    next.annotations
        .retain(|annotation| annotation.id != annotation_id);
    if next.active_id.as_deref() == Some(annotation_id) {
        let before = next.annotations.get(place.saturating_sub(1));
        next.active_id = before.map(|annotation| annotation.id.clone());
    }
    Shared::new(next)
}

#[must_use]
pub fn set_note(session: &SharedSession, annotation_id: &str, note: &str) -> SharedSession {
    match session.find(annotation_id) {
        Some(annotation) if annotation.note != note => {
            Shared::new(session.replacing(BrowserAnnotation {
                note: note.to_owned(),
                ..BrowserAnnotation::clone(annotation)
            }))
        }
        _ => session.clone(),
    }
}

#[must_use]
pub fn activate(session: &SharedSession, annotation_id: &str) -> SharedSession {
    if session.active_id.as_deref() == Some(annotation_id) || session.find(annotation_id).is_none()
    {
        return session.clone();
    }
    let next = AnnotationSession {
        annotations: session.annotations.clone(),
        active_id: Some(annotation_id.to_owned()),
    };
    Shared::new(next.pruned())
}

/// Whether the "New annotation" row shows: there is room, and the active one has something in it.
#[must_use]
pub fn can_start_next(session: &AnnotationSession) -> bool {
    session.annotations.len() < MAX_ANNOTATIONS
        && session
            .active()
            .is_none_or(|active| !is_annotation_empty(active))
}

/// Starts the next annotation and makes it active. An empty active one already is the next one.
#[must_use]
pub fn start_next(
    session: &SharedSession,
    url: &str,
    create_id: &mut dyn FnMut() -> String,
) -> SharedSession {
    if !can_start_next(session) {
        return session.clone();
    }
    let created = new_annotation(create_id(), "", url);
    let mut next = AnnotationSession::clone(session);
    next.active_id = Some(created.id.clone());
    next.annotations.push(Shared::new(created));
    Shared::new(next.pruned())
}

/// Points an annotation, and every one that kept `previous_id`, at a newer capture of the same view.
#[must_use]
pub fn replace_capture(
    session: &SharedSession,
    previous_id: Option<&str>,
    next_id: &str,
    annotation_id: &str,
) -> SharedSession {
    let previous_id = previous_id.filter(|id| !id.is_empty());
    let point = |annotation: &Shared<BrowserAnnotation>| {
        let kept_it = previous_id.is_some() && annotation.capture_id.as_deref() == previous_id;
        if annotation.id == annotation_id || kept_it {
            annotation.with(|annotation| annotation.capture_id = Some(next_id.to_owned()))
        } else {
            annotation.clone()
        }
    };
    Shared::new(AnnotationSession {
        annotations: session.annotations.iter().map(point).collect(),
        active_id: session.active_id.clone(),
    })
}

/// The annotations Send carries: every one with a mark or a note.
#[must_use]
pub fn sendable_annotations(session: &AnnotationSession) -> Vec<Shared<BrowserAnnotation>> {
    let annotations = session.annotations.iter();
    annotations
        .filter(|annotation| !is_annotation_empty(annotation))
        .cloned()
        .collect()
}

/// Whether two addresses are one page, which the part after `#` does not change.
#[must_use]
pub fn same_page(left: &str, right: &str) -> bool {
    left.split('#').next() == right.split('#').next()
}
