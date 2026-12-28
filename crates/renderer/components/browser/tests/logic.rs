//! The plain functions beside what the originals answered. `fixtures/record.ts` has the cases.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a case that does not read as expected fails its test"
)]

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{
    BrowserAnnotationDraft, BrowserAnnotationStroke, BrowserCrashKind, BrowserPickedElement,
};
use kangentic_ui_browser::annotations::annotation_model::{
    SharedSession, activate, add_stroke, can_start_next, can_undo_last_mark, remove_annotation,
    remove_item, replace_capture, same_page, sendable_annotations, session_from_draft,
    session_to_draft, set_note, start_next, stroke_joins_drawing, toggle_element, undo_last_mark,
};
use kangentic_ui_browser::browser_badge_kind::browser_badge_kind;
use kangentic_ui_browser::browser_empty_state::normalize_url;
use kangentic_ui_browser::browser_url_resolution::resolve_browser_url;
use serde::{Deserialize, Serialize};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// One edit, with the fields it needs.
#[derive(Deserialize)]
struct Edit {
    edit: String,
    element: Option<BrowserPickedElement>,
    stroke: Option<BrowserAnnotationStroke>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    annotation: String,
    #[serde(default)]
    item: String,
    previous: Option<String>,
    #[serde(default)]
    next: String,
}

impl Edit {
    fn run(&self, session: &SharedSession, create_id: &mut dyn FnMut() -> String) -> SharedSession {
        let Self {
            url,
            note,
            annotation,
            ..
        } = self;
        match self.edit.as_str() {
            "toggle" => {
                toggle_element(session, self.element.clone().unwrap(), url, create_id, note)
            }
            "stroke" => add_stroke(session, self.stroke.clone().unwrap(), url, create_id, note),
            "undo" => undo_last_mark(session),
            "remove-item" => remove_item(session, annotation, &self.item),
            "remove" => remove_annotation(session, annotation),
            "note" => set_note(session, annotation, note),
            "activate" => activate(session, annotation),
            "next" => start_next(session, url, create_id),
            "capture" => replace_capture(session, self.previous.as_deref(), &self.next, annotation),
            other => panic!("no edit {other}"),
        }
    }
}

/// What holds after an edit.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct After {
    same: bool,
    kept: Vec<bool>,
    session: SharedSession,
    can_undo: bool,
    can_start_next: bool,
    active: Option<String>,
    sendable: Vec<String>,
}

#[test]
fn every_edit_of_a_session_gives_what_the_original_gives() {
    for case in cases("model") {
        let mut session: SharedSession = case.argument(0);
        let mut ids = 0;
        let mut create_id = || {
            ids += 1;
            format!("id-{ids}")
        };
        let edits: Vec<Edit> = case.argument(1);
        let after = edits.into_iter().map(|edit| {
            let next = edit.run(&session, &mut create_id);
            let kept = next.annotations.iter();
            let after = After {
                same: next == session,
                kept: kept
                    .map(|annotation| session.annotations.contains(annotation))
                    .collect(),
                can_undo: can_undo_last_mark(&next),
                can_start_next: can_start_next(&next),
                active: next.active().map(|annotation| annotation.id.clone()),
                sendable: sendable_annotations(&next)
                    .iter()
                    .map(|annotation| annotation.id.clone())
                    .collect(),
                session: next.clone(),
            };
            session = next;
            after
        });
        case.assert_returns(&after.collect::<Vec<_>>());
    }
}

#[test]
fn a_draft_comes_back_as_it_was_saved() {
    for case in cases("draft") {
        let draft: Option<BrowserAnnotationDraft> = case.argument(0);
        case.assert_returns(&session_to_draft(&session_from_draft(draft)));
    }
}

#[test]
fn a_stroke_joins_the_drawing_it_touches() {
    for case in cases("stroke-joins") {
        let stroke: BrowserAnnotationStroke = case.argument(0);
        let drawing: Vec<BrowserAnnotationStroke> = case.argument(1);
        case.assert_returns(&stroke_joins_drawing(&stroke, &drawing));
    }
}

#[test]
fn two_addresses_are_one_page() {
    for case in cases("same-page") {
        case.assert_returns(&same_page(
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        ));
    }
}

#[test]
fn the_badge_of_the_browser_button() {
    for case in cases("badge-kind") {
        let crash: Option<BrowserCrashKind> = case.argument(0);
        case.assert_returns(&browser_badge_kind(crash, case.argument(1)).as_str());
    }
}

#[test]
fn the_address_a_pane_opens_on() {
    for case in cases("resolve-url") {
        let (task, project): (Option<String>, Option<String>) =
            (case.argument(0), case.argument(1));
        case.assert_returns(&resolve_browser_url(task.as_deref(), project.as_deref()));
    }
}

#[test]
fn the_address_a_person_types() {
    for case in cases("normalize-url") {
        case.assert_returns(&normalize_url(&case.argument::<String>(0)));
    }
}
