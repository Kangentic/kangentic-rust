//! `ArtifactDetail` of `ArtifactsView.tsx`: the open artifact, its canvas and everything that floats over it.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared as SharedFuture};
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::local_artifacts::{
    latest_version, shown_pdf, version_revision, versions_before,
};
use kangentic_shared_content::artifacts::marks::mark_box;
use kangentic_shared_content::artifacts::viewer_protocol::{
    ViewerInsets, ViewerMarkPlaces, ViewerPlace, ViewerPoint, ViewerPressedTool, ViewerTheme,
    ViewerTool, ViewerToolKeys, ViewerZoomKey,
};
use kangentic_shared_content::keybindings::registry::effective_combo;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ArtifactBoardSize, ArtifactPickedElement, ArtifactSendInput, ArtifactSendInputKind,
    ArtifactSendResult, ArtifactSendResultOutcome, LocalArtifact, LocalArtifactOriginalKind,
    LocalArtifactVersion, Number, OrUnknown, ThemeBase, ThemeMode, ViewerFit, ViewerRect,
    ViewerVersionRef,
};
use kangentic_ui_board::browser_page::BrowserPage;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::portal::Portal;
use kangentic_ui_common::page::{self, SizeWatch, use_element_ref};
use kangentic_ui_hooks::format::format_bytes::format_bytes;
use kangentic_ui_hooks::input::InputEvent;
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, When, use_keybinding};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{GALLERY_THUMBNAILS, PENCIL_SPARKLES};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::local_artifacts::{
    ArtifactSendOnItsWay, artifact_send_key, artifact_still_key, local_artifacts_key,
};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use kangentic_ui_stores_board::sessions::{ArtifactsTypedText, ArtifactsVersion, EditedNote};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::focus_is_in_typing_surface;
use wasm_bindgen::JsCast;
use web_sys::{File, HtmlElement, HtmlTextAreaElement, KeyboardEvent, KeyboardEventInit};

use super::agent::artifact_agent::ArtifactAgent;
use super::agent::artifact_no_agent_row::ArtifactNoAgentRow;
use super::agent::artifact_tool_choice::{
    artifact_tool_key, artifact_zoom_key, next_artifact_tool, read_artifact_tool,
    store_artifact_tool,
};
use super::artifact_picture_menu::ArtifactPictureMenu;
use super::artifact_toolbar::ArtifactToolbar;
use super::artifact_viewer_frame::{
    ArtifactViewerFrame, ArtifactViewerHandle, ShownMarks, ViewerSays,
};
use super::artifacts_view_model::{
    Building, ORIGINAL, artifact_bytes, building_version_of, shown_version, versions_bytes,
};
use super::designer_sign::DesignerEdge;
use super::floating_pill::{ArtifactPill, FloatingRow, PillDivider};
use super::links::artifact_publish_button::{ArtifactPublishButton, use_publish_button_state};
use super::links::live_link_page::OnLivePageClosed;
use super::links::open_in_default_browser::open_in_default_browser;
use super::notes::artifact_notes_model::{
    MAX_VIEW_IMAGES, add_image_note, add_note, add_stroke, can_add_note, clear_pending,
    image_numbers, images_to_send, note_pick, notes_to_send, notes_version, place_pick,
    remove_note, update_note, viewer_marks, without_notes,
};
use super::notes::artifact_notes_panel::ArtifactNotesPanel;
use super::notes::mark_note_field::MarkNoteField;
use super::notes::message_image::save_message_image;
use super::overview::artifact_card::ArtifactSourceIcon;
use super::overview::zoom_control::ZoomControl;
use super::timeline::artifact_timeline::ArtifactTimeline;
use super::timeline::artifact_version_menu::{
    ArtifactDeleteRequest, ArtifactNameMenu, ArtifactVersionMenu,
};
use super::timeline::use_artifact_timeline::{ArtifactTimelineState, use_artifact_timeline};
use super::use_artifact_picture_menu::{
    ArtifactPictureMenuHandle, ArtifactPictureTarget, copy_artifact_picture,
    use_artifact_picture_menu,
};
use crate::app::{ArtifactsApp, use_artifacts_app, use_life};
use crate::page_state::{is_key_taken, motion_reduced};

/// What floats over the canvas, so the page keeps its content clear of it.
const VIEWER_INSETS: ViewerInsets = insets(38.0, 52.0);
/// A PDF's own bar and pages start under the pills.
const PDF_INSETS: ViewerInsets = insets(60.0, 64.0);
const TIMELINE_BOTTOM: Number = Number::new(248.0);
/// Under a Timeline without its pictures.
const SHORT_TIMELINE_BOTTOM: Number = Number::new(141.0);
/// A lower view than this has no room for the Timeline's pictures.
const SHORT_VIEW_PX: i32 = 300;
/// What a note's field keeps clear of.
const NOTE_FIELD_CLEAR: ViewerInsets = insets(56.0, 72.0);

const fn insets(top: f64, bottom: f64) -> ViewerInsets {
    ViewerInsets {
        top: Number::new(top),
        bottom: Number::new(bottom),
    }
}

/// Changes a signal only when that changes something, as `setState` does.
fn put<T: PartialEq + 'static>(mut signal: Signal<T>, value: T) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

/// A pick that a double click may take back.
struct AddedPick {
    board: Number,
    selector: String,
    before: Shared<ArtifactNotesDraft>,
}

/// The states of the open artifact.
#[derive(Clone, Copy)]
struct DetailState {
    picked: Signal<Option<ViewerVersionRef>>,
    tool: Signal<ViewerTool>,
    zoom: Signal<Option<f64>>,
    fit: Signal<Option<ViewerFit>>,
    places: Signal<Option<ViewerMarkPlaces>>,
    moving: Signal<bool>,
    /// The canvas's page draws the edge of the Designer's sign.
    page_draws_edge: Signal<bool>,
    mark_text: Signal<String>,
    editing: Signal<Option<EditedNote>>,
    /// Counts the marks, and each new one takes the keyboard to the note field.
    mark_count: Signal<u32>,
    message: Signal<String>,
}

/// The pictures of the sends, one after the other.
type LastPicture = SharedFuture<LocalBoxFuture<'static, Option<String>>>;

/// The open artifact as it is drawn now. Its handlers see the values of that drawing, as in the original.
struct Detail {
    app: ArtifactsApp,
    life: Life,
    project_id: String,
    task_id: String,
    artifact: LocalArtifact,
    shown: Option<ViewerVersionRef>,
    latest: Option<Number>,
    send_key: String,
    /// The notes that are not on their way.
    draft: Shared<ArtifactNotesDraft>,
    marks: ShownMarks,
    tool: ViewerTool,
    fit: Option<ViewerFit>,
    picked: Option<ViewerVersionRef>,
    editing: Option<EditedNote>,
    mark_text: String,
    message: String,
    sendable: bool,
    /// The toolbar shows. A click on the canvas does not give its window the keys, so this does not ask for them.
    tools_usable: bool,
    viewer: ArtifactViewerHandle,
    timeline: ArtifactTimelineState,
    picture_menu: ArtifactPictureMenuHandle,
    last_added_pick: Rc<RefCell<Option<AddedPick>>>,
    last_picture: Rc<RefCell<Option<LastPicture>>>,
    onview: EventHandler<ViewerPlace>,
    onback: EventHandler<()>,
    onshowagent: EventHandler<()>,
    onclosewindow: Option<EventHandler<()>>,
    state: DetailState,
}

impl Detail {
    fn sends_now(&self) -> Vec<ArtifactSendOnItsWay> {
        let sends = self
            .app
            .local_artifacts
            .get()
            .sends
            .get(&self.send_key)
            .cloned();
        sends.unwrap_or_default()
    }

    fn not_yet_sent(&self, full: &Shared<ArtifactNotesDraft>) -> Shared<ArtifactNotesDraft> {
        without_notes(full, &note_ids_of(&self.sends_now()))
    }

    fn set_draft(&self, next: Shared<ArtifactNotesDraft>) {
        self.app
            .sessions
            .set_artifact_notes(&self.task_id, &self.artifact.id, next);
    }

    /// The notes of this moment, those on their way with them.
    fn current_draft(&self) -> Shared<ArtifactNotesDraft> {
        let state = self.app.sessions.get();
        let of_task = state.artifacts_notes.get(&self.task_id);
        let draft = of_task.and_then(|notes| notes.get(&self.artifact.id));
        draft.cloned().unwrap_or_else(ArtifactNotesDraft::empty)
    }

    fn new_id(&self) -> String {
        self.app.ids.new_id()
    }

    fn no_mark_text(&self) -> bool {
        js::trim(&self.mark_text).is_empty()
    }

    fn picture_target(
        &self,
        board: Number,
        crop: Option<ViewerRect>,
    ) -> Option<ArtifactPictureTarget> {
        let version = self.shown.clone()?;
        let version_label = match &version {
            ViewerVersionRef::Original(_) => t!("Original"),
            ViewerVersionRef::Number(number) => format!("v{number}"),
        };
        Some(ArtifactPictureTarget {
            artifact_id: self.artifact.id.clone(),
            version,
            board,
            crop,
            label: t!(
                "{artifactName} {versionLabel}",
                artifactName = self.artifact.name.clone(),
                versionLabel = version_label
            ),
        })
    }

    fn open_board_menu(&self, board: Number, number: Number, x: f64, y: f64) {
        let mut marks = self.marks.iter();
        let mark = marks.find(|mark| mark.board == board && mark.number == number);
        let target = mark
            .and_then(mark_box)
            .and_then(|crop| self.picture_target(board, Some(crop)));
        if let Some(target) = target {
            self.picture_menu.open(x, y, target);
        }
    }

    fn copy_board(&self, board: Number) {
        if let Some(target) = self.picture_target(board, None) {
            drop(copy_artifact_picture(
                &self.app,
                &self.project_id,
                &self.task_id,
                target,
            ));
        }
    }

    /// The notes with what is typed in the field of a mark.
    fn draft_with_typed(&self) -> Shared<ArtifactNotesDraft> {
        let mut next = self.current_draft();
        if let Some(editing) = &self.editing {
            next = update_note(&next, &editing.note_id, &editing.text);
        }
        if let Some(shown) = &self.shown
            && next.pending.is_some()
            && can_add_note(&next, &self.mark_text)
        {
            next = add_note(&next, &self.mark_text, shown, &self.new_id());
        }
        next
    }

    fn keep_typed(&self) -> Shared<ArtifactNotesDraft> {
        let next = self.draft_with_typed();
        put(self.state.editing, None);
        if next.pending.is_none() {
            put(self.state.mark_text, String::new());
        }
        next
    }

    /// What a new mark on this board is added to. A mark that waits on another board becomes a note first.
    fn draft_for_mark(&self, board: Number) -> Shared<ArtifactNotesDraft> {
        let now = self.current_draft();
        let waits_elsewhere = now
            .pending
            .as_ref()
            .is_some_and(|pending| pending.board != board);
        if self.editing.is_some() || waits_elsewhere {
            return self.keep_typed();
        }
        now
    }

    fn count_mark(&self) {
        let mut mark_count = self.state.mark_count;
        mark_count += 1;
    }

    fn add_stroke(
        &self,
        board: Number,
        title: &str,
        points: Vec<ViewerPoint>,
        board_size: ArtifactBoardSize,
    ) {
        let base = self.draft_for_mark(board);
        self.set_draft(add_stroke(&base, board, title, points, Some(board_size)));
        self.count_mark();
    }

    /// Gives the notes as they were before.
    fn place_on_board(
        &self,
        board: Number,
        title: &str,
        element: &ArtifactPickedElement,
    ) -> Option<Shared<ArtifactNotesDraft>> {
        let shown = self.shown.as_ref()?;
        let base = self.draft_for_mark(board);
        let mut next = place_pick(&base, board, title, note_pick(element), shown);
        // Taking the last element away would lose the text that is typed for it.
        if base.pending.is_some() && next.pending.is_none() && !self.no_mark_text() {
            next = place_pick(&self.keep_typed(), board, title, note_pick(element), shown);
        }
        if next.pending.is_none() {
            put(self.state.mark_text, String::new());
        }
        self.set_draft(next);
        self.count_mark();
        Some(base)
    }

    fn pick(&self, board: Number, title: &str, element: &ArtifactPickedElement) {
        let before = self.place_on_board(board, title, element);
        self.last_added_pick.replace(before.map(|before| AddedPick {
            board,
            selector: element.selector.clone(),
            before,
        }));
    }

    fn pick_box(&self, board: Number, title: &str, element: &ArtifactPickedElement) {
        self.last_added_pick.take();
        self.place_on_board(board, title, element);
    }

    fn withdraw_pick(&self, board: Number, selector: &str) {
        let Some(added) = self.last_added_pick.take() else {
            return;
        };
        if added.board != board || added.selector != selector {
            return;
        }
        if added.before.pending.is_none() {
            put(self.state.mark_text, String::new());
        }
        self.set_draft(added.before);
    }

    fn drop_mark(&self) {
        put(self.state.mark_text, String::new());
        self.set_draft(clear_pending(&self.current_draft()));
    }

    /// Whether a mark waits with no text, so nothing is lost with it.
    fn mark_is_empty(&self) -> bool {
        self.current_draft().pending.is_some() && self.editing.is_none() && self.no_mark_text()
    }

    fn miss_pick(&self) {
        if self.mark_is_empty() {
            self.drop_mark();
            self.viewer.focus();
        }
    }

    /// The tool as it is now. The canvas can pass on two presses before the view is drawn again.
    fn newest_tool(&self) -> ViewerTool {
        *self.state.tool.peek()
    }

    /// Whether a mark waits, and whether a note is typed at it as it is now.
    fn waiting_mark(&self) -> Option<bool> {
        let waits = self.current_draft().pending.is_some() && self.editing.is_none();
        waits.then(|| !js::trim(&self.state.mark_text.peek()).is_empty())
    }

    fn switch_tool(&self, next: ViewerTool) {
        if next != self.newest_tool() && self.waiting_mark() == Some(false) {
            self.drop_mark();
        }
        put(self.state.tool, next);
        store_artifact_tool(&*self.app.storage, next);
    }

    fn press_tool(&self, pressed: ViewerPressedTool) {
        self.switch_tool(next_artifact_tool(self.newest_tool(), pressed));
    }

    /// Escape turns the lit tool off. A note typed at the waiting mark goes first, on a press of its own, and its
    /// mark and the tool stay. Answers whether it did either.
    fn escape_tool(&self) -> bool {
        if !self.tools_usable || self.newest_tool() == ViewerTool::None {
            return false;
        }
        if self.waiting_mark() == Some(true) {
            put(self.state.mark_text, String::new());
        } else {
            self.switch_tool(ViewerTool::None);
        }
        true
    }

    /// Takes back the last thing that is on: the typed note, the tool, or the live board.
    fn undo_on_canvas(&self) -> bool {
        self.escape_tool() || self.viewer.leave_live()
    }

    /// Escape pressed on the canvas, which the listeners of this page never hear.
    fn on_canvas_escape(&self, from_board: bool) {
        // The page of a live board can make its own up. So one never takes a field from somebody who types, and never
        // closes the window.
        if from_board && focus_is_in_typing_surface(&BrowserPage) {
            return;
        }
        if self.app.elsewhere.is_any_overlay_open() || has_dismissable_layer() {
            // A press on the canvas leaves an open menu up. Its own Escape closes it first.
            press_escape_in_page();
            return;
        }
        if !self.undo_on_canvas()
            && !from_board
            && let Some(onclosewindow) = self.onclosewindow
        {
            onclosewindow.call(());
        }
    }

    fn press_zoom(&self, pressed: ViewerZoomKey) {
        match pressed {
            ViewerZoomKey::Width if self.fit != Some(ViewerFit::Width) => self.viewer.fit_width(),
            ViewerZoomKey::View if self.fit != Some(ViewerFit::View) => self.viewer.fit_view(),
            _ => self.viewer.reset(),
        }
    }

    /// Opens the note of a mark.
    fn open_mark(&self, number: Number) {
        let next = clear_pending(&self.keep_typed());
        put(self.state.mark_text, String::new());
        self.set_draft(next.clone());
        let unsent = self.not_yet_sent(&next);
        let note = unsent
            .notes
            .iter()
            .zip(1_u32..)
            .find(|(_, place)| Number::from(*place) == number);
        if let Some((note, _)) = note {
            put(
                self.state.editing,
                Some(EditedNote {
                    note_id: note.id.clone(),
                    text: note.text.clone(),
                }),
            );
        }
        self.count_mark();
    }

    fn hear(self: &Rc<Self>, says: ViewerSays) {
        match says {
            ViewerSays::View(place) => {
                put(self.state.zoom, Some(place.view.zoom.get()));
                put(self.state.fit, place.view.fit);
                self.onview.call(place);
            }
            ViewerSays::Stroke {
                board,
                board_title,
                points,
                board_size,
            } => self.add_stroke(board, &board_title, points, board_size),
            ViewerSays::Picked {
                board,
                board_title,
                element,
            } => self.pick(board, &board_title, &element),
            ViewerSays::PickMissed => self.miss_pick(),
            ViewerSays::PickWithdrawn { board, selector } => self.withdraw_pick(board, &selector),
            ViewerSays::Boxed {
                board,
                board_title,
                element,
            } => self.pick_box(board, &board_title, &element),
            ViewerSays::Mark(number) => self.open_mark(number),
            ViewerSays::Moving => put(self.state.moving, true),
            ViewerSays::Places(places) => {
                put(self.state.places, Some(places));
                put(self.state.moving, false);
            }
            ViewerSays::Back => self.onback.call(()),
            ViewerSays::Send if self.timeline.open => {}
            ViewerSays::Send => self.send_all(),
            ViewerSays::BoardMenu { board, mark, x, y } => self.open_board_menu(board, mark, x, y),
            ViewerSays::BoardMenuDismissed => self.picture_menu.close(),
            ViewerSays::CopyBoard(board) => self.copy_board(board),
            ViewerSays::ToolKey(tool) => self.press_tool(tool),
            ViewerSays::ZoomKey(key) => self.press_zoom(key),
            ViewerSays::Escape { from_board } => self.on_canvas_escape(from_board),
            ViewerSays::Live(board) => {
                if board.is_some() && self.tool != ViewerTool::None {
                    self.switch_tool(ViewerTool::None);
                }
            }
            ViewerSays::ToggleView => self.onshowagent.call(()),
            ViewerSays::ViewClick => self.timeline.keep(),
            ViewerSays::ViewKey(key) => self.timeline.on_key(key),
            ViewerSays::DrawsEdge => put(self.state.page_draws_edge, true),
        }
    }

    fn toast(&self, variant: ToastVariant, title: String, message: String) {
        self.app
            .toasts
            .add_toast(NewToast::timed(variant, title, message));
    }

    fn add_images(self: &Rc<Self>, files: Vec<File>) {
        let this = Rc::clone(self);
        drop(self.app.start(async move {
            let Some(shown) = &this.shown else {
                return;
            };
            let mut missed = 0_usize;
            for file in files {
                let image = save_message_image(this.app.clone(), file).await;
                let before = this.current_draft();
                let after =
                    image.map(|image| add_image_note(&before, image, shown, &this.new_id()));
                match after.filter(|after| *after != before) {
                    Some(after) => this.set_draft(after),
                    None => missed += 1,
                }
            }
            if missed == 0 {
                return;
            }
            this.toast(
                ToastVariant::Warning,
                t!(
                    "{missed, plural, one {Couldn't add # image} other {Couldn't add # images}}",
                    missed = missed
                ),
                t!(
                    "A message takes up to {MAX_VIEW_IMAGES} images that can be read.",
                    MAX_VIEW_IMAGES = MAX_VIEW_IMAGES
                ),
            );
        }));
    }

    fn report_send_outcome(&self, result: &ArtifactSendResult) {
        let images_left = result.images_not_sent.as_ref().map_or(0, Vec::len);
        if result.outcome == ArtifactSendResultOutcome::Held {
            let message = if images_left > 0 {
                t!("Your images wait in the message box until an agent runs.")
            } else {
                t!("This task's next agent gets your message first.")
            };
            self.toast(ToastVariant::Info, t!("Held for the next agent"), message);
        } else if images_left > 0 {
            self.toast(
                ToastVariant::Warning,
                t!(
                    "{imagesLeft, plural, one {Couldn't send # image} other {Couldn't send # images}}",
                    imagesLeft = images_left
                ),
                t!("Still in the message box to send again."),
            );
        }
    }

    fn end_send(&self, send_id: &str) {
        self.app
            .local_artifacts
            .store()
            .set(|state| state.end_send(&self.send_key, send_id));
    }

    fn send_notes(
        self: &Rc<Self>,
        outgoing: Shared<ArtifactNotesDraft>,
        shown_at_send: &ViewerVersionRef,
    ) {
        let version = notes_version(&outgoing, shown_at_send);
        let kind = if self.latest.is_none() {
            ArtifactSendInputKind::Edit
        } else {
            ArtifactSendInputKind::Notes
        };
        let send_id = self.new_id();
        // The canvas can be pictured with the marks of one message at a time.
        let is_pictured = version == *shown_at_send
            && self.sends_now().iter().all(|send| send.picturing.is_none())
            && self.viewer.is_there();
        self.app.local_artifacts.store().set(|state| {
            let send = ArtifactSendOnItsWay {
                id: send_id.clone(),
                note_ids: outgoing.notes.iter().map(|note| note.id.clone()).collect(),
                picturing: is_pictured.then(|| outgoing.clone()),
            };
            state.begin_send(&self.send_key, send);
        });
        let picture = is_pictured.then(|| {
            let captured = self.viewer.capture();
            let (this, send_id) = (Rc::clone(self), send_id.clone());
            self.app.start(async move {
                let picture = captured.await;
                this.app
                    .local_artifacts
                    .store()
                    .set(|state| state.end_send_picture(&this.send_key, &send_id));
                picture
            })
        });
        // Messages go in the order they were sent, also when a later one has no picture to wait for.
        let before = self.last_picture.take();
        let pictures = async move {
            if let Some(before) = before {
                before.await;
            }
            match picture {
                Some(picture) => picture.await,
                None => None,
            }
        };
        let pictures = pictures.boxed_local().shared();
        self.last_picture.replace(Some(pictures.clone()));
        let this = Rc::clone(self);
        drop(self.app.start(async move {
            let capture = pictures.await;
            let input = ArtifactSendInput {
                kind,
                artifact_id: this.artifact.id.clone(),
                version: Some(version),
                notes: notes_to_send(&outgoing),
                images: Some(images_to_send(&outgoing)),
                capture_png_base64: capture.filter(|capture| !capture.is_empty()),
            };
            let sent = this
                .app
                .local_artifacts
                .send(&this.project_id, &this.task_id, &input)
                .await;
            match sent {
                Ok(result) => {
                    this.report_send_outcome(&result);
                    let taken = ids_taken(&outgoing, &result);
                    this.set_draft(without_notes(&this.current_draft(), &taken));
                }
                Err(error) => {
                    let title = t!("Couldn't send the notes");
                    this.app.toast_failure(ToastVariant::Error, title, &error);
                }
            }
            this.end_send(&send_id);
        }));
    }

    fn send_all(self: &Rc<Self>) {
        let Some(shown) = self.shown.as_ref().filter(|_| self.sendable) else {
            return;
        };
        let mut complete = self.draft_with_typed();
        if can_add_note(&complete, &self.message) {
            complete = add_note(&complete, &self.message, shown, &self.new_id());
        }
        let complete = clear_pending(&complete);
        let outgoing = self.not_yet_sent(&complete);
        if outgoing.notes.is_empty() {
            return;
        }
        let mark_field_open = self.editing.is_some() || self.draft.pending.is_some();
        self.set_draft(complete);
        self.clear_typed();
        self.send_notes(outgoing, shown);
        if mark_field_open {
            self.viewer.focus();
        }
    }

    fn clear_typed(&self) {
        put(self.state.message, String::new());
        put(self.state.mark_text, String::new());
        put(self.state.editing, None);
    }

    /// Asks an agent to make a first version of the Original.
    fn edit(self: &Rc<Self>) {
        let send_id = self.new_id();
        self.app.local_artifacts.store().set(|state| {
            let send = ArtifactSendOnItsWay {
                id: send_id.clone(),
                note_ids: Vec::new(),
                picturing: None,
            };
            state.begin_send(&self.send_key, send);
        });
        let input = ArtifactSendInput {
            kind: ArtifactSendInputKind::Edit,
            artifact_id: self.artifact.id.clone(),
            version: Some(ORIGINAL),
            notes: Vec::new(),
            images: None,
            capture_png_base64: None,
        };
        let sent = self
            .app
            .local_artifacts
            .send(&self.project_id, &self.task_id, &input);
        let this = Rc::clone(self);
        drop(self.app.start(async move {
            match sent.await {
                Ok(result) => this.report_send_outcome(&result),
                Err(error) => {
                    let title = t!("Couldn't start the edit");
                    this.app.toast_failure(ToastVariant::Error, title, &error);
                }
            }
            this.end_send(&send_id);
        }));
    }

    /// The question before a delete.
    fn delete_question(&self, request: ArtifactDeleteRequest) -> (String, String) {
        match request {
            ArtifactDeleteRequest::Version { version } => {
                let mut versions = self.artifact.versions.iter();
                let deleted = versions.find(|entry| entry.number == version);
                let bytes = format_bytes(deleted.map_or(0.0, |entry| entry.bytes.get()));
                let version = version.to_string();
                (
                    t!("Delete v{version}?", version = version.clone()),
                    t!(
                        "Removes v{version} ({bytes}). This can't be undone.",
                        version = version,
                        bytes = bytes
                    ),
                )
            }
            ArtifactDeleteRequest::Previous { version } => {
                let older = versions_before(&self.artifact, version);
                let older: Vec<LocalArtifactVersion> = older.into_iter().cloned().collect();
                let number = |entry: Option<&LocalArtifactVersion>| {
                    entry.map_or(Number::ZERO, |entry| entry.number).to_string()
                };
                let (first, last) = (number(older.first()), number(older.last()));
                let bytes = format_bytes(versions_bytes(&older));
                if first == last {
                    return (
                        t!("Delete v{first}?", first = first.clone()),
                        t!(
                            "Removes v{first} ({bytes}). This can't be undone.",
                            first = first,
                            bytes = bytes
                        ),
                    );
                }
                (
                    t!(
                        "Delete v{first} through v{last}?",
                        first = first,
                        last = last
                    ),
                    t!(
                        "Removes every version before v{version} ({bytes}). This can't be undone.",
                        version = version.to_string(),
                        bytes = bytes
                    ),
                )
            }
            ArtifactDeleteRequest::Artifact => {
                let bytes = format_bytes(artifact_bytes(&self.artifact));
                let message = if self.artifact.original.is_some() {
                    t!(
                        "Removes the original and every version ({bytes}). This can't be undone.",
                        bytes = bytes
                    )
                } else {
                    t!(
                        "Removes every version ({bytes}). This can't be undone.",
                        bytes = bytes
                    )
                };
                (
                    t!("Delete {name}?", name = self.artifact.name.clone()),
                    message,
                )
            }
        }
    }

    async fn delete(&self, request: ArtifactDeleteRequest) -> Result<(), CaughtError> {
        let store = &self.app.local_artifacts;
        let (project_id, task_id, artifact_id) =
            (&self.project_id, &self.task_id, &self.artifact.id);
        match request {
            ArtifactDeleteRequest::Version { version } => {
                store
                    .delete_version(project_id, task_id, artifact_id, version)
                    .await?;
                if self.picked == Some(ViewerVersionRef::Number(version)) && !self.life.is_over() {
                    put(self.state.picked, None);
                }
            }
            ArtifactDeleteRequest::Previous { version } => {
                store
                    .delete_previous_versions(project_id, task_id, artifact_id, version)
                    .await?;
            }
            ArtifactDeleteRequest::Artifact => {
                store
                    .delete_artifact(project_id, task_id, artifact_id)
                    .await?;
                self.set_draft(ArtifactNotesDraft::empty());
                if !self.life.is_over() {
                    self.clear_typed();
                }
                self.app.sessions.set_artifacts_typed(
                    task_id,
                    artifact_id,
                    ArtifactsTypedText::default(),
                    project_id,
                );
            }
        }
        Ok(())
    }

    fn run_delete(self: &Rc<Self>, request: ArtifactDeleteRequest) {
        let this = Rc::clone(self);
        drop(self.app.start(async move {
            if let Err(error) = this.delete(request).await {
                let title = t!("Couldn't delete");
                this.app.toast_failure(ToastVariant::Error, title, &error);
            }
        }));
    }
}

/// What the view shows of the messages on their way.
#[derive(Clone, PartialEq)]
struct SendsShown {
    any: bool,
    note_ids: Vec<String>,
    /// The canvas keeps the marks that are being pictured until they are.
    pictured: Option<Shared<ArtifactNotesDraft>>,
}

impl SendsShown {
    fn of(sends: &[ArtifactSendOnItsWay]) -> Self {
        Self {
            any: !sends.is_empty(),
            note_ids: note_ids_of(sends),
            pictured: sends.iter().find_map(|send| send.picturing.clone()),
        }
    }
}

/// The marks of the notes that are pictured now, or else of those that are not on their way. Put together again with
/// each change of what is saved or shown, and with a send only when it takes notes of the draft along.
fn use_marks(
    saved_draft: &Shared<ArtifactNotesDraft>,
    sends: &SendsShown,
    shown: Option<&ViewerVersionRef>,
) -> ShownMarks {
    let draft = without_notes(saved_draft, &sends.note_ids);
    let taken = (draft != *saved_draft).then(|| sends.note_ids.clone());
    let of = (
        saved_draft.clone(),
        taken,
        sends.pictured.clone(),
        shown.cloned(),
    );
    let kept = use_hook(|| Rc::new(RefCell::new(None)));
    let mut kept = kept.borrow_mut();
    match &*kept {
        Some((kept_of, marks)) if *kept_of == of => ShownMarks::clone(marks),
        _ => {
            let marks =
                shown.map(|shown| viewer_marks(sends.pictured.as_ref().unwrap_or(&draft), shown));
            let marks = ShownMarks::new(marks.unwrap_or_default());
            *kept = Some((of, marks.clone()));
            marks
        }
    }
}

fn note_ids_of(sends: &[ArtifactSendOnItsWay]) -> Vec<String> {
    let note_ids = sends.iter().flat_map(|send| send.note_ids.iter());
    note_ids.cloned().collect()
}

/// The notes that went. One whose image did not go stays, to send again.
fn ids_taken(outgoing: &ArtifactNotesDraft, result: &ArtifactSendResult) -> Vec<String> {
    let left: HashSet<String> = result
        .images_not_sent
        .iter()
        .flatten()
        .map(Number::to_string)
        .collect();
    let numbers = image_numbers(&outgoing.notes);
    let is_taken = |id: &String| {
        let number = numbers.get(id).copied().unwrap_or_default();
        !left.contains(&number.to_string())
    };
    let ids = outgoing.notes.iter().map(|note| note.id.clone());
    ids.filter(is_taken).collect()
}

/// Whether a menu or a card is open that Escape closes, and that is no dialog over the page.
fn has_dismissable_layer() -> bool {
    let layer = page::document()
        .and_then(|document| document.query_selector("[data-dismissable-layer]").ok());
    layer.flatten().is_some()
}

/// Presses Escape in this page for somebody who pressed it on the canvas.
fn press_escape_in_page() {
    let press = KeyboardEventInit::new();
    press.set_key("Escape");
    press.set_bubbles(true);
    press.set_cancelable(true);
    let body = page::document().and_then(|document| document.body());
    if let Some(body) = body
        && let Ok(event) = KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &press)
    {
        // Fails only for an event that is on its way already.
        let _ = body.dispatch_event(&event);
    }
}

const HEADER_BUTTON_CLASS: &str = "flex flex-shrink-0 items-center gap-1.5 whitespace-nowrap rounded px-2 py-1 text-xs text-fg-tertiary transition-colors hover:bg-surface-hover hover:text-fg";

/// One artifact on its canvas.
#[component]
pub(super) fn ArtifactDetail(
    task_id: String,
    project_id: String,
    artifact: LocalArtifact,
    showing: bool,
    owns_keys: bool,
    theme: OrUnknown<ThemeMode>,
    building: Option<Building>,
    initial_view: Option<ViewerPlace>,
    onview: EventHandler<ViewerPlace>,
    onback: EventHandler<()>,
    agent: ArtifactAgent,
    agent_button: Element,
    onshowagent: EventHandler<()>,
    /// Closes the window, in one of its own.
    onclosewindow: Option<EventHandler<()>>,
    designer_working: bool,
) -> Element {
    let app = use_artifacts_app();
    let is_mac = use_outside().is_mac();
    let screens = use_hook(Screens::here);
    let life = use_life();
    let artifact_id = artifact.id.clone();
    let mut picked = use_signal(|| None::<ViewerVersionRef>);
    use_effect_on((task_id.clone(), artifact_id.clone(), picked()), {
        let sessions = app.sessions.clone();
        move |(task_id, artifact_id, picked)| {
            let version = ArtifactsVersion {
                artifact_id: artifact_id.clone(),
                version: picked.clone(),
            };
            sessions.set(|state| state.set_artifacts_picked(task_id, Some(version)));
            let task_id = task_id.clone();
            Subscription::new(move || {
                drop(sessions.set(|state| state.set_artifacts_picked(&task_id, None)))
            })
        }
    });
    let of_task = task_id.clone();
    let show_request = use_store(app.sessions.store(), move |state| {
        state.artifacts_show_version.get(&of_task).cloned()
    });
    use_effect_on((show_request, artifact.clone(), task_id.clone()), {
        let sessions = app.sessions.clone();
        move |(show_request, artifact, task_id)| {
            let Some(request) = show_request
                .as_ref()
                .filter(|request| request.artifact_id == artifact.id)
            else {
                return;
            };
            let is_held = match &request.version {
                None => true,
                Some(ViewerVersionRef::Original(_)) => artifact.original.is_some(),
                Some(ViewerVersionRef::Number(number)) => artifact
                    .versions
                    .iter()
                    .any(|entry| entry.number == *number),
            };
            if is_held {
                put(picked, request.version.clone());
            }
            sessions.set(|state| state.set_artifacts_show_version(task_id, None));
        }
    });
    let mut pending_delete = use_signal(|| None::<ArtifactDeleteRequest>);
    let shown = shown_version(&artifact, picked().as_ref());
    let shown_number = match shown {
        Some(ViewerVersionRef::Number(number)) => Some(number),
        _ => None,
    };
    let shown_revision = shown_number.and_then(|number| {
        let version = artifact
            .versions
            .iter()
            .find(|entry| entry.number == number)?;
        version_revision(&version.saved_at)
    });
    let has_agent = agent.available;
    let tool = use_signal(|| read_artifact_tool(&*app.storage));
    let latest = latest_version(&artifact);
    let zoom = use_signal(|| initial_view.as_ref().map(|place| place.view.zoom.get()));
    let fit = use_signal(|| initial_view.as_ref().and_then(|place| place.view.fit));
    let set_picked = use_callback(move |version| put(picked, version));
    let timeline = use_artifact_timeline(&artifact, shown.as_ref(), set_picked);
    let picture_menu = use_artifact_picture_menu(&project_id, &task_id);
    // While the slider is ahead of the canvas, its version's picture is over it.
    let stop = timeline.stops.get(timeline.index).filter(|_| timeline.open);
    let stop = stop
        .map(|stop| stop.version.clone())
        .filter(|stop| Some(stop) != shown.as_ref());
    let still_key = stop.map(|stop| artifact_still_key(&project_id, &artifact, Some(&stop)));
    let timeline_picture = use_store(app.local_artifacts.store(), move |state| {
        state.stills.get(still_key.as_ref()?)?.data_url.clone()
    });
    let detail_element = use_element_ref();
    let short = use_signal(|| false);
    use_effect_on((), {
        let detail_element = detail_element.clone();
        move |()| {
            let element = detail_element.get()?;
            let measured = element.clone();
            let measure = move || {
                let height = measured.client_height();
                if height > 0 {
                    put(short, height < SHORT_VIEW_PX);
                }
            };
            measure();
            let watch = SizeWatch::new(measure)?;
            watch.watch(&element);
            Some(watch)
        }
    });
    let timeline_open = timeline.open;
    let last_latest = use_hook(|| Rc::new(Cell::new(latest)));
    use_effect_on((latest, timeline_open), move |(latest, timeline_open)| {
        let before = last_latest.replace(*latest);
        let is_newer = latest.is_some_and(|latest| before.is_none_or(|before| latest > before));
        if !timeline_open && is_newer {
            put(picked, None);
        }
    });
    let original_frozen = !artifact.versions.is_empty()
        || artifact
            .original
            .as_ref()
            .is_some_and(|original| original.captured == Some(true));
    let onlivelinkclosed = {
        let (app, project_id, task_id) = (app.clone(), project_id.clone(), task_id.clone());
        let artifact_id = artifact_id.clone();
        OnLivePageClosed::new(move || {
            if !original_frozen {
                drop(
                    app.local_artifacts
                        .retake_original(&project_id, &task_id, &artifact_id),
                );
            }
        })
    };
    let of_artifact = (task_id.clone(), artifact_id.clone());
    let saved_draft = use_store(app.sessions.store(), move |state| {
        let (task_id, artifact_id) = &of_artifact;
        state
            .artifacts_notes
            .get(task_id)?
            .get(artifact_id)
            .cloned()
    });
    let send_key = artifact_send_key(&project_id, &task_id, &artifact_id);
    let sends = use_store(app.local_artifacts.store(), {
        let send_key = send_key.clone();
        move |state| {
            let sends = state.sends.get(&send_key);
            SendsShown::of(sends.map_or(&[], |sends| sends.as_slice()))
        }
    });
    let saved_draft = saved_draft.unwrap_or_else(ArtifactNotesDraft::empty);
    let draft = without_notes(&saved_draft, &sends.note_ids);
    let viewer = use_hook(ArtifactViewerHandle::default);
    let marks = use_marks(&saved_draft, &sends, shown.as_ref());
    let no_marks = use_hook(ShownMarks::default);
    let kept_text = use_hook(|| {
        let state = app.sessions.get();
        let of_task = state.artifacts_typed.get(&task_id);
        let kept = of_task.and_then(|typed| typed.get(&artifact_id));
        kept.map(|kept| (**kept).clone()).unwrap_or_default()
    });
    let mut mark_text = use_signal(|| kept_text.mark_text.clone());
    let mut editing = use_signal(|| kept_text.editing.clone());
    let mut message = use_signal(|| kept_text.message.clone());
    let typed = ArtifactsTypedText {
        message: message(),
        mark_text: mark_text(),
        editing: editing(),
    };
    let of_typed = (
        task_id.clone(),
        artifact_id.clone(),
        project_id.clone(),
        typed,
    );
    use_effect_on(of_typed, {
        let sessions = app.sessions.clone();
        move |(task_id, artifact_id, project_id, typed)| {
            sessions.set_artifacts_typed(task_id, artifact_id, typed.clone(), project_id);
        }
    });
    let state = DetailState {
        picked,
        tool,
        zoom,
        fit,
        places: use_signal(|| None),
        moving: use_signal(|| false),
        page_draws_edge: use_signal(|| false),
        mark_text,
        editing,
        mark_count: use_signal(|| 0),
        message,
    };
    let last_added_pick = use_hook(Rc::default);
    let last_picture = use_hook(Rc::default);
    let sending = sends.any;
    let sendable = has_agent
        && (!draft.notes.is_empty()
            || can_add_note(&draft, &message.read())
            || (draft.pending.is_some() && can_add_note(&draft, &mark_text.read())));
    let pdf = shown_pdf(&artifact, shown.as_ref()).map(str::to_owned);
    let pdf_showing = pdf.is_some();
    let takes_notes = has_agent && !timeline_open;
    let tools_usable = showing && takes_notes && !pdf_showing;
    let detail = Rc::new(Detail {
        app: app.clone(),
        life,
        project_id: project_id.clone(),
        task_id: task_id.clone(),
        artifact: artifact.clone(),
        shown: shown.clone(),
        latest,
        send_key,
        draft: draft.clone(),
        marks: marks.clone(),
        tool: tool(),
        fit: fit(),
        picked: picked(),
        editing: editing(),
        mark_text: mark_text(),
        message: message(),
        sendable,
        tools_usable,
        viewer: viewer.clone(),
        timeline: timeline.clone(),
        picture_menu: picture_menu.clone(),
        last_added_pick,
        last_picture,
        onview,
        onback,
        onshowagent,
        onclosewindow,
        state,
    });

    let tools_up = tools_usable && owns_keys;
    let zoom_keys_up = showing && owns_keys && !pdf_showing;
    let key_is_free: When = {
        let app = app.clone();
        Rc::new(move |event: &dyn InputEvent| {
            !event.is_repeat()
                && event.page_event().is_some_and(|event| {
                    event.is_instance_of::<KeyboardEvent>() && !is_key_taken(&*app.elsewhere, event)
                })
        })
    };
    let when_free = |enabled: bool| KeybindingOptions {
        enabled,
        when: Some(Rc::clone(&key_is_free)),
        ..KeybindingOptions::default()
    };
    // A key comes from outside the screens.
    let on_key = |act: fn(&Rc<Detail>)| {
        let (detail, screens) = (Rc::clone(&detail), screens.clone());
        move |_: &dyn InputEvent| {
            let _screens = screens.enter();
            act(&detail);
        }
    };
    // Escape pressed in this page, after a click on the toolbar say. It is heard first, so the press that turns a tool
    // off does not close a window of its own too. With nothing to take back it goes on.
    page::use_escape(showing && owns_keys && !timeline_open, {
        let detail = Rc::clone(&detail);
        move |event| {
            if is_key_taken(&*detail.app.elsewhere, event) {
                return;
            }
            let held = event
                .dyn_ref::<KeyboardEvent>()
                .is_some_and(KeyboardEvent::repeat);
            // Held down it is one press, which never runs on to the next thing.
            if held || detail.undo_on_canvas() {
                event.prevent_default();
                event.stop_immediate_propagation();
            }
        }
    });
    use_keybinding(
        "artifacts.sendNotes",
        on_key(Detail::send_all),
        when_free(showing && owns_keys && !timeline_open),
    );
    use_keybinding(
        artifact_tool_key(ViewerPressedTool::Draw),
        on_key(|detail| detail.press_tool(ViewerPressedTool::Draw)),
        when_free(tools_up),
    );
    use_keybinding(
        artifact_tool_key(ViewerPressedTool::Select),
        on_key(|detail| detail.press_tool(ViewerPressedTool::Select)),
        when_free(tools_up),
    );
    use_keybinding(
        artifact_zoom_key(ViewerZoomKey::Reset),
        on_key(|detail| detail.press_zoom(ViewerZoomKey::Reset)),
        when_free(zoom_keys_up),
    );
    use_keybinding(
        "browser.zoomReset",
        on_key(|detail| detail.press_zoom(ViewerZoomKey::Reset)),
        when_free(zoom_keys_up),
    );
    use_keybinding(
        artifact_zoom_key(ViewerZoomKey::Width),
        on_key(|detail| detail.press_zoom(ViewerZoomKey::Width)),
        when_free(zoom_keys_up),
    );
    use_keybinding(
        artifact_zoom_key(ViewerZoomKey::View),
        on_key(|detail| detail.press_zoom(ViewerZoomKey::View)),
        when_free(zoom_keys_up),
    );
    let overrides = use_store(app.configs.store(), |state| {
        state.global_config.hotkey_overrides.clone()
    });
    let combo = |id: &str| effective_combo(id, Some(&overrides)).to_owned();
    let tool_combos: IndexMap<ViewerPressedTool, String> =
        [ViewerPressedTool::Draw, ViewerPressedTool::Select]
            .into_iter()
            .filter(|_| tools_up)
            .map(|tool| (tool, combo(artifact_tool_key(tool))))
            .collect();
    let zoom_combos: IndexMap<ViewerZoomKey, String> = [
        ViewerZoomKey::Reset,
        ViewerZoomKey::Width,
        ViewerZoomKey::View,
    ]
    .into_iter()
    .filter(|_| zoom_keys_up)
    .map(|key| (key, combo(artifact_zoom_key(key))))
    .collect();
    let toggle_view = (showing && owns_keys).then(|| combo("taskDetail.toggleArtifacts"));
    let tool_keys = ViewerToolKeys {
        combos: tool_combos,
        zoom: Some(zoom_combos),
        toggle_view: toggle_view.filter(|combo| !combo.is_empty()),
        is_mac,
    };
    let mut insets = if pdf_showing {
        PDF_INSETS
    } else {
        VIEWER_INSETS
    };
    if timeline_open {
        insets.bottom = if short() {
            SHORT_TIMELINE_BOTTOM
        } else {
            TIMELINE_BOTTOM
        };
    }

    let building_version = building
        .as_ref()
        .map(|building| building_version_of(&artifact, building.latest_at_send));
    let shows_edit = has_agent
        && latest.is_none()
        && artifact.original.is_some()
        && building.is_none()
        && !sending;
    let has_versions = !artifact.versions.is_empty();
    let shows_versions = has_versions || building_version.is_some();
    let beside_original = building.is_some_and(|building| building.latest_at_send.is_none())
        && shown_number.is_some()
        && artifact
            .original
            .as_ref()
            .is_some_and(|original| original.kind != LocalArtifactOriginalKind::Pdf);
    let original_url = artifact
        .original
        .as_ref()
        .and_then(|original| original.url.clone());
    let deleting = pending_delete();
    let pill = rsx! {
        ArtifactPill { onback,
            ArtifactNameMenu {
                name: artifact.name.clone(),
                icon: rsx! {
                    ArtifactSourceIcon { url: original_url.clone() }
                },
                onopeninbrowser: {
                    let detail = Rc::clone(&detail);
                    move |()| {
                        drop(open_in_default_browser(
                            &detail.app,
                            &detail.project_id,
                            &detail.task_id,
                            &detail.artifact,
                            t!("Couldn't open the artifact"),
                            detail.shown.clone(),
                        ));
                    }
                },
                ondelete: move |()| pending_delete.set(Some(ArtifactDeleteRequest::Artifact)),
                confirming: deleting == Some(ArtifactDeleteRequest::Artifact),
            }
            if shows_edit || shows_versions {
                PillDivider {}
            }
            if shows_edit {
                button {
                    r#type: "button",
                    onclick: {
                        let detail = Rc::clone(&detail);
                        move |_| detail.edit()
                    },
                    class: HEADER_BUTTON_CLASS,
                    "data-testid": "artifacts-view-edit",
                    Icon { icon: PENCIL_SPARKLES, size: 14.0 }
                    {t!("Edit")}
                }
            }
            if shows_versions {
                ArtifactVersionMenu {
                    artifact: artifact.clone(),
                    shown: shown.clone(),
                    onpick: {
                        let timeline = timeline.clone();
                        move |version: ViewerVersionRef| {
                            let stop = timeline.stops.iter().position(|stop| stop.version == version);
                            match stop.filter(|_| timeline.open) {
                                Some(stop) => timeline.step_to(stop),
                                None => picked.set(Some(version)),
                            }
                        }
                    },
                    ondelete: move |request| pending_delete.set(Some(request)),
                    confirming: deleting.is_some_and(|request| request != ArtifactDeleteRequest::Artifact),
                    building: building_version,
                }
            }
        }
    };
    let publish_state = use_publish_button_state(&project_id, &task_id, &artifact, shown.as_ref());
    let timeline_class = if timeline_open {
        "flex flex-shrink-0 items-center gap-1.5 whitespace-nowrap rounded px-2 py-1 text-xs transition-colors bg-surface-hover text-fg"
    } else {
        "flex flex-shrink-0 items-center gap-1.5 whitespace-nowrap rounded px-2 py-1 text-xs transition-colors text-fg-tertiary hover:bg-surface-hover/50 hover:text-fg"
    };
    let corner = rsx! {
        {agent_button}
        if has_versions {
            PillDivider {}
            button {
                r#type: "button",
                onmousedown: move |event| event.prevent_default(),
                onclick: {
                    let timeline = timeline.clone();
                    move |_| {
                        let focused = page::focused();
                        let is_area = |element: &web_sys::Element| element.is_instance_of::<HtmlTextAreaElement>();
                        if let Some(area) = focused.filter(is_area).and_then(|area| area.dyn_into::<HtmlElement>().ok()) {
                            // Fails only for an element that is not in a page.
                            let _ = area.blur();
                        }
                        timeline.toggle();
                    }
                },
                "aria-pressed": timeline_open.to_string(),
                class: timeline_class,
                "data-testid": "artifacts-view-timeline",
                Icon { icon: GALLERY_THUMBNAILS, size: 14.0 }
                {t!("Timeline")}
            }
        }
        if let Some(state) = publish_state {
            PillDivider {}
            ArtifactPublishButton {
                project_id: project_id.clone(),
                task_id: task_id.clone(),
                artifact: artifact.clone(),
                shown: shown.clone(),
                state,
            }
        }
    };
    let theme_base = theme.known().map_or(ThemeBase::Dark, ThemeMode::base);
    let viewer_theme = match theme_base {
        ThemeBase::Dark => ViewerTheme::Dark,
        ThemeBase::Light => ViewerTheme::Light,
    };
    let has_canvas = shown.is_some();
    // The page goes with its frame, and the next one has to load before it draws an edge.
    use_effect_on(showing && has_canvas, move |has_page| {
        if !has_page {
            put(state.page_draws_edge, false);
        }
    });
    let canvas = match shown.clone() {
        None => rsx! {
            div { class: "flex flex-1 items-center justify-center px-6 text-center text-sm text-fg-muted",
                {t!("This artifact has no versions left.")}
            }
        },
        Some(version) if showing => {
            let original_saved_at = artifact
                .original
                .as_ref()
                .map(|original| original.saved_at.clone());
            let onsay = {
                let detail = Rc::clone(&detail);
                move |says| detail.hear(says)
            };
            rsx! {
                for frame_key in [local_artifacts_key(&project_id, &artifact_id)] {
                    ArtifactViewerFrame {
                        key: "{frame_key}",
                        project_id: project_id.clone(),
                        task_id: task_id.clone(),
                        artifact_id: artifact_id.clone(),
                        version: version.clone(),
                        revision: shown_revision.clone(),
                        pdf: pdf.clone(),
                        theme: viewer_theme,
                        theme_name: theme.as_str().to_owned(),
                        beside_original,
                        designer_working,
                        insets,
                        initial_view: initial_view.clone(),
                        live_link_url: original_url.clone(),
                        original_saved_at: original_saved_at.clone(),
                        onlivelinkclosed: onlivelinkclosed.clone(),
                        marks: if timeline_open { no_marks.clone() } else { marks.clone() },
                        marking: has_agent,
                        tool: tool(),
                        view_only: timeline_open,
                        picture: timeline_picture.clone(),
                        tool_keys: tool_keys.clone(),
                        onsay: onsay.clone(),
                        handle: viewer.clone(),
                    }
                }
            }
        }
        Some(_) => rsx! {
            div { class: "flex-1" }
        },
    };
    let places = (state.places)().filter(|_| showing && takes_notes);
    let edited = editing();
    let editing_place = edited.as_ref().and_then(|editing| {
        draft
            .notes
            .iter()
            .position(|note| note.id == editing.note_id)
    });
    let send_all = {
        let detail = Rc::clone(&detail);
        move |()| detail.send_all()
    };
    let note_field = places.and_then(|places| {
        let (moving, focus_key) = ((state.moving)(), (state.mark_count)());
        let place = |place: usize| Number::from(u32::try_from(place + 1).unwrap_or(u32::MAX));
        if let Some(edited) = edited {
            let number = place(editing_place?);
            let (submits, cancels) = (Rc::clone(&detail), Rc::clone(&detail));
            let note_id = edited.note_id.clone();
            let text = edited.text.clone();
            return Some(rsx! {
                MarkNoteField {
                    key: "{\"edited\"}",
                    moving,
                    clear: NOTE_FIELD_CLEAR,
                    focus_key,
                    onsendall: send_all.clone(),
                    places,
                    number,
                    pending: false,
                    text: edited.text,
                    ontext: move |text| editing.set(Some(EditedNote { note_id: note_id.clone(), text })),
                    onsubmit: move |()| {
                        if !js::trim(&text).is_empty() {
                            submits.set_draft(submits.keep_typed());
                            submits.viewer.focus();
                        }
                    },
                    oncancel: move |()| {
                        editing.set(None);
                        cancels.viewer.focus();
                    },
                }
            });
        }
        draft.pending.as_ref()?;
        let (submits, cancels) = (Rc::clone(&detail), Rc::clone(&detail));
        Some(rsx! {
            MarkNoteField {
                key: "{\"pending\"}",
                moving,
                clear: NOTE_FIELD_CLEAR,
                focus_key,
                onsendall: send_all.clone(),
                places,
                number: place(draft.notes.len()),
                pending: true,
                text: mark_text(),
                ontext: move |text| mark_text.set(text),
                onsubmit: move |()| {
                    if can_add_note(&submits.draft, &submits.mark_text) {
                        submits.set_draft(submits.keep_typed());
                        submits.viewer.focus();
                    }
                },
                oncancel: move |()| {
                    cancels.drop_mark();
                    cancels.viewer.focus();
                },
            }
        })
    });
    let row_class = if timeline_open {
        "pointer-events-none absolute inset-x-3 bottom-3 z-20 grid grid-cols-[auto_minmax(0,1fr)_auto] items-end gap-2 @[900px]:grid-cols-[1fr_minmax(0,632px)_1fr]"
    } else {
        "pointer-events-none absolute inset-x-3 bottom-3 z-20 grid grid-cols-[auto_minmax(0,1fr)_auto] items-end gap-2 @[820px]:grid-cols-[1fr_minmax(0,560px)_1fr]"
    };
    let bottom_row = shown.map(|shown| {
        let (tools, removes) = (Rc::clone(&detail), Rc::clone(&detail));
        let images = Rc::clone(&detail);
        let (glides, resets, fits_width, fits_view) = (
            viewer.clone(),
            viewer.clone(),
            viewer.clone(),
            viewer.clone(),
        );
        rsx! {
            div { class: row_class,
                if takes_notes && !pdf_showing {
                    ArtifactToolbar { tool: tool(), ontool: move |next| tools.switch_tool(next) }
                } else {
                    span {}
                }
                if timeline_open {
                    ArtifactTimeline {
                        project_id: project_id.clone(),
                        artifact: artifact.clone(),
                        timeline: timeline.clone(),
                        owns_keys: showing && owns_keys,
                        short: short(),
                    }
                }
                // It stays while the Timeline is open, so what is typed is still there after.
                div { class: if timeline_open { "hidden" } else { "contents" },
                    if has_agent {
                        ArtifactNotesPanel {
                            artifact_name: artifact.name.clone(),
                            notes: draft.notes.clone(),
                            shown,
                            text: message(),
                            ontext: move |text| message.set(text),
                            onimages: move |files| images.add_images(files),
                            to_design_agent: agent.design_agent.is_some(),
                            designer_working,
                            sending,
                            sendable,
                            onremove: move |note_id: String| {
                                removes.set_draft(remove_note(&removes.current_draft(), &note_id));
                                removes.viewer.focus();
                            },
                            onglide: move |number| glides.glide_to(number, motion_reduced()),
                            onsend: send_all.clone(),
                        }
                    } else {
                        ArtifactNoAgentRow {}
                    }
                }
                if pdf_showing {
                    span {}
                } else {
                    ZoomControl {
                        zoom: zoom(),
                        fit: fit(),
                        onreset: move |()| resets.reset(),
                        onfitwidth: move |()| fits_width.fit_width(),
                        onfitview: move |()| fits_view.fit_view(),
                    }
                }
            }
        }
    });
    let dialog = deleting.map(|request| {
        let detail = Rc::clone(&detail);
        rsx! {
            Portal {
                draw: move |portal: Vec<Attribute>| {
                    let (title, message) = detail.delete_question(request);
                    let detail = Rc::clone(&detail);
                    rsx! {
                        // A component takes no attributes for its element, so the portal moves one around it.
                        div { style: "display:contents", ..portal,
                            ConfirmDialog {
                                title,
                                message,
                                confirm_label: t!("Delete"),
                                variant: ConfirmVariant::Danger,
                                test_id: "artifact-delete-confirm",
                                focus_confirm: true,
                                onconfirm: move |_| {
                                    pending_delete.set(None);
                                    detail.run_delete(request);
                                },
                                oncancel: move |()| pending_delete.set(None),
                            }
                        }
                    }
                },
            }
        }
    });
    rsx! {
        div {
            onmounted: move |event| detail_element.keep(&event),
            class: "@container relative flex min-h-0 flex-1 flex-col",
            "data-artifact-detail": "true",
            // With no version there is no page, and then the edge is the app's again.
            if showing && !(has_canvas && (state.page_draws_edge)()) {
                DesignerEdge { working: designer_working }
            }
            FloatingRow { left: pill, right: corner }
            {canvas}
            if let Some(menu) = picture_menu.menu() {
                ArtifactPictureMenu {
                    menu,
                    oncopy: {
                        let menu = picture_menu.clone();
                        move |()| menu.copy()
                    },
                    onclose: move |()| picture_menu.close(),
                }
            }
            {note_field}
            {bottom_row}
            {dialog}
        }
    }
}
