//! The annotations of a pane, with all that reaches the page and the disk.
//!
//! - A task's draft is read once and saved a moment after each change. A save that still waits when the pane goes is
//!   sent at once.
//! - The page draws the marks again when they change, when an agent starts or stops, and for each new document.
//! - When an item joins an annotation, the page is captured with its badges, so that an annotation goes with a
//!   picture of it also after the page moved on.

use std::cell::{Cell, RefCell};
use std::future::{Future, ready};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::Either;
use indexmap::IndexSet;
use kangentic_artifact_viewer::bridge::messages::browser::{
    DiscardAnnotations, LoadAnnotations, SaveAnnotationCapture, SaveAnnotations,
};
use kangentic_shared_domain::js::round;
use kangentic_shared_types::{
    BrowserAnnotation, BrowserAnnotationItem, BrowserAnnotationPoint, BrowserAnnotationSendInput,
    BrowserAnnotationViewport, BrowserPickedElement, Number,
};
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_stores_board::screen::{EndOfLife, Life, use_effect_on};
use kangentic_ui_stores_board::{Shared, Subscription};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::annotation_layer_script::{
    self as layer, AnnotationLayerAnnotation, AnnotationLayerHover, AnnotationLayerItem,
    AnnotationLayerRect, AnnotationLayerState, AnnotationLayerStatus, DrawingKind, ElementKind,
    Emphasis,
};
use super::annotation_model::{
    AnnotationSession, SharedSession, activate, add_stroke, is_element, item_id, remove_annotation,
    remove_item, replace_capture, same_page, sendable_annotations, session_from_draft,
    session_to_draft, set_note, start_next, toggle_element, undo_last_mark,
};
use crate::app::BrowserApp;
use crate::capture_composite::strip_data_url;
use crate::guest_capture::{
    CAPTURE_RETRY_DELAY_MS, GUEST_CALL_TIMEOUT_MS, capture_guest_frame, sleep, within_timeout,
};
use crate::use_browser_url::PaneOwner;
use crate::use_drawing_overlay::DrawPoint;
use crate::webview_types::{SCRIPT_TIMEOUT, Webview, WebviewEvent};

const SAVE_DEBOUNCE_MS: f64 = 500.0;

/// One that gave nothing says nothing about the next try.
const CAPTURE_ATTEMPTS: u32 = 4;

/// A zoom that is safe to divide by.
pub(crate) fn positive_zoom(zoom_factor: f64) -> f64 {
    if zoom_factor > 0.0 { zoom_factor } else { 1.0 }
}

/// Starts a script in the page. `None` for any failure, which every caller reads as no answer.
fn run_in_guest<T: DeserializeOwned>(
    webview: &dyn Webview,
    script: &str,
) -> impl Future<Output = Option<T>> + use<T> {
    let answer = webview.run_script(script);
    async move { serde_json::from_value::<Option<T>>(answer.await.ok()?).ok()? }
}

/// Saves a task's annotations, or its empty draft away.
fn persist_session(app: &BrowserApp, owner: &PaneOwner, session: &AnnotationSession) {
    let PaneOwner {
        task_id,
        project_id,
    } = owner.clone();
    let answer = if session.annotations.is_empty() {
        Either::Left(app.ask(DiscardAnnotations {
            task_id,
            project_id,
        }))
    } else {
        Either::Right(app.ask(SaveAnnotations {
            task_id,
            draft: session_to_draft(session),
            project_id,
        }))
    };
    let reports = app.clone();
    drop(app.start(async move {
        if let Err(error) = answer.await {
            reports
                .window
                .report_failure("browser", "annotations_save", &error);
        }
    }));
}

/// Whether an annotation is on the page that shows: made there, and with any of its elements found.
/// `unknown_counts` is the answer before the page gave one.
fn annotation_on_page(
    annotation: &BrowserAnnotation,
    current_url: &str,
    status: Option<&AnnotationLayerStatus>,
    unknown_counts: bool,
) -> bool {
    if !same_page(&annotation.url, current_url) {
        return false;
    }
    let mut elements = annotation
        .items
        .iter()
        .filter(|item| is_element(item))
        .peekable();
    if elements.peek().is_none() {
        return true;
    }
    let Some(status) = status else {
        return unknown_counts;
    };
    elements.any(|item| status_of(status, item).is_some_and(|status| status.on_page))
}

fn status_of(
    status: &AnnotationLayerStatus,
    item: &BrowserAnnotationItem,
) -> Option<layer::AnnotationLayerItemStatus> {
    status.items.get(item_id(item)?).copied()
}

/// A row of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct AnnotationRowView {
    pub id: String,
    pub number: usize,
    pub note: String,
    pub active: bool,
    pub on_page: bool,
    pub url: String,
    pub items: Vec<BrowserAnnotationItem>,
}

/// What the pane shows of its annotations.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnnotationsState {
    pub session: SharedSession,
    pub status: Option<Shared<AnnotationLayerStatus>>,
    hovered_annotation_id: Option<String>,
    hovered_item_id: Option<String>,
    /// Goes up with each new document, which has no marks yet.
    document_generation: u64,
    /// Goes up when a draft was read, so that what was done meanwhile is saved.
    load_settled: u64,
}

impl AnnotationsState {
    #[must_use]
    pub fn has_annotations(&self) -> bool {
        !self.session.annotations.is_empty()
    }

    #[must_use]
    pub fn sendable_count(&self) -> usize {
        sendable_annotations(&self.session).len()
    }

    #[must_use]
    pub fn rows(&self, current_url: &str) -> Vec<AnnotationRowView> {
        let row = |(number, annotation): (usize, &Shared<BrowserAnnotation>)| AnnotationRowView {
            id: annotation.id.clone(),
            number,
            note: annotation.note.clone(),
            active: self.session.active_id.as_ref() == Some(&annotation.id),
            // Never shown as gone before the page has looked.
            on_page: annotation_on_page(annotation, current_url, self.status.as_deref(), true),
            url: annotation.url.clone(),
            items: annotation.items.clone(),
        };
        (1..).zip(&self.session.annotations).map(row).collect()
    }
}

/// A picture of the page, by where the page was.
#[derive(PartialEq)]
struct CaptureKey {
    url: String,
    scroll: (f64, f64),
    size: (f64, f64),
}

impl CaptureKey {
    fn of(status: &AnnotationLayerStatus) -> Self {
        Self {
            url: status.url.clone(),
            scroll: (round(status.scroll_x.get()), round(status.scroll_y.get())),
            size: (status.width.get(), status.height.get()),
        }
    }
}

struct PendingSave {
    number: u64,
    owner: PaneOwner,
    session: SharedSession,
}

struct Capture {
    annotation_ids: IndexSet<String>,
    status: Shared<AnnotationLayerStatus>,
}

/// What the marks are drawn from. A Send draws those of the moment it was asked for.
#[derive(Clone)]
pub struct Marks {
    session: SharedSession,
    url: String,
    is_hidden: bool,
}

type BarRect = Box<dyn Fn() -> Option<AnnotationLayerRect>>;

struct Inner {
    app: BrowserApp,
    webview: Rc<dyn Webview>,
    /// The floating bar in the pane's own pixels.
    bar_rect: BarRect,
    state: Live<AnnotationsState>,
    /// The session with nothing in it, which a pane starts with.
    empty: SharedSession,
    owner: RefCell<PaneOwner>,
    loaded_for: RefCell<Option<PaneOwner>>,
    is_loaded: Cell<bool>,
    /// The session when the draft was read. To save it would write back what is on disk, or throw a draft away that
    /// could not be read.
    baseline: RefCell<Option<SharedSession>>,
    pending_save: RefCell<Option<PendingSave>>,
    last_save: Cell<u64>,
    pending_capture: RefCell<Option<String>>,
    last_capture: RefCell<Option<(CaptureKey, String)>>,
    is_capturing: Cell<bool>,
    queued_capture: RefCell<Option<Capture>>,
    /// Goes up when all is cleared and with another task. A capture from before must not land after it.
    epoch: Cell<u64>,
    hover: RefCell<AnnotationLayerHover>,
    current_url: RefCell<String>,
    zoom_factor: Cell<f64>,
    is_hidden: Cell<bool>,
}

/// The annotations of one pane. A clone is the same one.
#[derive(Clone)]
pub struct Annotations(Rc<Inner>);

impl PartialEq for Annotations {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Annotations {
    pub fn new(
        app: BrowserApp,
        webview: Rc<dyn Webview>,
        owner: PaneOwner,
        bar_rect: impl Fn() -> Option<AnnotationLayerRect> + 'static,
    ) -> Self {
        let empty = SharedSession::default();
        let state = Live::<AnnotationsState>::default();
        state.set(|state| state.0.session = empty.clone());
        Self(Rc::new(Inner {
            app,
            webview,
            bar_rect: Box::new(bar_rect),
            state,
            empty,
            owner: RefCell::new(owner),
            loaded_for: RefCell::default(),
            is_loaded: Cell::default(),
            baseline: RefCell::default(),
            pending_save: RefCell::default(),
            last_save: Cell::default(),
            pending_capture: RefCell::default(),
            last_capture: RefCell::default(),
            is_capturing: Cell::default(),
            queued_capture: RefCell::default(),
            epoch: Cell::default(),
            hover: RefCell::default(),
            current_url: RefCell::default(),
            zoom_factor: Cell::new(1.0),
            is_hidden: Cell::default(),
        }))
    }

    #[must_use]
    pub fn state(&self) -> &Live<AnnotationsState> {
        &self.0.state
    }

    fn set(&self, change: impl FnOnce(&mut AnnotationsState)) {
        self.0.state.set(|state| change(&mut state.0));
    }

    #[must_use]
    pub fn session(&self) -> SharedSession {
        self.0.state.get().0.session.clone()
    }

    fn webview(&self) -> &dyn Webview {
        &*self.0.webview
    }

    fn url(&self) -> String {
        self.0.current_url.borrow().clone()
    }

    fn start_epoch(&self) {
        self.0.epoch.set(self.0.epoch.get() + 1);
    }

    /// Reads a task's draft. What the user did before it came wins.
    fn load(&self, owner: &PaneOwner) -> EndOfLife {
        self.0.owner.replace(owner.clone());
        let before = self.0.loaded_for.replace(Some(owner.clone()));
        if before.is_some_and(|before| before != *owner) {
            self.set(|state| state.session = self.0.empty.clone());
        }
        self.0.is_loaded.set(false);
        self.0.baseline.replace(None);
        self.start_epoch();

        let (annotations, life) = (self.clone(), Life::default());
        let end = life.clone().end_on_drop();
        let PaneOwner {
            task_id,
            project_id,
        } = owner.clone();
        let answer = self.0.app.ask(LoadAnnotations {
            task_id,
            project_id,
        });
        drop(self.0.app.start(async move {
            let draft = answer.await.unwrap_or_else(|error| {
                let window = &annotations.0.app.window;
                window.report_failure("browser", "annotations_load", &error);
                None
            });
            if !life.is_over() {
                annotations.take_draft(draft.map(|draft| session_from_draft(Some(draft))));
            }
        }));
        end
    }

    fn take_draft(&self, draft: Option<SharedSession>) {
        let session = self.session();
        if session.annotations.is_empty() {
            // A draft of nothing is the session a pane starts with.
            let restored = match draft {
                Some(draft) if draft.annotations.is_empty() => self.0.empty.clone(),
                Some(draft) => draft,
                None => session,
            };
            self.0.baseline.replace(Some(restored.clone()));
            self.set(|state| state.session = restored);
        }
        self.0.is_loaded.set(true);
        self.set(|state| state.load_settled += 1);
    }

    /// The session or its owner changed. Saves in a moment, unless what comes back is dropped first.
    fn save_later(&self) -> Option<Subscription> {
        let session = self.session();
        let is_baseline = self.0.baseline.borrow().as_ref() == Some(&session);
        if !self.0.is_loaded.get() || is_baseline {
            return None;
        }
        let number = self.0.last_save.get() + 1;
        self.0.last_save.set(number);
        let owner = self.0.owner.borrow().clone();
        self.0.pending_save.replace(Some(PendingSave {
            number,
            owner: owner.clone(),
            session: session.clone(),
        }));
        let annotations = self.clone();
        let save = move || {
            let Inner {
                app, pending_save, ..
            } = &*annotations.0;
            pending_save
                .borrow_mut()
                .take_if(|pending| pending.number == number);
            persist_session(app, &owner, &session);
        };
        Some(self.0.app.later(SAVE_DEBOUNCE_MS, save))
    }

    /// Sends a save that waits: the pane goes, or gets another task.
    fn flush_save(&self) {
        if let Some(pending) = self.0.pending_save.take() {
            persist_session(&self.0.app, &pending.owner, &pending.session);
        }
    }

    /// All that the page draws of a session. A note is not on the page, so typing one draws nothing again.
    fn marks_signature(session: &AnnotationSession) -> String {
        let mut signature = session.active_id.clone().unwrap_or_default();
        for annotation in &session.annotations {
            let items: Vec<String> = annotation
                .items
                .iter()
                .map(|item| match item {
                    BrowserAnnotationItem::Drawing { id, strokes } => {
                        format!("{id}/{}", strokes.len())
                    }
                    _ => item_id(item).unwrap_or_default().to_owned(),
                })
                .collect();
            signature.push_str(&format!(
                "|{}@{}:{}",
                annotation.id,
                annotation.url,
                items.join(",")
            ));
        }
        signature
    }

    /// The marks as they are now.
    #[must_use]
    pub fn marks(&self) -> Marks {
        Marks {
            session: self.session(),
            url: self.url(),
            is_hidden: self.0.is_hidden.get(),
        }
    }

    /// The hover, the zoom and the bar are always those of now.
    fn layer_state(&self, marks: &Marks) -> AnnotationLayerState {
        let Marks {
            session,
            url,
            is_hidden,
        } = marks;
        let draws = |(number, annotation): (usize, &Shared<BrowserAnnotation>)| {
            same_page(&annotation.url, url).then(|| AnnotationLayerAnnotation {
                number,
                emphasis: if session.active_id.as_ref() == Some(&annotation.id) {
                    Emphasis::Strong
                } else {
                    Emphasis::Faded
                },
                items: annotation.items.iter().filter_map(layer_item).collect(),
            })
        };
        let scale = positive_zoom(self.0.zoom_factor.get());
        let on_the_page = |length: Number| Number::from(length.get() / scale);
        let bar_rect = (self.0.bar_rect)().map(|rect| AnnotationLayerRect {
            x: on_the_page(rect.x),
            y: on_the_page(rect.y),
            width: on_the_page(rect.width),
            height: on_the_page(rect.height),
        });
        AnnotationLayerState {
            hidden: *is_hidden,
            annotations: (1..).zip(&session.annotations).filter_map(draws).collect(),
            hover: self.0.hover.borrow().clone(),
            bar_rect,
        }
    }

    /// One picture of what shows, kept by all of these annotations.
    async fn capture_once(&self, owner: &PaneOwner, capture: Capture) {
        let app = &self.0.app;
        let epoch = self.0.epoch.get();
        let is_stale = || self.0.epoch.get() != epoch;
        let mut png = None;
        for attempt in 1..=CAPTURE_ATTEMPTS {
            if attempt > 1 {
                sleep(&app.timers, CAPTURE_RETRY_DELAY_MS).await;
            }
            if is_stale() {
                return;
            }
            // The page has drawn the new badge, and may not have painted it yet.
            let painted = run_in_guest::<serde_json::Value>(self.webview(), &layer::after_paint());
            within_timeout(&app.timers, painted, GUEST_CALL_TIMEOUT_MS).await;
            // A try that failed is one without a picture.
            let frame = capture_guest_frame(self.webview(), &app.timers).await;
            png = frame.ok().flatten();
            if png.is_some() {
                break;
            }
        }
        let Some(png) = png.filter(|_| !is_stale()) else {
            return;
        };
        let saved = app.ask(SaveAnnotationCapture {
            task_id: owner.task_id.clone(),
            png_base64: strip_data_url(&png.data_url).to_owned(),
            project_id: owner.project_id.clone(),
        });
        // The main process reports its own failures. The annotation is saved without a picture.
        let Ok(capture_id) = saved.await else {
            return;
        };
        if is_stale() {
            return;
        }
        // The same view captured again shows all that the last picture did, and the new badge.
        let key = CaptureKey::of(&capture.status);
        let last = self.0.last_capture.replace(None);
        let previous = last.filter(|(last, _)| *last == key).map(|(_, id)| id);
        self.0.last_capture.replace(Some((key, capture_id.clone())));
        self.edit(|session| {
            let keeps = |session: SharedSession, annotation_id: &String| {
                replace_capture(&session, previous.as_deref(), &capture_id, annotation_id)
            };
            capture.annotation_ids.iter().fold(session.clone(), keeps)
        });
    }

    /// One capture at a time. Items that join while it is taken share a single one after it.
    fn take_capture(&self, annotation_id: String, status: Shared<AnnotationLayerStatus>) {
        if self.0.is_capturing.get() {
            let mut queued = self.0.queued_capture.borrow_mut();
            let queued = queued.get_or_insert_with(|| Capture {
                annotation_ids: IndexSet::new(),
                status: status.clone(),
            });
            queued.annotation_ids.insert(annotation_id);
            queued.status = status;
            return;
        }
        self.0.is_capturing.set(true);
        let annotations = self.clone();
        let owner = self.0.owner.borrow().clone();
        drop(self.0.app.start(async move {
            let mut next = Some(Capture {
                annotation_ids: IndexSet::from([annotation_id]),
                status,
            });
            while let Some(capture) = next {
                annotations.capture_once(&owner, capture).await;
                next = annotations.0.queued_capture.take();
            }
            annotations.0.is_capturing.set(false);
        }));
    }

    /// The pointer moved in the list.
    fn draw_hover(&self) {
        let state = self.0.state.get();
        let annotations = &state.0.session.annotations;
        let hovered = state.0.hovered_annotation_id.as_ref();
        let place = hovered.and_then(|id| {
            annotations
                .iter()
                .position(|annotation| annotation.id == *id)
        });
        let hover = AnnotationLayerHover {
            hovered_number: place.map(|place| place + 1),
            hovered_item_id: state.0.hovered_item_id.clone(),
        };
        let script = layer::hover_annotation_layer_script(&hover);
        self.0.hover.replace(hover);
        if !annotations.is_empty() {
            self.tell_page(&script);
        }
    }

    /// Runs a script whose answer nobody needs.
    fn tell_page(&self, script: &str) {
        drop(
            self.0
                .app
                .start(self.webview().run_script(script).map(drop)),
        );
    }

    /// Draws the marks, and then takes the picture a new item asked for: its badge has to be in it.
    fn draw_layer(&self, session: &SharedSession) -> Option<EndOfLife> {
        if session.annotations.is_empty() {
            self.tell_page(&layer::clear());
            return None;
        }
        let marks = Marks {
            session: session.clone(),
            ..self.marks()
        };
        let script = layer::render_annotation_layer_script(&self.layer_state(&marks));
        let drawn = run_in_guest::<AnnotationLayerStatus>(self.webview(), &script);
        let (annotations, life) = (self.clone(), Life::default());
        let end = life.clone().end_on_drop();
        drop(self.0.app.start(async move {
            let Some(status) = drawn.await.filter(|_| !life.is_over()) else {
                return;
            };
            let status = Shared::new(status);
            annotations.set(|state| state.status = Some(status.clone()));
            let capture_for = annotations.0.pending_capture.take();
            if let Some(annotation_id) = capture_for {
                annotations.take_capture(annotation_id, status);
            }
        }));
        Some(end)
    }

    /// Waits for clicks on the page's badges. One makes its annotation active.
    fn hear_badges(&self) -> Option<(EndOfLife, Subscription)> {
        #[derive(Deserialize)]
        struct Click {
            activate: Number,
        }
        if self.session().annotations.is_empty() {
            return None;
        }
        let (annotations, life) = (self.clone(), Life::default());
        let end = life.clone().end_on_drop();
        // The first one goes out at once, before the picture that the marks take.
        let mut next = self.webview().run_script(&layer::next_badge_click());
        drop(self.0.app.start(async move {
            loop {
                let answer = next.await;
                if life.is_over() {
                    return;
                }
                match answer {
                    Ok(answer) => {
                        // `null`: cancelled. A new document waits again by itself.
                        let Ok(click) = serde_json::from_value::<Click>(answer) else {
                            return;
                        };
                        let place = click
                            .activate
                            .as_i64()
                            .and_then(|number| usize::try_from(number).ok());
                        let session = annotations.session();
                        let clicked = place
                            .and_then(|number| session.annotations.get(number.checked_sub(1)?));
                        if let Some(clicked) = clicked {
                            annotations.select(&clicked.id);
                        }
                    }
                    // The original can wait for ever. A host that cannot has to be asked again, and the wait it
                    // left in the page must not take the next click.
                    Err(error) if error.name.as_deref() == Some(SCRIPT_TIMEOUT) => {
                        annotations.tell_page(&layer::cancel_badge_wait());
                    }
                    Err(_) => return,
                }
                next = annotations.webview().run_script(&layer::next_badge_click());
            }
        }));
        let cancels = self.clone();
        let cancel = move || cancels.tell_page(&layer::cancel_badge_wait());
        Some((end, Subscription::new(cancel)))
    }

    /// Counts the page's documents. Each one has to be drawn in again.
    fn follow_documents(&self) -> Subscription {
        let annotations = Rc::downgrade(&self.0);
        self.webview().hear(Rc::new(move |event| {
            if matches!(
                event,
                WebviewEvent::DomReady | WebviewEvent::DidNavigateInPage
            ) && let Some(annotations) = annotations.upgrade()
            {
                Annotations(annotations).set(|state| state.document_generation += 1);
            }
        }))
    }

    fn edit(&self, edit: impl FnOnce(&SharedSession) -> SharedSession) {
        let next = edit(&self.session());
        self.set(|state| state.session = next);
    }

    /// [`edit`](Self::edit), with a picture of the page once it shows the change.
    fn edit_and_capture(&self, edit: impl FnOnce(&SharedSession) -> SharedSession) {
        let current = self.session();
        let next = edit(&current);
        if next != current
            && let Some(active_id) = next.active_id.clone()
        {
            self.0.pending_capture.replace(Some(active_id));
        }
        self.set(|state| state.session = next);
    }

    fn create_id(&self) -> impl FnMut() -> String {
        let app = self.0.app.clone();
        move || (app.create_id)()
    }

    /// Adds a selected element, or takes it out. `pending_note` is what was typed before the first mark.
    pub fn add_element(&self, element: BrowserPickedElement, pending_note: &str) {
        let url = self.url();
        self.edit_and_capture(|session| {
            toggle_element(session, element, &url, &mut self.create_id(), pending_note)
        });
    }

    /// Adds a stroke of the canvas. `take_pending_note` is called only when the page has answered, right before the
    /// edit, so that a dictation it takes off the single row goes on in the first annotation without a gap.
    pub async fn add_overlay_stroke(
        &self,
        stroke: &[DrawPoint],
        take_pending_note: impl FnOnce() -> String,
    ) {
        #[derive(Deserialize)]
        struct Scroll {
            x: f64,
            y: f64,
        }
        if stroke.is_empty() {
            return;
        }
        // A page that cannot answer counts as not scrolled.
        let scroll = run_in_guest(self.webview(), &layer::scroll()).await;
        let scroll = scroll.unwrap_or(Scroll { x: 0.0, y: 0.0 });
        let scale = positive_zoom(self.0.zoom_factor.get());
        let on_the_page = |length: f64, scroll: f64| round((length / scale + scroll) * 10.0) / 10.0;
        let points = stroke.iter().map(|point| BrowserAnnotationPoint {
            x: on_the_page(point.x, scroll.x).into(),
            y: on_the_page(point.y, scroll.y).into(),
        });
        let points = points.collect();
        let url = self.url();
        let pending_note = take_pending_note();
        self.edit_and_capture(|session| {
            add_stroke(session, points, &url, &mut self.create_id(), &pending_note)
        });
    }

    pub fn undo(&self) {
        self.edit(undo_last_mark);
    }

    pub fn next(&self) {
        let url = self.url();
        self.edit(|session| start_next(session, &url, &mut self.create_id()));
    }

    pub fn select(&self, annotation_id: &str) {
        self.edit(|session| activate(session, annotation_id));
    }

    pub fn change_note(&self, annotation_id: &str, note: &str) {
        self.edit(|session| set_note(session, annotation_id, note));
    }

    pub fn remove(&self, annotation_id: &str) {
        self.edit(|session| remove_annotation(session, annotation_id));
    }

    pub fn remove_one(&self, annotation_id: &str, item_id: &str) {
        self.edit(|session| remove_item(session, annotation_id, item_id));
        self.hover_item(None);
    }

    pub fn hover_annotation(&self, annotation_id: Option<String>) {
        self.set(|state| state.hovered_annotation_id = annotation_id);
    }

    pub fn hover_item(&self, item_id: Option<String>) {
        self.set(|state| state.hovered_item_id = item_id);
    }

    /// Clears the list, the page and the saved draft.
    pub fn clear_all(&self) {
        self.start_epoch();
        self.0.pending_save.replace(None);
        self.0.last_capture.replace(None);
        self.0.pending_capture.replace(None);
        self.0.queued_capture.replace(None);
        self.set(|state| {
            state.session = self.0.empty.clone();
            state.hovered_annotation_id = None;
            state.hovered_item_id = None;
        });
        self.tell_page(&layer::clear());
        let owner = self.0.owner.borrow().clone();
        persist_session(&self.0.app, &owner, &self.0.empty);
    }

    /// Every annotation there is, so that a Send removes just those it carried.
    #[must_use]
    pub fn current_ids(&self) -> IndexSet<String> {
        let session = self.session();
        let ids = session
            .annotations
            .iter()
            .map(|annotation| annotation.id.clone());
        ids.collect()
    }

    /// A Send has landed. What was made while it was on its way stays.
    pub fn clear_sent(&self, sent_ids: &IndexSet<String>) {
        self.edit(|session| {
            let is_kept =
                |annotation: &&Shared<BrowserAnnotation>| !sent_ids.contains(&annotation.id);
            let kept: Vec<_> = session
                .annotations
                .iter()
                .filter(is_kept)
                .cloned()
                .collect();
            if kept.len() == session.annotations.len() {
                return session.clone();
            }
            let is_active = |id: &String| kept.iter().any(|annotation| annotation.id == *id);
            let active_id = session.active_id.clone().filter(is_active);
            // With none left it is a new session, not `empty`: the draft on disk has to go, and the save skips the
            // session a pane started with.
            Shared::new(AnnotationSession {
                active_id: active_id
                    .or_else(|| kept.last().map(|annotation| annotation.id.clone())),
                annotations: kept,
            })
        });
        self.set(|state| {
            state.hovered_annotation_id = None;
            state.hovered_item_id = None;
        });
    }

    /// What Send carries. Each keeps the number of its row and its badges, also after an empty one that stays behind.
    #[must_use]
    pub fn send_inputs(
        &self,
        latest: Option<&AnnotationLayerStatus>,
    ) -> Vec<BrowserAnnotationSendInput> {
        let session = self.session();
        let url = self.url();
        let sendable = sendable_annotations(&session);
        let numbered = (1_u32..).zip(&session.annotations);
        let input = |(number, annotation): (u32, &Shared<BrowserAnnotation>)| {
            let is_in_view = |item| latest.is_some_and(|latest| in_viewport(latest, item));
            BrowserAnnotationSendInput {
                number: number.into(),
                note: annotation.note.clone(),
                url: annotation.url.clone(),
                on_page: annotation_on_page(annotation, &url, latest, false),
                in_viewport: same_page(&annotation.url, &url)
                    && annotation.items.iter().any(is_in_view),
                items: annotation.items.clone(),
                capture_id: annotation.capture_id.clone(),
            }
        };
        numbered
            .filter(|(_, annotation)| sendable.contains(annotation))
            .map(input)
            .collect()
    }

    /// Draws these marks once more and gives the page's answer. A page that never answers counts as one without.
    pub fn refresh_status(
        &self,
        marks: &Marks,
    ) -> impl Future<Output = Option<AnnotationLayerStatus>> + use<> {
        if self.session().annotations.is_empty() {
            return Either::Left(ready(None));
        }
        let script = layer::render_annotation_layer_script(&self.layer_state(marks));
        let drawn = run_in_guest(self.webview(), &script);
        let timers = Rc::clone(&self.0.app.timers);
        Either::Right(async move { within_timeout(&timers, drawn, GUEST_CALL_TIMEOUT_MS).await? })
    }
}

fn in_viewport(status: &AnnotationLayerStatus, item: &BrowserAnnotationItem) -> bool {
    status_of(status, item).is_some_and(|status| status.in_viewport)
}

/// `None` for a kind a newer version saved. The original sends such an item to the page as a drawing with no
/// strokes, which draws nothing there and stops the page's script.
fn layer_item(item: &BrowserAnnotationItem) -> Option<AnnotationLayerItem> {
    match item {
        BrowserAnnotationItem::Element { id, element } => Some(AnnotationLayerItem::Element {
            id: id.clone(),
            kind: ElementKind::Element,
            selector: element.selector.clone(),
            role: element.role.clone(),
            name: element.accessible_name.clone(),
            tag: element.tag_name.to_lowercase(),
            test_id: element.test_id.clone(),
        }),
        BrowserAnnotationItem::Drawing { id, strokes } => Some(AnnotationLayerItem::Drawing {
            id: id.clone(),
            kind: DrawingKind::Drawing,
            strokes: strokes.clone(),
        }),
        BrowserAnnotationItem::Unknown(_) => None,
    }
}

/// `viewportOf`: what the page's answer says of its window.
#[must_use]
pub fn viewport_of(latest: &AnnotationLayerStatus) -> BrowserAnnotationViewport {
    BrowserAnnotationViewport {
        width: latest.width,
        height: latest.height,
        scroll_x: latest.scroll_x,
        scroll_y: latest.scroll_y,
    }
}

/// What the annotations are drawn with.
#[derive(Debug, Clone, PartialEq)]
pub struct AnnotationsInput {
    pub owner: PaneOwner,
    /// The page that shows.
    pub current_url: String,
    pub zoom_factor: f64,
    /// An agent works in the page. What it captures and looks up then has no marks in it.
    pub hidden: bool,
}

/// `useBrowserAnnotations`: keeps the page and the disk as the annotations are, for as long as the pane is there.
pub fn use_browser_annotations(
    annotations: &Annotations,
    input: &AnnotationsInput,
) -> AnnotationsState {
    let state = use_live(annotations.state());
    let AnnotationsInput {
        owner,
        current_url,
        zoom_factor,
        hidden,
    } = input;
    annotations.0.current_url.replace(current_url.clone());
    annotations.0.zoom_factor.set(*zoom_factor);
    annotations.0.is_hidden.set(*hidden);

    // They run in this order, and all that run again end before the first one starts.
    let does = annotations.clone();
    use_effect_on(owner.clone(), move |owner| does.load(owner));
    let does = annotations.clone();
    use_effect_on(
        (state.session.clone(), owner.clone(), state.load_settled),
        move |_| does.save_later(),
    );
    let does = annotations.clone();
    use_effect_on(owner.clone(), move |_| {
        Subscription::new(move || does.flush_save())
    });
    let does = annotations.clone();
    use_effect_on((), move |()| does.follow_documents());

    // Before the marks, so that marks drawn in the same turn have the new hover.
    let does = annotations.clone();
    let hovered = (
        state.hovered_annotation_id.clone(),
        state.hovered_item_id.clone(),
    );
    use_effect_on(hovered, move |_| does.draw_hover());
    let does = annotations.clone();
    let marks = Annotations::marks_signature(&state.session);
    let (session, generation) = (state.session.clone(), state.document_generation);
    use_effect_on(
        (
            marks,
            current_url.clone(),
            *hidden,
            owner.clone(),
            generation,
        ),
        move |_| does.draw_layer(&session),
    );
    let does = annotations.clone();
    use_effect_on((state.session.annotations.len(), generation), move |_| {
        does.hear_badges()
    });
    state
}
