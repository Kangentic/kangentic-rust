use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use kangentic_i18n::{language, t};
use kangentic_shared_content::artifacts::viewer_protocol::{
    ARTIFACT_VIEWER_PARTITION, VIEWER_GLOBAL, ViewerEvent, ViewerInsets, ViewerLabels, ViewerMark,
    ViewerMarkPlaces, ViewerPlace, ViewerPoint, ViewerPressedTool, ViewerShowFailure,
    ViewerShowRequest, ViewerShowResult, ViewerTheme, ViewerThemeColors, ViewerTool,
    ViewerToolKeys, ViewerViewKey, ViewerZoomKey,
};
use kangentic_shared_types::{
    ArtifactBoardSize, ArtifactPickedElement, Number, ViewerVersionRef, ViewerVersionRefOriginal,
};
use kangentic_ui_common::page::{self, Frame};
use kangentic_ui_hooks::ipc_error::describe_ipc_error;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CIRCLE_ALERT;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use super::links::live_link_page::{LiveLinkPage, OnLivePageClosed};
use super::links::open_in_default_browser::{invalid_url, set_parameter};
use crate::app::{ArtifactsApp, use_artifacts_app};
use crate::guest::{Guest, GuestEvent, GuestPage};
use crate::messages::{ArtifactUrls, PickElement};
use crate::page_state::motion_reduced;

/// What the viewer tells the view around it.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewerSays {
    /// The canvas rests here now.
    View(ViewerPlace),
    Stroke {
        board: Number,
        board_title: String,
        points: Vec<ViewerPoint>,
        board_size: ArtifactBoardSize,
    },
    Picked {
        board: Number,
        board_title: String,
        element: ArtifactPickedElement,
    },
    PickMissed,
    /// The pick of this element was half of a double click.
    PickWithdrawn {
        board: Number,
        selector: String,
    },
    Boxed {
        board: Number,
        board_title: String,
        element: ArtifactPickedElement,
    },
    /// The mark of the note with this number was clicked.
    Mark(Number),
    Moving,
    Places(ViewerMarkPlaces),
    Back,
    Send,
    /// A note's mark was right-clicked, at this point of the window.
    BoardMenu {
        board: Number,
        mark: Number,
        x: f64,
        y: f64,
    },
    BoardMenuDismissed,
    CopyBoard(Number),
    ToolKey(ViewerPressedTool),
    ZoomKey(ViewerZoomKey),
    /// Escape was pressed on the canvas, and its page had nothing to end with it.
    Escape {
        /// It was pressed in a live board, whose page can make one up.
        from_board: bool,
    },
    /// A board was made live, or none is any more.
    Live(Option<Number>),
    ToggleView,
    ViewClick,
    ViewKey(ViewerViewKey),
    /// The page draws the edge that says the Designer works, because the app's own would be under it.
    DrawsEdge,
}

/// The app's colors, which the viewer's page cannot read for itself.
fn theme_colors() -> ViewerThemeColors {
    let style = page::document()
        .and_then(|document| document.document_element())
        .zip(page::window())
        .and_then(|(root, window)| window.get_computed_style(&root).ok().flatten());
    let color = |name: &str| {
        let color = style
            .as_ref()
            .and_then(|style| style.get_property_value(name).ok());
        color.unwrap_or_default().trim().to_owned()
    };
    let edge = color("--color-edge");
    ViewerThemeColors {
        background: color("--color-surface"),
        dot: edge.clone(),
        muted: Some(color("--color-fg-muted")),
        border: Some(edge),
        accent: Some(color("--color-accent")),
    }
}

const PNG_DATA_URL_PREFIX: &str = "data:image/png;base64,";

/// Chromium's code of a load that another load took the place of.
const ERR_ABORTED: i32 = -3;

/// How many polls in a row may fail while the viewer is there.
const MAX_FAILED_POLLS: u32 = 3;

fn report_viewer_failure(app: &ArtifactsApp, reason: ViewerShowFailure) {
    let operation = match reason {
        ViewerShowFailure::BadManifest => "viewer_bad_manifest",
        ViewerShowFailure::LoadFailed => "viewer_load_failed",
        ViewerShowFailure::NoToken => "viewer_no_token",
        // Somebody deleted the files, which is nothing to look into.
        ViewerShowFailure::NotFound => return,
    };
    let error = CaughtError {
        name: Some("Error".to_owned()),
        message: "The artifact viewer showed a failure".to_owned(),
        ..CaughtError::default()
    };
    app.ids.report_failure("artifacts", operation, &error);
}

/// Whether the viewer's own page is what shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    Present,
    Missing,
    OtherPage,
}

async fn viewer_presence(guest: &dyn Guest) -> Option<Presence> {
    let question = format!(
        "new Promise((resolve) => {{
    const answer = () => resolve(window.{VIEWER_GLOBAL} ? 'present' : location.protocol === 'http:' ? 'missing' : 'other_page');
    if (document.readyState === 'complete') answer();
    else window.addEventListener('load', answer, {{ once: true }});
  }})"
    );
    match guest.run(question).await.ok()?.as_str()? {
        "present" => Some(Presence::Present),
        "missing" => Some(Presence::Missing),
        _ => Some(Presence::OtherPage),
    }
}

/// A value as a script holds it.
fn script_value(value: &impl Serialize) -> String {
    // Every type here is plain data, which always serializes.
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned())
}

/// Asks a page to do one of the viewer's commands. What it answers with in another shape counts as nothing.
fn command<Answer: DeserializeOwned>(
    guest: &dyn Guest,
    name: &str,
    given: &[String],
) -> LocalBoxFuture<'static, Result<Option<Answer>, CaughtError>> {
    let asked = guest.run(format!(
        "window.{VIEWER_GLOBAL}.{name}({})",
        given.join(", ")
    ));
    Box::pin(async move { Ok(serde_json::from_value(asked.await?).ok()) })
}

/// The viewer's page, for the frame and for the view that holds its handle.
struct Viewer {
    app: ArtifactsApp,
    guest: RefCell<Option<Rc<dyn Guest>>>,
    /// Counts the loads of the page, so an answer of the one before is told apart.
    loads: Cell<u32>,
    /// Where the canvas was last, so a page that loads again opens there.
    last_view: RefCell<Option<ViewerPlace>>,
    /// The board that the page says is live.
    live_board: Signal<Option<Number>>,
    /// The frame is there.
    life: Life,
    onsay: EventHandler<ViewerSays>,
}

impl Viewer {
    fn guest(&self) -> Option<Rc<dyn Guest>> {
        self.guest.borrow().clone()
    }

    fn say(&self, says: ViewerSays) {
        if !self.life.is_over() {
            self.onsay.call(says);
        }
    }

    fn keep_view(&self, view: ViewerPlace) {
        self.last_view.replace(Some(view.clone()));
        self.say(ViewerSays::View(view));
    }

    /// Ends the live board. Answers whether there was one.
    fn leave_live(&self) -> bool {
        let mut live_board = self.live_board;
        if live_board.peek().is_none() {
            return false;
        }
        live_board.set(None);
        self.tell("setLive", &["null".to_owned()]);
        true
    }

    /// Tells the page something. One that is gone, or has not loaded, does not hear it, and gets it with its next
    /// load.
    fn tell(&self, name: &'static str, given: &[String]) {
        if let Some(guest) = self.guest() {
            let told = command::<Value>(&*guest, name, given);
            drop(self.app.start(async move { drop(told.await) }));
        }
    }

    /// Moves the canvas, and keeps where it ends.
    fn move_canvas(self: &Rc<Self>, name: &'static str) {
        let Some(guest) = self.guest() else {
            return;
        };
        let reduce_motion = script_value(&motion_reduced());
        let moved = command::<ViewerPlace>(&*guest, name, &[reduce_motion]);
        let this = Rc::clone(self);
        drop(self.app.start(async move {
            if let Ok(Some(view)) = moved.await {
                this.keep_view(view);
            }
        }));
    }

    async fn refresh_places(self: Rc<Self>) {
        let Some(guest) = self.guest() else {
            return;
        };
        if let Ok(Some(places)) = command(&*guest, "markPlaces", &[]).await {
            self.say(ViewerSays::Places(places));
        }
    }

    /// The picture of the canvas with every mark in it, without the start of its data URL.
    async fn capture(self: Rc<Self>) -> Option<String> {
        let guest = self.guest()?;
        // The sign that the Designer works is no part of the canvas. Where the page draws the edge of it, it goes first.
        let draws_edge = guest.is_own_window();
        if draws_edge {
            // With a page that does not answer the picture fails too, and that is told below.
            let _ = command::<bool>(&*guest, "setDesignerEdge", &["false".to_owned()]).await;
        }
        // One that cannot move is pictured as it is.
        let moved = command::<bool>(&*guest, "showMarks", &[]).await;
        let captured = guest.capture().await;
        if draws_edge {
            self.tell("setDesignerEdge", &["true".to_owned()]);
        }
        if let Ok(Some(true)) = moved {
            let back = command::<ViewerPlace>(&*guest, "returnFromMarks", &[]);
            let this = Rc::clone(&self);
            drop(self.app.start(async move {
                if let Ok(Some(view)) = back.await {
                    this.keep_view(view);
                }
            }));
        }
        match captured {
            Ok(data_url) => data_url?
                .strip_prefix(PNG_DATA_URL_PREFIX)
                .map(str::to_owned),
            Err(error) => {
                self.app.ids.report_failure("artifacts", "capture", &error);
                None
            }
        }
    }
}

/// What the view does with the viewer. A clone is the same one. While there is no viewer nothing happens.
#[derive(Clone, Default)]
pub struct ArtifactViewerHandle(Rc<RefCell<Option<Rc<Viewer>>>>);

impl PartialEq for ArtifactViewerHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl ArtifactViewerHandle {
    fn viewer(&self) -> Option<Rc<Viewer>> {
        self.0.borrow().clone()
    }

    #[must_use]
    pub fn is_there(&self) -> bool {
        self.0.borrow().is_some()
    }

    /// Glides to the mark with this number.
    pub fn glide_to(&self, number: usize, reduce_motion: bool) {
        if let Some(viewer) = self.viewer() {
            viewer.tell(
                "glideTo",
                &[number.to_string(), script_value(&reduce_motion)],
            );
        }
    }

    /// The canvas with every mark, as the base64 of a PNG.
    pub fn capture(&self) -> impl Future<Output = Option<String>> + 'static {
        let viewer = self.viewer();
        async move { viewer?.capture().await }
    }

    pub fn reset(&self) {
        self.move_canvas("reset");
    }

    pub fn fit_width(&self) {
        self.move_canvas("fitWidth");
    }

    pub fn fit_view(&self) {
        self.move_canvas("fitView");
    }

    fn move_canvas(&self, name: &'static str) {
        if let Some(viewer) = self.viewer() {
            viewer.move_canvas(name);
        }
    }

    /// Ends the live board. Answers whether there was one.
    #[must_use]
    pub fn leave_live(&self) -> bool {
        self.viewer().is_some_and(|viewer| viewer.leave_live())
    }

    /// Gives the canvas the keyboard.
    pub fn focus(&self) {
        if let Some(guest) = self.viewer().and_then(|viewer| viewer.guest()) {
            guest.focus();
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum FailureReason {
    /// The artifact's address did not come.
    Open,
    Show(ViewerShowFailure),
}

/// Why nothing, or not the right thing, is on the canvas.
#[derive(Debug, Clone, PartialEq)]
struct Failure {
    reason: FailureReason,
    detail: Option<String>,
}

impl Failure {
    const fn show(reason: ViewerShowFailure, detail: Option<String>) -> Self {
        Self {
            reason: FailureReason::Show(reason),
            detail,
        }
    }

    fn text(&self) -> String {
        match self.reason {
            FailureReason::Open => t!("Couldn't open this artifact."),
            FailureReason::Show(ViewerShowFailure::NotFound) => {
                t!("This version's files are gone.")
            }
            FailureReason::Show(ViewerShowFailure::BadManifest) => {
                t!("This canvas has a canvas.json the view cannot read.")
            }
            FailureReason::Show(ViewerShowFailure::NoToken) => {
                t!("The view lost its link to this artifact.")
            }
            FailureReason::Show(ViewerShowFailure::LoadFailed) => {
                t!("Couldn't load this artifact.")
            }
        }
    }
}

/// The last pick, until it is known whether its click was half of a double click.
#[derive(Default)]
struct Picks {
    /// Its id, its board, and its element once the core found it.
    last: RefCell<Option<(Number, Number, Option<String>)>>,
    /// Was withdrawn before its element was found.
    withdrawn: Cell<Option<Number>>,
}

/// The states an event of the viewer changes.
#[derive(Clone, Copy)]
struct FrameState {
    failure: Signal<Option<Failure>>,
    live_board: Signal<Option<Number>>,
    /// Counts the versions that were drawn, each of which needs its marks.
    drawn: Signal<u32>,
}

/// Listens to one load of the page, until it is gone.
struct Hearing {
    viewer: Rc<Viewer>,
    guest: Rc<dyn Guest>,
    state: FrameState,
    /// This load is still the one that counts.
    life: Life,
    picks: Picks,
}

impl Hearing {
    fn pick(
        self: &Rc<Self>,
        message: PickElement,
        found: impl FnOnce(&Self, Option<ArtifactPickedElement>) + 'static,
    ) {
        let asked = self.viewer.app.ask(message);
        let this = Rc::clone(self);
        drop(self.viewer.app.start(async move {
            // The core has reported a failure. The press then picks nothing.
            if let Ok(element) = asked.await
                && !this.life.is_over()
            {
                found(&this, element);
            }
        }));
    }

    fn guest_id(&self) -> Number {
        // A page that tells of a press is attached, so it has one.
        Number::from(self.guest.id().unwrap_or_default())
    }

    fn picked(
        &self,
        id: Number,
        board: Number,
        board_title: String,
        element: Option<ArtifactPickedElement>,
    ) {
        if self.picks.withdrawn.get() == Some(id) {
            self.picks.withdrawn.set(None);
            return;
        }
        let Some(element) = element else {
            self.viewer.say(ViewerSays::PickMissed);
            return;
        };
        if let Some((last, _, selector)) = &mut *self.picks.last.borrow_mut()
            && *last == id
        {
            *selector = Some(element.selector.clone());
        }
        self.viewer.say(ViewerSays::Picked {
            board,
            board_title,
            element,
        });
    }

    fn withdraw(&self, id: Number) {
        let Some((last, board, selector)) = self.picks.last.take() else {
            return;
        };
        if last != id {
            return;
        }
        match selector {
            None => self.picks.withdrawn.set(Some(id)),
            Some(selector) => self
                .viewer
                .say(ViewerSays::PickWithdrawn { board, selector }),
        }
    }

    fn handle(self: &Rc<Self>, event: ViewerEvent) {
        let FrameState {
            mut failure,
            mut live_board,
            mut drawn,
        } = self.state;
        let viewer = &self.viewer;
        match event {
            ViewerEvent::Failed { reason, detail, .. } => {
                failure.set(Some(Failure::show(reason, detail)));
                report_viewer_failure(&viewer.app, reason);
            }
            ViewerEvent::Loaded { .. } => {
                failure.set(None);
                live_board.set(None);
                drawn += 1;
            }
            ViewerEvent::Live { board } => {
                live_board.set(board);
                viewer.say(ViewerSays::Live(board));
            }
            ViewerEvent::BoardMenu { board, mark, x, y } => {
                let corner = self.guest.corner();
                viewer.say(ViewerSays::BoardMenu {
                    board,
                    mark,
                    x: corner.0 + x.get(),
                    y: corner.1 + y.get(),
                });
            }
            ViewerEvent::Box {
                board,
                board_title,
                rect,
                frame_url,
            } => {
                let message = PickElement {
                    web_contents_id: self.guest_id(),
                    frame_url,
                    x: rect.x,
                    y: rect.y,
                    width: Some(rect.width),
                    height: Some(rect.height),
                };
                self.pick(message, move |this, element| {
                    let element = element.unwrap_or_else(|| ArtifactPickedElement {
                        selector: String::new(),
                        text: String::new(),
                        rect,
                    });
                    this.viewer.say(ViewerSays::Boxed {
                        board,
                        board_title,
                        element,
                    });
                });
            }
            ViewerEvent::Pick {
                pick_id,
                board,
                board_title,
                x,
                y,
                frame_url,
            } => {
                self.picks.last.replace(Some((pick_id, board, None)));
                let message = PickElement {
                    web_contents_id: self.guest_id(),
                    frame_url,
                    x,
                    y,
                    width: None,
                    height: None,
                };
                self.pick(message, move |this, element| {
                    this.picked(pick_id, board, board_title, element);
                });
            }
            ViewerEvent::PickWithdrawn { pick_id } => self.withdraw(pick_id),
            ViewerEvent::Stroke {
                board,
                board_title,
                points,
                board_width,
                board_height,
            } => viewer.say(ViewerSays::Stroke {
                board,
                board_title,
                points,
                board_size: ArtifactBoardSize {
                    width: board_width,
                    height: board_height,
                },
            }),
            ViewerEvent::View(place) => {
                viewer.keep_view(place);
                drop(viewer.app.start(Rc::clone(viewer).refresh_places()));
            }
            ViewerEvent::ToggleView => viewer.say(ViewerSays::ToggleView),
            ViewerEvent::Back => viewer.say(ViewerSays::Back),
            ViewerEvent::Send => viewer.say(ViewerSays::Send),
            ViewerEvent::ViewClick => viewer.say(ViewerSays::ViewClick),
            ViewerEvent::ViewKey { key } => viewer.say(ViewerSays::ViewKey(key)),
            ViewerEvent::BoardMenuDismiss => viewer.say(ViewerSays::BoardMenuDismissed),
            ViewerEvent::CopyBoard { board } => viewer.say(ViewerSays::CopyBoard(board)),
            ViewerEvent::Tool { tool } => viewer.say(ViewerSays::ToolKey(tool)),
            ViewerEvent::ZoomKey { zoom } => viewer.say(ViewerSays::ZoomKey(zoom)),
            ViewerEvent::Escape { from_board } => viewer.say(ViewerSays::Escape {
                from_board: from_board.is_some(),
            }),
            ViewerEvent::Moving => viewer.say(ViewerSays::Moving),
            ViewerEvent::Mark { number } => viewer.say(ViewerSays::Mark(number)),
            ViewerEvent::PickMissed => viewer.say(ViewerSays::PickMissed),
        }
    }

    async fn listen(self: Rc<Self>) {
        let load = self.viewer.loads.get();
        let is_over = || self.life.is_over() || self.viewer.loads.get() != load;
        let mut failed_polls = 0;
        while !self.life.is_over() {
            let events = match command::<Vec<Value>>(&*self.guest, "next", &[]).await {
                Ok(events) => events.unwrap_or_default(),
                Err(error) => {
                    if self.life.is_over() {
                        return;
                    }
                    let presence = viewer_presence(&*self.guest).await;
                    if is_over() || presence != Some(Presence::Present) {
                        return;
                    }
                    failed_polls += 1;
                    if failed_polls < MAX_FAILED_POLLS {
                        continue;
                    }
                    let ids = &self.viewer.app.ids;
                    ids.report_failure("artifacts", "viewer_events_lost", &error);
                    return;
                }
            };
            if is_over() {
                return;
            }
            failed_polls = 0;
            for event in events {
                match event_of(event) {
                    Ok(Some(event)) => self.handle(event),
                    Ok(None) => {}
                    // One event that failed must not cost the ones after it.
                    Err(error) => {
                        let error = CaughtError {
                            name: Some("TypeError".to_owned()),
                            message: error.to_string(),
                            ..CaughtError::default()
                        };
                        let ids = &self.viewer.app.ids;
                        ids.report_failure("artifacts", "viewer_event", &error);
                    }
                }
            }
        }
    }
}

/// What the page tells. `None` for a kind of event that this app does not know.
fn event_of(event: Value) -> Result<Option<ViewerEvent>, serde_json::Error> {
    let Some(kind) = event["type"].as_str().map(str::to_owned) else {
        return Ok(None);
    };
    serde_json::from_value(event).map(Some).or_else(|error| {
        let unknown = format!("unknown variant `{kind}`");
        if error.to_string().starts_with(&unknown) {
            Ok(None)
        } else {
            Err(error)
        }
    })
}

/// Shows a version, and says why when it cannot.
async fn show(
    viewer: Rc<Viewer>,
    guest: Rc<dyn Guest>,
    request: ViewerShowRequest,
    life: Life,
    mut failure: Signal<Option<Failure>>,
) {
    let load = viewer.loads.get();
    let is_other_load = || life.is_over() || viewer.loads.get() != load;
    match command::<ViewerShowResult>(&*guest, "show", &[script_value(&request)]).await {
        Ok(result) => {
            if is_other_load() {
                return;
            }
            if let Some(ViewerShowResult::Failed { reason, detail, .. }) = result {
                failure.set(Some(Failure::show(reason, detail)));
                report_viewer_failure(&viewer.app, reason);
            } else {
                failure.set(None);
            }
        }
        Err(error) => {
            if life.is_over() {
                return;
            }
            let detail = describe_ipc_error(&error, None);
            failure.set(Some(Failure::show(
                ViewerShowFailure::LoadFailed,
                Some(detail),
            )));
            let presence = viewer_presence(&*guest).await;
            if is_other_load() {
                return;
            }
            let operation = match presence {
                Some(Presence::Missing) => "viewer_script_missing",
                Some(Presence::Present) => "viewer_show",
                _ => return,
            };
            viewer
                .app
                .ids
                .report_failure("artifacts", operation, &error);
        }
    }
}

fn labels() -> ViewerLabels {
    ViewerLabels {
        play: Some(t!("Play")),
        fit: Some(t!("Fit", context: "button that zooms to one board")),
        original: Some(t!("Original")),
        copy: Some(t!("Copy")),
        wireframe: Some(t!("Wireframe")),
        open: Some(t!("Open", context: "design decision not yet settled")),
        resolved: Some(t!("Resolved", context: "design decision settled")),
        play_tip: Some(t!("Click and type in this board")),
        leave_tip: Some(t!("Leave this board")),
        fit_tip: Some(t!("Zoom to this board")),
    }
}

/// The marks on the canvas. The original tells the page of them whenever it has put them together again, also when
/// they came out the same, and then asks where they are. So two of these are equal only when they are one.
#[derive(Clone, Default)]
pub struct ShownMarks(Rc<Vec<ViewerMark>>);

impl ShownMarks {
    pub fn new(marks: Vec<ViewerMark>) -> Self {
        Self(Rc::new(marks))
    }
}

impl PartialEq for ShownMarks {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for ShownMarks {
    type Target = [ViewerMark];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// The page that draws an artifact, in a process of its own.
#[component]
pub fn ArtifactViewerFrame(
    project_id: String,
    task_id: String,
    artifact_id: String,
    version: ViewerVersionRef,
    revision: Option<String>,
    pdf: Option<String>,
    theme: ViewerTheme,
    theme_name: String,
    /// Draws the Original beside the version.
    beside_original: bool,
    /// The dots of the canvas say so.
    designer_working: bool,
    insets: ViewerInsets,
    /// Where the canvas opens.
    initial_view: Option<ViewerPlace>,
    live_link_url: Option<String>,
    original_saved_at: Option<String>,
    onlivelinkclosed: OnLivePageClosed,
    marks: ShownMarks,
    marking: bool,
    tool: ViewerTool,
    view_only: bool,
    /// A saved picture over the canvas, until the version it is of has loaded.
    picture: Option<String>,
    tool_keys: ViewerToolKeys,
    onsay: EventHandler<ViewerSays>,
    handle: ArtifactViewerHandle,
) -> Element {
    let app = use_artifacts_app();
    let live_board = use_signal(|| None::<Number>);
    let viewer = use_hook(|| {
        Rc::new(Viewer {
            app: app.clone(),
            guest: RefCell::default(),
            loads: Cell::default(),
            last_view: RefCell::new(initial_view.clone()),
            live_board,
            life: Life::default(),
            onsay,
        })
    });
    use_hook(|| handle.0.replace(Some(Rc::clone(&viewer))));
    use_drop({
        let viewer = Rc::clone(&viewer);
        move || {
            drop(viewer.life.clone().end_on_drop());
            let mut held = handle.0.borrow_mut();
            // The frame of another artifact may have taken its place already.
            if held.as_ref().is_some_and(|held| Rc::ptr_eq(held, &viewer)) {
                held.take();
            }
        }
    });
    // Where a page that has just loaded opens.
    let pending_view = use_hook(|| Rc::new(RefCell::new(initial_view)));
    let mut viewer_url = use_signal(|| None::<String>);
    let mut failure = use_signal(|| None::<Failure>);
    // Counts the loads of the page. Each needs everything again.
    let mut ready = use_signal(|| 0_u32);
    let drawn = use_signal(|| 0_u32);
    let shown_theme = use_hook(|| Rc::new(Cell::new(theme)));
    shown_theme.set(theme);
    // A new Original is not drawn while the person is on a live board.
    let drawn_original = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    if live_board().is_none() {
        drawn_original.replace(original_saved_at);
    }
    let asked = (project_id.clone(), task_id.clone(), artifact_id, language());
    use_effect_on(asked, {
        let app = app.clone();
        move |(project_id, task_id, artifact_id, _)| {
            let life = Life::default();
            let asked = app.ask(ArtifactUrls {
                task_id: task_id.clone(),
                artifact_id: artifact_id.clone(),
                project_id: project_id.clone(),
            });
            let cancelled = life.clone();
            drop(app.start(async move {
                let answer = asked.await;
                if cancelled.is_over() {
                    return;
                }
                let url =
                    answer.and_then(|urls| Url::parse(&urls.viewer_url).map_err(|_| invalid_url()));
                let detail = match url {
                    Ok(mut url) => {
                        set_parameter(&mut url, "theme", shown_theme.get().as_str());
                        let colors = theme_colors();
                        set_parameter(&mut url, "background", &colors.background);
                        set_parameter(&mut url, "dot", &colors.dot);
                        set_parameter(&mut url, "muted", &colors.muted.unwrap_or_default());
                        set_parameter(&mut url, "border", &colors.border.unwrap_or_default());
                        set_parameter(&mut url, "accent", &colors.accent.unwrap_or_default());
                        viewer_url.set(Some(url.into()));
                        return;
                    }
                    Err(error) => describe_ipc_error(&error, None),
                };
                failure.set(Some(Failure {
                    reason: FailureReason::Open,
                    detail: Some(detail),
                }));
            }));
            life.end_on_drop()
        }
    });
    let kept_insets = use_hook(|| Rc::new(RefCell::new(insets)));
    use_effect_on(insets, {
        let (viewer, kept_insets) = (Rc::clone(&viewer), Rc::clone(&kept_insets));
        move |insets| {
            if *kept_insets.borrow() != *insets {
                kept_insets.replace(*insets);
                viewer.tell("setInsets", &[script_value(insets)]);
            }
        }
    });
    let load = ready();
    let request = (
        load,
        version.clone(),
        revision,
        pdf,
        language(),
        drawn_original.borrow().clone(),
        beside_original,
    );
    use_effect_on(request, {
        let (viewer, pending_view) = (Rc::clone(&viewer), Rc::clone(&pending_view));
        move |(load, version, revision, pdf, _, _, beside_original)| {
            let guest = viewer.guest().filter(|_| *load != 0)?;
            let life = Life::default();
            let some = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
            let request = ViewerShowRequest {
                version: version.clone(),
                kind: None,
                view: pending_view.take(),
                labels: Some(labels()),
                pdf: some(pdf),
                revision: some(revision),
                beside: beside_original.then_some(ViewerVersionRefOriginal::Original),
                insets: Some(*kept_insets.borrow()),
                reduce_motion: Some(motion_reduced()),
            };
            let shown = show(Rc::clone(&viewer), guest, request, life.clone(), failure);
            drop(viewer.app.start(shown));
            Some(life.end_on_drop())
        }
    });
    use_effect_on((load, theme, theme_name), {
        let viewer = Rc::clone(&viewer);
        move |(load, theme, _)| {
            let theme = *theme;
            (*load != 0).then(|| {
                // The page's colors change with the next frame.
                Frame::new(move || {
                    viewer.tell(
                        "setTheme",
                        &[script_value(&theme), script_value(&theme_colors())],
                    );
                })
            })
        }
    });
    use_effect_on((load, drawn(), marks), {
        let viewer = Rc::clone(&viewer);
        move |(load, _, marks)| {
            let Some(guest) = viewer.guest().filter(|_| *load != 0) else {
                return;
            };
            let told = command::<Value>(&*guest, "setMarks", &[script_value(marks.0.as_ref())]);
            let app = viewer.app.clone();
            drop(app.start(async move {
                if told.await.is_ok() {
                    viewer.refresh_places().await;
                }
            }));
        }
    });
    use_told(&viewer, load, "setMarking", script_value(&marking));
    use_told(&viewer, load, "setTool", script_value(&tool));
    use_told(&viewer, load, "setToolKeys", script_value(&tool_keys));
    use_told(&viewer, load, "setViewOnly", script_value(&view_only));
    // Also when Animations is turned on or off, which the page cannot see for itself.
    let animations_enabled =
        use_store(app.configs.store(), |state| state.config.animations_enabled);
    use_effect_on(load, {
        let viewer = Rc::clone(&viewer);
        move |load| {
            let guest = viewer.guest().filter(|_| *load != 0);
            if guest.is_some_and(|guest| guest.is_own_window()) {
                viewer.tell("setDesignerEdge", &["true".to_owned()]);
                viewer.say(ViewerSays::DrawsEdge);
            }
        }
    });
    use_effect_on((load, designer_working, animations_enabled), {
        let viewer = Rc::clone(&viewer);
        move |(load, designer_working, _)| {
            if *load != 0 {
                let given = [
                    script_value(designer_working),
                    script_value(&motion_reduced()),
                ];
                viewer.tell("setDesignerWorking", &given);
            }
        }
    });
    let pictured_version = use_hook(|| Rc::new(RefCell::new(None::<ViewerVersionRef>)));
    use_effect_on((load, picture, version.clone()), {
        let viewer = Rc::clone(&viewer);
        move |(load, picture, version)| {
            if *load == 0 {
                return;
            }
            let pictured = pictured_version.replace(picture.as_ref().map(|_| version.clone()));
            // The picture goes by itself when another version is drawn, so only the one under it takes it away.
            if picture.is_some() || pictured.as_ref() == Some(version) {
                viewer.tell("showPicture", &[script_value(picture)]);
            }
        }
    });
    use_effect_on(load, {
        let viewer = Rc::clone(&viewer);
        move |load| {
            let guest = viewer.guest().filter(|_| *load != 0)?;
            let life = Life::default();
            let hearing = Rc::new(Hearing {
                viewer: Rc::clone(&viewer),
                guest,
                state: FrameState {
                    failure,
                    live_board,
                    drawn,
                },
                life: life.clone(),
                picks: Picks::default(),
            });
            drop(viewer.app.start(hearing.listen()));
            Some(life.end_on_drop())
        }
    });
    let onguest = use_callback({
        let viewer = Rc::clone(&viewer);
        move |guest: Rc<dyn Guest>| {
            viewer.guest.replace(Some(guest));
        }
    });
    let onevent = use_callback({
        let (viewer, pending_view) = (Rc::clone(&viewer), Rc::clone(&pending_view));
        move |event: GuestEvent| match event {
            GuestEvent::DomReady => {
                pending_view.replace(viewer.last_view.borrow().clone());
                viewer.loads.set(viewer.loads.get() + 1);
                ready += 1;
            }
            GuestEvent::LoadFailed {
                code,
                is_main_frame: Some(true),
            } if code != Some(ERR_ABORTED) => {
                failure.set(Some(Failure::show(ViewerShowFailure::LoadFailed, None)));
                let error = CaughtError {
                    name: Some("Error".to_owned()),
                    message: "The artifact viewer page did not load".to_owned(),
                    ..CaughtError::default()
                };
                let facts =
                    IndexMap::from([("error_code".to_owned(), code.unwrap_or_default().into())]);
                let contexts = HandledErrorContexts::from([("viewer_page".to_owned(), facts)]);
                let ids = &viewer.app.ids;
                ids.report_failure_with("artifacts", "viewer_page_load", &error, contexts);
            }
            _ => {}
        }
    });
    let onleave = {
        let viewer = Rc::clone(&viewer);
        move |_: bool| {
            // A page that says it is closed twice has nothing left to leave.
            viewer.leave_live();
        }
    };
    let drawn_page = viewer_url().map(|src| {
        app.elsewhere.guest_page(GuestPage {
            src,
            partition: ARTIFACT_VIEWER_PARTITION.to_owned(),
            plugins: true,
            popups: false,
            shows_edge: false,
            test_id: "artifact-viewer-webview",
            onguest,
            onevent,
        })
    });
    let is_original = matches!(version, ViewerVersionRef::Original(_));
    let live_link = live_link_url
        .filter(|url| !url.is_empty())
        .filter(|_| is_original && live_board().is_some());
    rsx! {
        div { class: "relative flex-1 min-h-0", "data-testid": "artifact-viewer-frame",
            {drawn_page}
            if let Some(url) = live_link {
                LiveLinkPage {
                    project_id,
                    task_id,
                    url,
                    leave_tip: t!("Back to the saved copy"),
                    onleave,
                    onclosed: onlivelinkclosed,
                    designer_sign: Some(designer_working),
                }
            }
            if let Some(failure) = failure() {
                div {
                    class: "absolute inset-x-3 top-14 flex items-start gap-2 rounded-lg border border-edge bg-surface-raised px-4 py-2 text-xs shadow-lg",
                    role: "alert",
                    "data-testid": "artifact-viewer-failure",
                    Icon { icon: CIRCLE_ALERT, size: 14.0, class: "mt-px flex-shrink-0 text-danger" }
                    span { class: "min-w-0",
                        span { class: "text-fg", {failure.text()} }
                        if let Some(detail) = failure.detail.filter(|detail| !detail.is_empty()) {
                            span { class: "ml-2 select-text text-fg-muted", {detail} }
                        }
                    }
                }
            }
        }
    }
}

/// Tells every load of the page one thing, and again when it changes.
fn use_told(viewer: &Rc<Viewer>, load: u32, name: &'static str, given: String) {
    let viewer = Rc::clone(viewer);
    use_effect_on((load, given), move |(load, given)| {
        if *load != 0 {
            viewer.tell(name, std::slice::from_ref(given));
        }
    });
}
