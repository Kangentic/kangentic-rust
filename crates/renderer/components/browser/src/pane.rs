//! What a Browser pane does, beside what it draws: the functions and the refs of `BrowserPaneActive`.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::browser::{
    CaptureAndSend, ClearViewportOverride, GetViewportOverride, OnAgentInput, OnPaneShortcut,
    OnUserKeyDuringDrive, OnViewportOverride, OnZoomChanged, RegisterPane, SetPaneVisibility,
    SetPaneWidgetSize, UnregisterPane,
};
use kangentic_artifact_viewer::bridge::messages::own::AgentInputArmed;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::browser::{
    MAX_ZOOM, MIN_ZOOM, ZoomDirection, browser_crash_kind, step_zoom,
};
use kangentic_shared_domain::js::round;
use kangentic_shared_types::{
    BrowserCaptureInput, BrowserCrashKind, BrowserPaneRegisterInput, BrowserPaneVisibility,
    BrowserPickedElement, BrowserViewportOverride, GuestBrowserShortcut, Number,
};
use kangentic_ui_common::page::{self, ElementRef, Listener, SizeWatch};
use kangentic_ui_hooks::ipc_error::{
    as_sentence, ipc_error_was_reported, ipc_failure_toast_fields, rejection_message,
};
use kangentic_ui_hooks::reactive::Live;
use kangentic_ui_stores::toasts::{NewToast, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::agent_input_focus_guard::AGENT_INPUT_GUARD_TAIL_MS;
use kangentic_ui_utils_board::browser_navigation_registry::BrowserNavigationTarget;
use serde_json::Value;
use url::Url;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, HtmlInputElement};

use crate::annotations::annotation_bar::{AnnotationBarCorner, write_bar_corner};
use crate::annotations::annotation_composer::ANNOTATION_NOTE_ATTRIBUTE;
use crate::annotations::annotation_layer_script::AnnotationLayerRect;
use crate::annotations::use_browser_annotations::{Annotations, Marks, positive_zoom, viewport_of};
use crate::app::BrowserApp;
use crate::capture_composite::composite_capture;
use crate::close_browser::{
    close_browser_for_dead_guest, close_browser_for_task, forget_url_of_closed_page,
};
use crate::guest_capture::{GUEST_CALL_TIMEOUT_MS, within_timeout};
use crate::inspect_script::{MARK_HOVER_CLEAR_SCRIPT, hover_at_point_script, pick_at_point_script};
use crate::latest_only_runner::LatestOnlyRunner;
use crate::page_parts::{focus_in_place, has_focus_inside};
use crate::pane_keyboard::PaneGuard;
use crate::use_browser_url::{BrowserUrls, PaneOwner};
use crate::use_drawing_overlay::{DrawPoint, DrawingHost, DrawingOverlay, Stroke};
use crate::webview_types::{Webview, WebviewEvent, WheelInput};

/// How long after a change of size the main process hears of it. A splitter being dragged changes it at every move,
/// and only the last size matters.
const PANE_WIDGET_REPORT_DEBOUNCE_MS: f64 = 150.0;
/// The page shows after this even when it never says that it is ready.
const REVEAL_FALLBACK_MS: f64 = 2500.0;
const SEND_FAILURE_TOAST_MS: f64 = 6000.0;
const SELECTED_TEXT_SCRIPT: &str =
    r#"(function () { const sel = window.getSelection(); return sel ? sel.toString() : ""; })()"#;

/// Who the pane is for. It changes on a live page, which stays the same page.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneIdentity {
    pub session_id: String,
    pub task_id: String,
    /// Where the agent works.
    pub cwd: String,
    /// The project of the task, not the open one.
    pub project_id: Option<String>,
    pub visibility: BrowserPaneVisibility,
}

impl PaneIdentity {
    #[must_use]
    pub fn owner(&self) -> PaneOwner {
        PaneOwner {
            task_id: self.task_id.clone(),
            project_id: self.project_id.clone(),
        }
    }
}

/// The line at the bottom of the pane. It is put into words where it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum PaneError {
    InvalidUrl(String),
    NotAWebAddress,
    /// The address the user typed.
    FailedToLoad(String),
    /// The link the user clicked. The original has a text of its own for each, which reads the same.
    FailedToOpen(String),
    InspectFailed,
    /// As the main process or the page said it.
    Said(String),
}

impl PaneError {
    #[must_use]
    pub fn show(&self) -> String {
        match self {
            Self::InvalidUrl(target) => t!("Invalid URL: {target}", target = target.as_str()),
            Self::NotAWebAddress => t!("Only http:// and https:// URLs are allowed."),
            Self::FailedToLoad(url) => t!("Failed to load: {finalUrl}", finalUrl = url.as_str()),
            Self::FailedToOpen(url) => t!("Failed to load: {url}", url = url.as_str()),
            Self::InspectFailed => t!("Inspect failed"),
            Self::Said(message) => message.clone(),
        }
    }
}

/// The size of the annotation bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BarBox {
    pub width: i32,
    pub height: i32,
}

/// Each `useState` of the original's pane.
#[derive(Debug, Clone, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a state of its own in the original"
)]
pub struct PaneState {
    pub url_input: String,
    pub current_url: String,
    pub mark_mode: bool,
    /// The one note, while there is no annotation.
    pub note: String,
    pub sending: bool,
    pub error: Option<PaneError>,
    pub pinning: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub bar_corner: AnnotationBarCorner,
    pub stroke_active: bool,
    /// Zero until it is measured.
    pub pane_height: f64,
    pub bar_box: BarBox,
    /// The page has painted once.
    pub page_ready: bool,
    /// The size an agent gave the page.
    pub viewport_override: Option<Shared<BrowserViewportOverride>>,
    /// The page the main process knows this pane by.
    pub registered_guest: Option<i64>,
    pub zoom_factor: f64,
    pub crash_kind: Option<BrowserCrashKind>,
}

/// The elements of a pane. A clone names the same ones.
#[derive(Clone, Default)]
pub struct PaneElements {
    pub pane: ElementRef,
    /// The box the page is in.
    pub container: ElementRef,
    pub canvas: ElementRef,
    pub bar: ElementRef,
    /// The one note, while there is no annotation.
    pub note: ElementRef,
    /// The words that an agent drives.
    pub drive_label: ElementRef,
}

/// An element that is still in the page. A ref of React empties when its element goes, and [`ElementRef`] does not.
pub(crate) fn in_page(element: &ElementRef) -> Option<Element> {
    element.get().filter(|element| element.is_connected())
}

struct PaneParts {
    this: Weak<PaneParts>,
    app: BrowserApp,
    webview: Rc<dyn Webview>,
    urls: BrowserUrls,
    elements: PaneElements,
    state: Live<PaneState>,
    annotations: Annotations,
    hover: LatestOnlyRunner<Option<DrawPoint>>,
    identity: RefCell<PaneIdentity>,
    /// The mouse is over the app's part of the pane.
    is_hovered: Cell<bool>,
    /// The mouse is over the page, which is a window of its own.
    is_page_hovered: Cell<bool>,
    /// Dictation was writing into the one note when that became the note of an annotation.
    hand_off_hold: Cell<bool>,
    /// The page under this pane is gone, and the pane gets no other.
    is_guest_destroyed: Cell<bool>,
}

/// One pane on its page. A clone is the same one.
#[derive(Clone)]
pub struct Pane(Rc<PaneParts>);

impl PartialEq for Pane {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What a pane opens with.
pub struct PaneStart {
    pub identity: PaneIdentity,
    pub urls: BrowserUrls,
    pub elements: PaneElements,
    pub first_url: String,
    pub bar_corner: AnnotationBarCorner,
}

impl Pane {
    pub fn new(app: BrowserApp, webview: Rc<dyn Webview>, start: PaneStart) -> Self {
        let PaneStart {
            identity,
            urls,
            elements,
            first_url,
            bar_corner,
        } = start;
        let state = Live::<PaneState>::default();
        state.set(|state| {
            state.0 = PaneState {
                url_input: first_url.clone(),
                current_url: first_url,
                bar_corner,
                zoom_factor: 1.0,
                ..PaneState::default()
            };
        });
        let measured = elements.clone();
        let annotations = Annotations::new(
            app.clone(),
            Rc::clone(&webview),
            identity.owner(),
            move || bar_rect(&measured),
        );
        let hover = hover_runner(&app, &webview, &state);
        Self(Rc::new_cyclic(|this| PaneParts {
            this: this.clone(),
            app,
            webview,
            urls,
            elements,
            state,
            annotations,
            hover,
            identity: RefCell::new(identity),
            is_hovered: Cell::default(),
            is_page_hovered: Cell::default(),
            hand_off_hold: Cell::default(),
            is_guest_destroyed: Cell::default(),
        }))
    }

    #[must_use]
    pub fn state(&self) -> &Live<PaneState> {
        &self.0.state
    }

    #[must_use]
    pub fn annotations(&self) -> &Annotations {
        &self.0.annotations
    }

    #[must_use]
    pub fn elements(&self) -> &PaneElements {
        &self.0.elements
    }

    pub(crate) fn webview(&self) -> &Rc<dyn Webview> {
        &self.0.webview
    }

    pub(crate) fn app(&self) -> &BrowserApp {
        &self.0.app
    }

    /// Who the pane is for from now on.
    pub fn identify(&self, identity: PaneIdentity) {
        self.0.identity.replace(identity);
    }

    pub(crate) fn identity(&self) -> PaneIdentity {
        self.0.identity.borrow().clone()
    }

    fn set(&self, change: impl FnOnce(&mut PaneState)) {
        self.0.state.set(|state| change(&mut state.0));
    }

    fn now(&self) -> PaneState {
        self.0.state.get().0.clone()
    }

    fn registered_guest(&self) -> Option<i64> {
        self.0.state.get().0.registered_guest
    }

    /// Whether a push of the main process is about this pane's page.
    fn is_own(&self, web_contents_id: Number) -> bool {
        self.registered_guest()
            .is_some_and(|own| Number::from(own) == web_contents_id)
    }

    // The keyboard and the mouse.

    pub fn hover(&self, is_over: bool) {
        self.0.is_hovered.set(is_over);
    }

    fn pane_element(&self) -> Option<Element> {
        in_page(&self.0.elements.pane)
    }

    /// The mouse is over the pane, or the keyboard is in it. The original's page is an element of the pane, so both
    /// count there too.
    fn is_worked_in(&self) -> bool {
        self.0.is_hovered.get()
            || self.0.is_page_hovered.get()
            || self
                .pane_element()
                .is_some_and(|pane| has_focus_inside(&pane))
    }

    /// `paneActive`: the user works in this pane, and not in a text field.
    #[must_use]
    pub fn is_active(&self, event: Option<&web_sys::Event>) -> bool {
        let target = event.and_then(target_element);
        let is_field =
            target.is_some_and(|target| matches!(target.tag_name().as_str(), "INPUT" | "TEXTAREA"));
        !is_field && self.is_worked_in()
    }

    /// `isPaneNote`: the key goes to a note of this pane, the one note or an annotation's.
    #[must_use]
    pub fn is_note(&self, event: Option<&web_sys::Event>) -> bool {
        let Some(target) = event.and_then(target_element) else {
            return false;
        };
        let is_inside = self
            .pane_element()
            .is_some_and(|pane| pane.contains(Some(&target)));
        is_inside
            && (in_page(&self.0.elements.note).as_ref() == Some(&target)
                || target.has_attribute(ANNOTATION_NOTE_ATTRIBUTE))
    }

    /// Whether Undo takes back a mark. A note with text in it keeps the undo of its own text.
    #[must_use]
    pub fn may_undo_mark(&self, event: Option<&web_sys::Event>) -> bool {
        if !self.is_note(event) {
            return self.is_active(event);
        }
        let field = event.and_then(target_element);
        let field = field.and_then(|target| target.dyn_into::<HtmlInputElement>().ok());
        field.is_some_and(|field| field.value().is_empty())
    }

    /// Puts the keyboard in the note: the active annotation's, or the one note while there is none. What the user types
    /// or says while they draw then goes with what they draw. A dictation that is under way moves there too.
    pub fn focus_note(&self) {
        let active = self.pane_element().and_then(|pane| {
            let selector = format!("[data-active=\"true\"] [{ANNOTATION_NOTE_ATTRIBUTE}]");
            pane.query_selector(&selector).ok().flatten()
        });
        let Some(note) = active.or_else(|| in_page(&self.0.elements.note)) else {
            return;
        };
        // A second pane in Mark mode does not take the keyboard back to itself.
        if page::focused().as_ref() != Some(&note) {
            focus_in_place(&note);
        }
        self.0.app.keyboard.move_dictation_to(note);
    }

    /// The note of the active annotation took the keyboard. A dictation that [`Self::take_single_row_note`] took off the
    /// one note goes on there.
    pub fn active_note_focused(&self, note: Element) {
        if self.0.hand_off_hold.take() {
            self.0.app.keyboard.move_dictation_to(note);
        }
    }

    // Marks.

    /// The text of the one note, which becomes the note of annotation 1. A dictation into it is taken off first, so
    /// that what is said is not carried over as typed text and then written a second time.
    fn take_single_row_note(&self) -> String {
        let Some(note) = in_page(&self.0.elements.note) else {
            return String::new();
        };
        if self.0.app.keyboard.detach_dictation_from(note.clone()) {
            self.0.hand_off_hold.set(true);
        }
        note.dyn_into::<HtmlInputElement>()
            .map(|note| note.value())
            .unwrap_or_default()
    }

    /// A point on the canvas, in the page's own pixels.
    fn page_point(&self, point: DrawPoint) -> DrawPoint {
        in_page_pixels(point, self.0.state.get().0.zoom_factor)
    }

    async fn pick_at_point(self, point: DrawPoint) {
        let point = self.page_point(point);
        let picked = self
            .0
            .webview
            .run_script(&pick_at_point_script(point.x, point.y))
            .await;
        let picked = picked.and_then(|answer| {
            serde_json::from_value::<Option<BrowserPickedElement>>(answer).map_err(|error| {
                CaughtError {
                    name: Some("SyntaxError".to_owned()),
                    message: error.to_string(),
                    ..CaughtError::default()
                }
            })
        });
        match picked {
            Ok(None) => {}
            Ok(Some(element)) => {
                let note = self.take_single_row_note();
                self.0.annotations.add_element(element, &note);
                self.set(|state| state.note.clear());
            }
            Err(error) => {
                self.0
                    .app
                    .window
                    .report_failure("browser", "inspect", &error);
                let shown = if error.name.is_some() {
                    PaneError::Said(rejection_message(&error).to_owned())
                } else {
                    PaneError::InspectFailed
                };
                self.set(|state| state.error = Some(shown));
            }
        }
    }

    fn send_wheel(&self, point: DrawPoint, delta: (f64, f64), shift: bool) {
        self.0.webview.send_wheel(WheelInput {
            x: round(point.x),
            y: round(point.y),
            delta_x: delta.0,
            delta_y: delta.1,
            shift,
        });
    }

    /// The canvas lies over the page, so it passes the wheel on. The page scrolls what is under the mouse. With Ctrl or
    /// Cmd it zooms.
    pub fn mark_wheel(&self, event: &web_sys::WheelEvent, point: DrawPoint) {
        if event.ctrl_key() || event.meta_key() {
            if event.delta_y() < 0.0 {
                self.zoom_in();
            } else if event.delta_y() > 0.0 {
                self.zoom_out();
            }
            return;
        }
        // A wheel that is sent counts the other way from one that is heard.
        self.send_wheel(
            point,
            (-event.delta_x(), -event.delta_y()),
            event.shift_key(),
        );
    }

    pub fn toggle_mark(&self) {
        self.set(|state| state.mark_mode = !state.mark_mode);
    }

    /// Takes the outline of what a click would pick off the page.
    pub fn clear_hover(&self) {
        self.0.hover.ask(None);
    }

    /// Esc ends Mark mode, and only that: the window the pane is in hears nothing of the key. A pane that is not
    /// worked in leaves it alone.
    pub fn follow_escape(&self) -> Option<Listener> {
        let pane = self.clone();
        let document = page::document()?;
        Some(Listener::capture(&document, "keydown", move |event| {
            if !page::is_key(&event, "Escape") || !pane.is_worked_in() {
                return;
            }
            event.prevent_default();
            event.stop_propagation();
            event.stop_immediate_propagation();
            pane.set(|state| state.mark_mode = false);
        }))
    }

    // The page.

    /// Follows what the page does for as long as the pane is there, and gives the page to the main process, so that an
    /// agent can use it.
    pub fn follow_page(&self) -> Subscription {
        let hears = self.clone();
        let heard = self
            .0
            .webview
            .hear(Rc::new(move |event| hears.on_page_event(event)));
        self.register();
        let reveals = self.clone();
        let fallback = self.0.app.later(REVEAL_FALLBACK_MS, move || {
            reveals.set(|state| state.page_ready = true)
        });
        let pane = self.clone();
        Subscription::new(move || {
            drop(heard);
            drop(fallback);
            // Only the page this pane registered. Another pane for the same task may have registered its own by now.
            if let Some(guest) = pane.registered_guest() {
                pane.set(|state| state.registered_guest = None);
                pane.unregister(guest);
                let task_id = pane.identity().task_id;
                pane.0
                    .app
                    .sessions
                    .set(|sessions| sessions.clear_browser_guest(&task_id, guest));
            }
        })
    }

    fn on_page_event(&self, event: &WebviewEvent) {
        match event {
            WebviewEvent::DidNavigate | WebviewEvent::DidNavigateInPage => self.on_url_changed(),
            WebviewEvent::DomReady => {
                self.register();
                self.set(|state| {
                    state.crash_kind = None;
                    state.page_ready = true;
                });
            }
            WebviewEvent::DidStopLoading => self.set(|state| state.page_ready = true),
            WebviewEvent::RenderProcessGone { reason } => {
                let kind = browser_crash_kind(reason.as_deref());
                self.set(|state| state.crash_kind = Some(kind));
            }
            WebviewEvent::Close => {
                let identity = self.identity();
                drop(forget_url_of_closed_page(
                    &self.0.app,
                    &identity.task_id,
                    identity.project_id.as_deref(),
                ));
            }
            WebviewEvent::Destroyed => self.on_guest_destroyed(),
            WebviewEvent::PointerOver(is_over) => self.0.is_page_hovered.set(*is_over),
        }
    }

    fn on_url_changed(&self) {
        // With no page there is no address, and the next event has one.
        let Some(url) = self.0.webview.url() else {
            return;
        };
        self.set(|state| {
            state.url_input.clone_from(&url);
            state.current_url.clone_from(&url);
            state.can_go_back = self.0.webview.can_go_back();
            state.can_go_forward = self.0.webview.can_go_forward();
        });
        if is_web_address(&url, "") {
            self.0.urls.record_navigation(&url);
        }
    }

    /// The page is gone while its pane is there: it closed itself, or it died. The pane closes. A window that closes
    /// ends its pages too, and then the pane is left alone.
    fn on_guest_destroyed(&self) {
        if self.0.is_guest_destroyed.get() || self.0.app.closing.is_closing() {
            return;
        }
        self.0.is_guest_destroyed.set(true);
        if let Some(guest) = self.registered_guest() {
            self.release_guest(guest);
        }
        close_browser_for_dead_guest(&self.0.app, &self.identity().task_id);
    }

    fn release_guest(&self, guest: i64) {
        self.set(|state| state.registered_guest = None);
        let task_id = self.identity().task_id;
        self.0
            .app
            .sessions
            .set(|sessions| sessions.clear_browser_guest(&task_id, guest));
    }

    fn unregister(&self, guest: i64) {
        drop(self.0.app.ask(UnregisterPane {
            web_contents_id: guest.into(),
        }));
    }

    /// Tells the main process of the page, once for each page. The page has its number once it is ready.
    fn register(&self) {
        if self.0.is_guest_destroyed.get() {
            return;
        }
        let Some(guest) = self.0.webview.web_contents_id().filter(|id| *id > 0) else {
            return;
        };
        let before = self.registered_guest();
        if before == Some(guest) {
            return;
        }
        if let Some(before) = before {
            self.release_guest(before);
            self.unregister(before);
        }
        self.set(|state| state.registered_guest = Some(guest));
        let visibility = self.identity().visibility;
        self.send_registration(guest, Some(visibility));
        // Here too, and not only when the size changes: the next call of an agent can be a screenshot.
        self.report_size(guest);
        let task_id = self.identity().task_id;
        self.0
            .app
            .sessions
            .set(|sessions| sessions.set_browser_guest(&task_id, guest));
    }

    fn send_registration(&self, guest: i64, visibility: Option<BrowserPaneVisibility>) {
        let identity = self.identity();
        let input = BrowserPaneRegisterInput {
            session_id: identity.session_id,
            task_id: identity.task_id,
            project_id: identity.project_id,
            web_contents_id: guest.into(),
            url: self.0.webview.url().filter(|url| !url.is_empty()),
            visibility,
        };
        drop(self.0.app.ask(RegisterPane { input }));
    }

    /// The pane is for someone else now, on the same page. The main process keeps the handle an agent has.
    pub fn send_identity(&self) {
        if let Some(guest) = self.registered_guest() {
            self.send_registration(guest, None);
        }
    }

    pub fn send_visibility(&self, visibility: BrowserPaneVisibility) {
        if let Some(guest) = self.registered_guest() {
            drop(self.0.app.ask(SetPaneVisibility {
                web_contents_id: guest.into(),
                visibility,
            }));
        }
    }

    fn report_size(&self, guest: i64) {
        let Some(container) = in_page(&self.0.elements.container) else {
            return;
        };
        let rect = container.get_bounding_client_rect();
        if rect.width() > 0.0 && rect.height() > 0.0 {
            drop(self.0.app.ask(SetPaneWidgetSize {
                web_contents_id: guest.into(),
                width: rect.width().into(),
                height: rect.height().into(),
            }));
        }
    }

    /// Tells the main process how large the page is, now and after each change. It sees only the whole window, and an
    /// agent that asks for a width needs the real one.
    pub fn follow_size(
        &self,
        guest: Option<i64>,
    ) -> Option<(SizeWatch, Rc<RefCell<Option<Subscription>>>)> {
        let container = in_page(&self.0.elements.container)?;
        let guest = guest?;
        let timer = Rc::new(RefCell::new(None));
        let (pane, waits) = (self.clone(), Rc::clone(&timer));
        let watch = SizeWatch::new(move || {
            let reports = pane.clone();
            let report = pane.0.app.later(PANE_WIDGET_REPORT_DEBOUNCE_MS, move || {
                reports.report_size(guest)
            });
            waits.replace(Some(report));
        })?;
        watch.watch(&container);
        self.report_size(guest);
        Some((watch, timer))
    }

    /// Keeps the size of the annotation bar. The words that an agent drives keep clear of it.
    pub fn follow_bar(&self) -> Option<SizeWatch> {
        let bar = in_page(&self.0.elements.bar)?
            .dyn_into::<HtmlElement>()
            .ok()?;
        let (pane, measured) = (self.clone(), bar.clone());
        let measure = move || {
            let bar_box = BarBox {
                width: measured.offset_width(),
                height: measured.offset_height(),
            };
            pane.set(|state| state.bar_box = bar_box);
        };
        measure();
        let watch = SizeWatch::new(measure)?;
        watch.watch(&bar);
        Some(watch)
    }

    /// Keeps the height of the pane, which says how tall the list of annotations may grow.
    pub fn follow_height(&self) -> Option<SizeWatch> {
        let element = self.pane_element()?;
        let pane = self.clone();
        let watch = SizeWatch::of_each(move |entries| {
            let height = entries.first().map_or(0.0, |entry| entry.height);
            if height > 0.0 {
                pane.set(|state| state.pane_height = round(height));
            }
        })?;
        watch.watch(&element);
        Some(watch)
    }

    pub fn reload(&self) {
        self.0.webview.reload();
    }

    pub fn go_back(&self) {
        self.0.webview.go_back();
    }

    pub fn go_forward(&self) {
        self.0.webview.go_forward();
    }

    /// The user's Close: it ends the page and gives its memory back.
    pub fn close_browser(&self) {
        let PaneIdentity {
            task_id,
            project_id,
            ..
        } = self.identity();
        let app = &self.0.app;
        drop(close_browser_for_task(
            &app.core,
            &app.window,
            &app.sessions,
            task_id,
            project_id,
        ));
    }

    // Zoom.

    fn apply_zoom(&self, factor: f64) {
        let zoom_factor = factor.clamp(MIN_ZOOM, MAX_ZOOM);
        // The original's call throws before the page is there, and the zoom that shows stays.
        if self.0.webview.set_zoom_factor(zoom_factor) {
            self.set(|state| state.zoom_factor = zoom_factor);
        }
    }

    pub fn zoom_in(&self) {
        self.apply_zoom(step_zoom(self.now().zoom_factor, ZoomDirection::In));
    }

    pub fn zoom_out(&self) {
        self.apply_zoom(step_zoom(self.now().zoom_factor, ZoomDirection::Out));
    }

    pub fn reset_zoom(&self) {
        self.apply_zoom(1.0);
    }

    /// The main process zooms for a Ctrl+wheel in the page, and says what the zoom is now.
    pub fn follow_zoom(&self) -> Subscription {
        let pane = self.clone();
        self.0.app.hear(move |push: OnZoomChanged| {
            // Every pane of the window hears it. One that is not registered yet takes it.
            if pane.registered_guest().is_none() || pane.is_own(push.web_contents_id) {
                pane.set(|state| state.zoom_factor = push.factor.get());
            }
        })
    }

    // Addresses.

    fn load(&self, url: String, failed: fn(String) -> PaneError) {
        let answer = self.0.webview.load_url(&url);
        let pane = self.clone();
        drop(self.0.app.start(async move {
            if answer.await.is_err() {
                pane.set(|state| state.error = Some(failed(url)));
            }
        }));
    }

    pub fn type_url(&self, url: String) {
        self.set(|state| state.url_input = url);
    }

    /// Goes to the address in the field.
    pub fn navigate(&self) {
        match read_address(&self.now().url_input) {
            Ok(url) => {
                self.set(|state| state.error = None);
                // The original's call throws before the page is there, and no line says so.
                if self.0.webview.web_contents_id().is_some() {
                    self.load(url, PaneError::FailedToLoad);
                }
            }
            Err(error) => self.set(|state| state.error = Some(error)),
        }
    }

    /// Opens a link the user clicked in the terminal. It was checked there.
    pub fn open_link(&self, url: &str) {
        self.load(url.to_owned(), PaneError::FailedToOpen);
    }

    pub fn save_as_project_default(&self) {
        let current_url = self.now().current_url;
        let shown = self.0.webview.url().filter(|url| !url.is_empty());
        let target = shown.unwrap_or(current_url);
        if target.is_empty() {
            return;
        }
        self.set(|state| state.pinning = true);
        let saved = self.0.urls.save_for_project(target);
        let pane = self.clone();
        drop(self.0.app.start(async move {
            let toast = match saved.await {
                Ok(()) => NewToast::timed(
                    ToastVariant::Success,
                    t!("Default URL saved"),
                    t!("The Kangentic browser opens it for this project."),
                ),
                Err(error) => {
                    let fields = ipc_failure_toast_fields(&error);
                    NewToast {
                        reported: fields.reported,
                        ..NewToast::timed(
                            ToastVariant::Error,
                            t!("Couldn't save URL"),
                            fields.message,
                        )
                    }
                }
            };
            pane.0.app.toasts.add_toast(toast);
            pane.set(|state| state.pinning = false);
        }));
    }

    // Sending.

    pub fn type_note(&self, note: String) {
        self.set(|state| state.note = note);
    }

    pub fn move_bar(&self, corner: AnnotationBarCorner) {
        self.set(|state| state.bar_corner = corner);
        write_bar_corner(self.identity().project_id.as_deref(), corner);
    }

    /// Sends the page as it looks, with its annotations, to the agent.
    pub fn send(&self, overlay: &DrawingOverlay) {
        let Some(canvas) = in_page(&self.0.elements.canvas) else {
            return;
        };
        let rect = canvas.get_bounding_client_rect();
        self.send_drawn(overlay.strokes(), (rect.width(), rect.height()));
    }

    /// [`send`](Self::send) with what is on the canvas, whose size is `overlay_size`.
    pub fn send_drawn(&self, strokes: Vec<Stroke>, overlay_size: (f64, f64)) {
        let sent = Sent {
            strokes,
            overlay_size,
            // As they are when the user sends. What they write meanwhile is not in it.
            identity: self.identity(),
            note: if self.0.annotations.state().get().0.has_annotations() {
                String::new()
            } else {
                self.now().note
            },
            current_url: self.now().current_url,
            marks: self.0.annotations.marks(),
        };
        self.set(|state| {
            state.sending = true;
            state.error = None;
        });
        let pane = self.clone();
        drop(self.0.app.start(async move {
            if let Err(error) = pane.capture_and_send(sent).await {
                pane.show_send_failure(&error);
            }
            pane.set(|state| state.sending = false);
        }));
    }

    async fn capture_and_send(&self, sent: Sent) -> Result<(), CaughtError> {
        let (app, webview) = (&self.0.app, self.0.webview.as_ref());
        let png_base64 = composite_capture(
            webview,
            &app.timers,
            app.canvas.as_ref(),
            &sent.strokes,
            sent.overlay_size,
        )
        .await?;
        // A page that never answers sends no selection.
        let selected = within_timeout(
            &app.timers,
            webview.run_script(SELECTED_TEXT_SCRIPT),
            GUEST_CALL_TIMEOUT_MS,
        )
        .await
        .transpose()?;
        let selected_text = match selected {
            Some(Value::String(text)) => text,
            _ => String::new(),
        };
        let url = webview.url().unwrap_or(sent.current_url);
        // Which annotations the picture shows, as the page has them now.
        let status = self.0.annotations.refresh_status(&sent.marks).await;
        // What is marked from here on is not in it, and stays.
        let sent_ids = self.0.annotations.current_ids();
        let input = BrowserCaptureInput {
            session_id: sent.identity.session_id,
            task_id: sent.identity.task_id,
            project_id: Some(sent.identity.project_id),
            cwd: sent.identity.cwd,
            url,
            png_base64,
            annotations: self.0.annotations.send_inputs(status.as_ref()),
            viewport: status.as_ref().map(viewport_of),
            selected_text,
            note: sent.note,
        };
        app.ask(CaptureAndSend { input }).await?;
        self.set(|state| state.note.clear());
        self.0.annotations.clear_sent(&sent_ids);
        self.set(|state| state.mark_mode = false);
        Ok(())
    }

    fn show_send_failure(&self, error: &CaughtError) {
        let app = &self.0.app;
        app.window.report_failure("browser", "send_to_agent", error);
        let message = rejection_message(error).to_owned();
        let toast = NewToast {
            reported: ipc_error_was_reported(error),
            stay: ToastStay::Timed {
                duration_ms: Some(SEND_FAILURE_TOAST_MS.into()),
            },
            ..NewToast::timed(
                ToastVariant::Error,
                t!("Couldn't send to agent"),
                as_sentence(&message),
            )
        };
        self.set(|state| state.error = Some(PaneError::Said(message)));
        app.toasts.add_toast(toast);
    }

    // The agent.

    /// Mark mode's keys, typed in the page. The main process takes them there.
    pub fn follow_shortcuts(&self) -> Subscription {
        let pane = self.clone();
        self.0.app.hear(move |push: OnPaneShortcut| {
            if pane.is_own(push.web_contents_id)
                && push.action_id == GuestBrowserShortcut::BrowserInspect
            {
                pane.toggle_mark();
            }
        })
    }

    /// Gives the user the keyboard back after an agent's click took it into the page, and types what they typed
    /// meanwhile where they were typing.
    pub fn guard_keyboard(&self) -> KeyboardWatch {
        let guard = self.0.app.keyboard.guard();
        let app = &self.0.app;
        let (pane, watches) = (self.clone(), Rc::clone(&guard));
        let checks = RefCell::new(Vec::new());
        let input = app.hear(move |push: OnAgentInput| {
            if pane.is_own(push.web_contents_id) {
                checks.replace(pane.watch_keyboard(&watches, push.active));
            }
            pane.arm(&push);
        });
        let (pane, types) = (self.clone(), Rc::clone(&guard));
        let keys = app.hear(move |push: OnUserKeyDuringDrive| {
            if !pane.is_own(push.web_contents_id) {
                return;
            }
            let app = &pane.0.app;
            let sessions: Vec<_> = app
                .sessions
                .get()
                .sessions
                .iter()
                .map(|row| (**row).clone())
                .collect();
            if let Some(session_id) = types.user_key_during_drive(&sessions, &push.data) {
                (app.write_to_session)(&session_id, &push.data);
            }
        });
        let gestures = page::document().map(|document| {
            ["pointerdown", "keydown"].map(|name| {
                let guard = Rc::clone(&guard);
                Listener::capture(&document, name, move |event| {
                    guard.user_gesture(event.is_trusted(), target_element(&event));
                })
            })
        });
        KeyboardWatch {
            _pushes: [input, keys],
            _gestures: gestures,
        }
    }

    /// What waits is dropped when an agent starts again.
    fn watch_keyboard(&self, guard: &Rc<dyn PaneGuard>, is_active: bool) -> Vec<Subscription> {
        if is_active {
            guard.agent_input_started(self.pane_element(), self.0.app.last_focused.session_id());
            return Vec::new();
        }
        let pending = guard.agent_input_ended();
        let (pane, checks) = (self.clone(), Rc::clone(guard));
        let soon = move || checks.check(pending, pane.pane_element());
        // The page can take the keyboard after the agent's call is over.
        let (pane, finishes) = (self.clone(), Rc::clone(guard));
        let late = move || finishes.finish(pending, pane.pane_element());
        let app = &self.0.app;
        vec![
            app.later(0.0, soon),
            app.later(AGENT_INPUT_GUARD_TAIL_MS.into(), late),
        ]
    }

    /// Tells the main process that this listener has run, which the preload does in the original. It holds an agent's
    /// input back until then.
    fn arm(&self, push: &OnAgentInput) {
        if push.active {
            drop(self.0.app.ask(AgentInputArmed {
                web_contents_id: push.web_contents_id,
            }));
        }
    }

    /// Says for a session that an agent works in its page. The terminal and the pane show it.
    pub fn follow_agent(&self, session_id: &str) -> Subscription {
        let (pane, session) = (self.clone(), session_id.to_owned());
        let input = self.0.app.hear(move |push: OnAgentInput| {
            if pane.is_own(push.web_contents_id) {
                let reason = push.active.then_some(push.reason.as_deref()).flatten();
                pane.drive(&session, push.active, push.active.then_some(reason));
            }
            pane.arm(&push);
        });
        let (pane, session) = (self.clone(), session_id.to_owned());
        Subscription::new(move || {
            drop(input);
            // A pane that goes meanwhile leaves nothing behind that shows an agent.
            pane.drive(&session, false, None);
        })
    }

    fn drive(&self, session_id: &str, is_active: bool, reason: Option<Option<&str>>) {
        self.0
            .app
            .drives
            .set(|drives| drives.set_agent_driving(session_id, is_active, reason));
    }

    /// Follows the size an agent gives the page. A pane that comes later than that asks for it once.
    pub fn follow_viewport(&self, guest: Option<i64>) -> Subscription {
        let is_over = Rc::new(Cell::new(false));
        let pane = self.clone();
        let pushes = self.0.app.hear(move |push: OnViewportOverride| {
            if pane.is_own(push.web_contents_id) {
                let shown = push.r#override.map(Shared::new);
                pane.set(|state| state.viewport_override = shown);
            }
        });
        if let Some(guest) = guest {
            let answer = self.0.app.ask(GetViewportOverride {
                web_contents_id: guest.into(),
            });
            let (pane, is_over) = (self.clone(), Rc::clone(&is_over));
            drop(self.0.app.start(async move {
                // The main process reports its own failures.
                if let Ok(Some(seeded)) = answer.await
                    && !is_over.get()
                {
                    // One that was pushed meanwhile is newer.
                    pane.set(|state| {
                        state
                            .viewport_override
                            .get_or_insert_with(|| Shared::new(seeded));
                    });
                }
            }));
        }
        Subscription::new(move || {
            is_over.set(true);
            drop(pushes);
        })
    }

    pub fn clear_viewport(&self) {
        if let Some(guest) = self.registered_guest() {
            drop(self.0.app.ask(ClearViewportOverride {
                web_contents_id: guest.into(),
            }));
        }
    }
}

/// What the guard of the keyboard listens to, until this is dropped.
pub struct KeyboardWatch {
    _pushes: [Subscription; 2],
    _gestures: Option<[Listener; 2]>,
}

/// What a Send takes with it.
struct Sent {
    strokes: Vec<Stroke>,
    overlay_size: (f64, f64),
    identity: PaneIdentity,
    note: String,
    current_url: String,
    marks: Marks,
}

impl DrawingHost for Pane {
    fn on_stroke_start(&self) {
        self.set(|state| state.stroke_active = true);
        self.focus_note();
    }

    fn on_stroke_end(&self, stroke: Stroke) -> LocalBoxFuture<'static, ()> {
        self.set(|state| state.stroke_active = false);
        let pane = self.clone();
        async move {
            let takes = pane.clone();
            pane.0
                .annotations
                .add_overlay_stroke(&stroke, move || takes.take_single_row_note())
                .await;
            pane.set(|state| state.note.clear());
        }
        .boxed_local()
    }

    fn on_click(&self, point: DrawPoint) {
        drop(self.0.app.start(self.clone().pick_at_point(point)));
    }

    fn on_hover(&self, point: Option<DrawPoint>) {
        self.0.hover.ask(point);
    }

    fn on_middle_drag(&self, delta_x: f64, delta_y: f64, point: DrawPoint) {
        // The page follows the hand.
        self.send_wheel(point, (delta_x, delta_y), false);
    }
}

/// A pane as the back and forward buttons of the mouse see it. It does not keep the pane.
struct NavigationTarget(Weak<PaneParts>);

impl Pane {
    #[must_use]
    pub fn navigation_target(&self) -> Rc<dyn BrowserNavigationTarget> {
        Rc::new(NavigationTarget(self.0.this.clone()))
    }
}

impl NavigationTarget {
    fn pane(&self) -> Option<Pane> {
        self.0.upgrade().map(Pane)
    }
}

impl BrowserNavigationTarget for NavigationTarget {
    fn is_active(&self) -> bool {
        self.pane().is_some_and(|pane| pane.is_worked_in())
    }

    fn web_contents_id(&self) -> Option<i64> {
        self.pane()?.registered_guest()
    }

    fn can_go_back(&self) -> bool {
        self.pane().is_some_and(|pane| pane.0.webview.can_go_back())
    }

    fn can_go_forward(&self) -> bool {
        self.pane()
            .is_some_and(|pane| pane.0.webview.can_go_forward())
    }

    fn go_back(&self) {
        if let Some(pane) = self.pane() {
            pane.go_back();
        }
    }

    fn go_forward(&self) {
        if let Some(pane) = self.pane() {
            pane.go_forward();
        }
    }
}

/// Asks the page one question at a time what a click would pick. A page that cannot answer has no outline.
fn hover_runner(
    app: &BrowserApp,
    webview: &Rc<dyn Webview>,
    state: &Live<PaneState>,
) -> LatestOnlyRunner<Option<DrawPoint>> {
    let (webview, state, runs) = (Rc::clone(webview), state.clone(), app.clone());
    let ask = move |point: Option<DrawPoint>| {
        let script = point.map_or_else(
            || MARK_HOVER_CLEAR_SCRIPT.to_owned(),
            |point| {
                let point = in_page_pixels(point, state.get().0.zoom_factor);
                hover_at_point_script(point.x, point.y)
            },
        );
        webview.run_script(&script).map(drop).boxed_local()
    };
    LatestOnlyRunner::new(ask, move |rest| runs.window.spawn(rest))
}

fn in_page_pixels(point: DrawPoint, zoom_factor: f64) -> DrawPoint {
    let scale = positive_zoom(zoom_factor);
    DrawPoint {
        x: point.x / scale,
        y: point.y / scale,
    }
}

/// Where the annotation bar is, from the page's corner.
fn bar_rect(elements: &PaneElements) -> Option<AnnotationLayerRect> {
    let bar = in_page(&elements.bar)?.get_bounding_client_rect();
    let container = in_page(&elements.container)?.get_bounding_client_rect();
    Some(AnnotationLayerRect {
        x: (bar.left() - container.left()).into(),
        y: (bar.top() - container.top()).into(),
        width: bar.width().into(),
        height: bar.height().into(),
    })
}

fn target_element(event: &web_sys::Event) -> Option<Element> {
    event.target()?.dyn_into().ok()
}

/// Whether a text starts with `http:` or `https:`, in any case, and then `rest`.
fn is_web_address(text: &str, rest: &str) -> bool {
    ["http:", "https:"].iter().any(|scheme| {
        let start = text.get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme))
            && text[scheme.len()..].starts_with(rest)
    })
}

/// The address for what the user typed. Without a scheme it is `http`.
fn read_address(typed: &str) -> Result<String, PaneError> {
    let candidate = if is_web_address(typed, "//") {
        typed.to_owned()
    } else {
        format!("http://{typed}")
    };
    let url = Url::parse(&candidate).map_err(|_| PaneError::InvalidUrl(typed.to_owned()))?;
    if matches!(url.scheme(), "http" | "https") {
        Ok(url.into())
    } else {
        Err(PaneError::NotAWebAddress)
    }
}
