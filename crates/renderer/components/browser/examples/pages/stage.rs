//! What `scripts/port-walk.ts` plays on, made of the port's pane: the stage of `../original/main.tsx`.
//!
//! The page inside the pane is made up, as there. It writes down what it is told to do, and `guest` in a walk's state
//! says what it does by itself.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::pending;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use js_sys::{Date, Object, Promise, Reflect};
use kangentic_artifact_viewer::bridge::messages::{Call, Push, browser, config, own};
use kangentic_core_link::{Failure, Request};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_browser::app::{BrowserApp, BrowserParts, use_browser_app_provider};
use kangentic_ui_browser::browser_pane::BrowserPane;
use kangentic_ui_browser::capture_composite::PageCanvas;
use kangentic_ui_browser::pane_keyboard::{PaneGuard, PaneKeyboard};
use kangentic_ui_browser::webview_types::{
    GuestImage, PanePlace, Webview, WebviewEvent, WebviewSetup, Webviews, WheelInput,
};
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_common::page;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::use_agent_drive_veil::AgentDriveVeilPage;
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_kit::link::{self, Core, CoreLink, Following, RawUpdate, use_core_provider};
use kangentic_ui_pop_out::app::{Pushes, use_pop_out_app_provider};
use kangentic_ui_stores::config::{ConfigWindow, Configs};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores_board::screen::{SESSIONS, Screens, show_store};
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{Shared, Store, Subscription};
use kangentic_ui_utils_board::agent_input_focus_guard::{AgentInputFocusGuard, PendingChecks};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::Element as PageElement;

use crate::outside::Example;
use crate::quiet_app::quiet_app;

/// The time in both pages.
const NOW: &str = "2026-11-02T09:05:00.000Z";
const PIXEL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const NOT_READY: &str = "The WebView must be attached to the DOM and the dom-ready event emitted before this method can be called.";

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Given {
    /// Comes this many milliseconds after it was asked for.
    after: Option<i32>,
    #[serde(flatten)]
    says: Says,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
enum Says {
    Ok { ok: Value },
    Error { error: String },
}

type Answers = HashMap<String, Given>;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    #[serde(default)]
    props: Value,
    width: Option<f64>,
    #[serde(default)]
    state: Value,
    #[serde(default)]
    answers: Answers,
}

/// The made-up page.
#[derive(Default)]
struct Guest {
    is_ready: Cell<bool>,
    is_gone: Cell<bool>,
    id: Cell<Option<i64>>,
    url: RefCell<String>,
    back: Cell<bool>,
    forward: Cell<bool>,
    no_pixels: Cell<u32>,
    picks: RefCell<VecDeque<Value>>,
    pick_error: RefCell<Option<String>>,
    on_page: RefCell<Value>,
}

type Hear = Rc<dyn Fn(&WebviewEvent)>;
type Listener = Rc<dyn Fn(Value)>;
type Listeners = Rc<RefCell<Vec<(u64, &'static str, Listener)>>>;

/// What is around the pane: the window, the main process and the page inside it.
struct Stage {
    screens: Screens,
    heard: RefCell<Vec<Value>>,
    answers: RefCell<Answers>,
    /// By the channel.
    listeners: Listeners,
    guest: Guest,
    hears: Rc<RefCell<Vec<(u64, Hear)>>>,
    last_id: Cell<u32>,
    last_listener: Cell<u64>,
    /// Error reporting takes each kind of failure once.
    reported: RefCell<HashSet<(&'static str, &'static str)>>,
    toasts: RefCell<Option<Toasts>>,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    stage: Rc<Stage>,
    app: BrowserApp,
    configs: Configs,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
/// The properties of the pane, with what the walk changed since.
static PROPS: GlobalSignal<Value> = Signal::global(|| Value::Null);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);

/// A property of the original. `None` when the walk leaves it out.
fn given<T: DeserializeOwned>(from: &Value, name: &str) -> Option<T> {
    let value = from.get(name)?;
    let read = serde_json::from_value(value.clone());
    read.inspect_err(|error| tracing::error!(%error, name, "a value of a walk could not be read"))
        .ok()
}

fn caught(message: &str) -> CaughtError {
    CaughtError {
        name: Some("Error".to_owned()),
        message: message.to_owned(),
        ..CaughtError::default()
    }
}

/// In the next turn, as a promise answers. What a script starts goes on before its answer is there.
fn settled<T: 'static>(answer: Result<T, CaughtError>) -> Answer<T> {
    Box::pin(async move {
        let _ = JsFuture::from(Promise::resolve(&JsValue::UNDEFINED)).await;
        answer
    })
}

fn failed<T: 'static>(message: &str) -> Answer<T> {
    settled(Err(caught(message)))
}

/// By the page's own timer, which `port-walk.ts` runs.
async fn after(milliseconds: i32) {
    let waited = Promise::new(&mut |resolve, _| {
        if let Some(window) = page::window() {
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(waited).await;
}

impl Stage {
    fn tell_guest(&self, name: &str, given: Value) {
        self.heard
            .borrow_mut()
            .push(json!([format!("guest.{name}"), given]));
    }

    fn new_listener(&self) -> u64 {
        self.last_listener.set(self.last_listener.get() + 1);
        self.last_listener.get()
    }

    /// Whether the page is there. The original's methods throw when it is not.
    fn answers_calls(&self) -> bool {
        self.guest.is_ready.get() && !self.guest.is_gone.get()
    }

    /// A call without an answer.
    fn told(&self, name: &str, given: Value) {
        if self.answers_calls() {
            self.tell_guest(name, given);
        }
    }

    /// `guest` of a walk's state.
    fn move_guest(&self, state: &Value) {
        let guest = &self.guest;
        if let Some(id) = given(state, "id") {
            guest.id.set(Some(id));
        }
        if let Some(url) = given(state, "url") {
            guest.url.replace(url);
        }
        if let Some(back) = given(state, "back") {
            guest.back.set(back);
        }
        if let Some(forward) = given(state, "forward") {
            guest.forward.set(forward);
        }
        if let Some(no_pixels) = given(state, "noPixels") {
            guest.no_pixels.set(no_pixels);
        }
        if let Some(picks) = given(state, "picks") {
            guest.picks.replace(picks);
        }
        if let Some(pick_error) = given(state, "pickError") {
            guest.pick_error.replace(pick_error);
        }
        if let Some(on_page) = given(state, "onPage") {
            guest.on_page.replace(on_page);
        }
        let event = match given::<String>(state, "event").as_deref() {
            Some("dom-ready") => {
                guest.is_ready.set(true);
                WebviewEvent::DomReady
            }
            Some("did-navigate") => WebviewEvent::DidNavigate,
            Some("did-navigate-in-page") => WebviewEvent::DidNavigateInPage,
            Some("did-stop-loading") => WebviewEvent::DidStopLoading,
            Some("render-process-gone") => WebviewEvent::RenderProcessGone {
                reason: given(state, "reason"),
            },
            Some("close") => WebviewEvent::Close,
            Some("destroyed") => {
                guest.is_gone.set(true);
                WebviewEvent::Destroyed
            }
            _ => return,
        };
        let hears = self.hears.borrow().clone();
        hears.into_iter().for_each(|(_, hear)| hear(&event));
    }

    /// `push` of a walk's state: main tells every window.
    fn push(&self, push: &Value) {
        let (Some(name), Some(message)) = (given::<String>(push, "name"), push.get("given")) else {
            return;
        };
        macro_rules! channel_of {
            ($($message:ty),* $(,)?) => {
                $(if <$message as Push>::METHOD == format!("browser.{name}") {
                    Some(<$message as Push>::CHANNEL)
                } else)* { None }
            };
        }
        let channel = channel_of!(
            browser::OnZoomChanged,
            browser::OnAgentInput,
            browser::OnViewportOverride,
            browser::OnUserKeyDuringDrive,
            browser::OnPaneShortcut,
        );
        let listeners = self.listeners.borrow().clone();
        for (_, hears, listener) in listeners {
            if Some(hears) == channel {
                listener(message.clone());
            }
        }
    }
}

/// The main process: it writes down what it is asked, and answers what the walk says.
struct MainProcess(Rc<Stage>);

/// The method of the original for a message's name.
fn method_of(name: &str) -> Option<&'static str> {
    macro_rules! method_of {
        ($($message:ty),* $(,)?) => {
            $(if name == <$message as Request>::NAME { Some(<$message as Call>::METHOD) } else)* { None }
        };
    }
    method_of!(
        browser::CaptureAndSend,
        browser::LoadAnnotations,
        browser::SaveAnnotations,
        browser::SaveAnnotationCapture,
        browser::DiscardAnnotations,
        browser::GetUrls,
        browser::SetTaskUrl,
        browser::ClearTaskUrl,
        browser::EnsureJar,
        browser::RegisterPane,
        browser::UnregisterPane,
        browser::ClosePaneByUser,
        browser::SetPaneVisibility,
        browser::SetPaneWidgetSize,
        browser::GetViewportOverride,
        browser::ClearViewportOverride,
        browser::CloseOffscreenSurface,
        config::GetProjectOverrides,
        config::SetProjectOverrides,
        own::AgentInputArmed,
    )
}

impl CoreLink for MainProcess {
    fn request(&self, name: &'static str, params: Value) -> link::Answer {
        let method = method_of(name).unwrap_or(name);
        let given: Vec<Value> = match params {
            Value::Object(members) => members.into_iter().map(|(_, value)| value).collect(),
            _ => Vec::new(),
        };
        self.0.heard.borrow_mut().push(json!([method, given]));
        let answer = self.0.answers.borrow().get(method).cloned();
        let Some(answer) = answer else {
            return Box::pin(pending());
        };
        Box::pin(async move {
            if let Some(milliseconds) = answer.after {
                after(milliseconds).await;
            }
            match answer.says {
                Says::Ok { ok } => Ok(ok),
                Says::Error { error } => Err(Failure::new("Error", error)),
            }
        })
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

impl Pushes for Stage {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let (id, listeners) = (self.new_listener(), Rc::clone(&self.listeners));
        listeners.borrow_mut().push((id, channel, listener.into()));
        Subscription::new(move || listeners.borrow_mut().retain(|(known, ..)| *known != id))
    }
}

/// The page of the pane that shows.
struct Page(Rc<Stage>);

impl Webviews for Page {
    fn open(&self, _: WebviewSetup) -> Rc<dyn Webview> {
        Rc::new(Self(Rc::clone(&self.0)))
    }
}

impl Webview for Page {
    fn load_url(&self, url: &str) -> Answer<()> {
        let stage = &self.0;
        if !stage.answers_calls() {
            return failed(NOT_READY);
        }
        stage.tell_guest("loadURL", json!([url]));
        let answer = stage.answers.borrow().get("guest.loadURL").cloned();
        match answer.map(|answer| answer.says) {
            Some(Says::Error { error }) => failed(&error),
            _ => settled(Ok(())),
        }
    }

    fn reload(&self) {
        self.0.told("reload", json!([]));
    }

    fn go_back(&self) {
        self.0.told("goBack", json!([]));
    }

    fn go_forward(&self) {
        self.0.told("goForward", json!([]));
    }

    fn can_go_back(&self) -> bool {
        self.0.answers_calls() && self.0.guest.back.get()
    }

    fn can_go_forward(&self) -> bool {
        self.0.answers_calls() && self.0.guest.forward.get()
    }

    fn url(&self) -> Option<String> {
        self.0
            .answers_calls()
            .then(|| self.0.guest.url.borrow().clone())
    }

    fn web_contents_id(&self) -> Option<i64> {
        let id = self.0.guest.id.get().unwrap_or(7);
        self.0.answers_calls().then_some(id)
    }

    fn capture_page(&self) -> Answer<GuestImage> {
        if !self.0.answers_calls() {
            return failed(NOT_READY);
        }
        self.0.tell_guest("capturePage", json!([]));
        let no_pixels = &self.0.guest.no_pixels;
        let image = |data_url: &str, side| GuestImage {
            data_url: data_url.to_owned(),
            width: side,
            height: side,
        };
        let image = if no_pixels.get() > 0 {
            no_pixels.set(no_pixels.get() - 1);
            image("data:image/png;base64,", 0.0)
        } else {
            image(PIXEL, 1.0)
        };
        settled(Ok(image))
    }

    /// None, so that the port draws no element that the original has not.
    fn still_picture(&self) -> Answer<Option<String>> {
        settled(Ok(None))
    }

    fn run_script(&self, script: &str) -> Answer<Value> {
        if !self.0.answers_calls() {
            return failed(NOT_READY);
        }
        let last = script.trim().rsplit('\n').next().unwrap_or_default().trim();
        let (_, rest) = script
            .split_once("var el = elementAtPoint(")
            .unwrap_or_default();
        let point = rest.split_once(')').map(|(point, _)| point);
        self.0
            .tell_guest("run", json!([last, point, script.encode_utf16().count()]));
        let guest = &self.0.guest;
        let answer = if script.contains("captureFingerprint(el) : null") {
            if let Some(error) = &*guest.pick_error.borrow() {
                return failed(error);
            }
            guest.picks.borrow_mut().pop_front().unwrap_or_default()
        } else if script.contains(".nextBadgeClick()") {
            return Box::pin(pending());
        } else if script.contains(".render(") {
            let items = match &*guest.on_page.borrow() {
                Value::Null => json!({}),
                items => items.clone(),
            };
            json!({
                "scrollX": 0, "scrollY": 0, "width": 800, "height": 600, "url": &*guest.url.borrow(), "items": items,
            })
        } else if script.contains(".scroll()") {
            json!({ "x": 0, "y": 0 })
        } else if script.contains("window.getSelection()")
            && let Some(selected) = self.0.answers.borrow().get("guest.selection").cloned()
        {
            return Box::pin(async move {
                if let Some(milliseconds) = selected.after {
                    after(milliseconds).await;
                }
                settled(match selected.says {
                    Says::Ok { ok } => Ok(ok),
                    Says::Error { error } => Err(caught(&error)),
                })
                .await
            });
        } else {
            json!("")
        };
        settled(Ok(answer))
    }

    fn send_wheel(&self, input: WheelInput) {
        let given = json!([
            Number::from(input.x),
            Number::from(input.y),
            Number::from(input.delta_x),
            Number::from(input.delta_y),
            input.shift,
        ]);
        self.0.told("wheel", given);
    }

    fn set_zoom_factor(&self, factor: f64) -> bool {
        if self.web_contents_id().is_none() {
            return false;
        }
        self.0.told("setZoomFactor", json!([Number::from(factor)]));
        true
    }

    fn hear(&self, listener: Hear) -> Subscription {
        let (id, hears) = (self.0.new_listener(), Rc::clone(&self.0.hears));
        hears.borrow_mut().push((id, listener));
        Subscription::new(move || hears.borrow_mut().retain(|(known, _)| *known != id))
    }

    fn place(&self, _: &PanePlace) {}

    fn close(&self) {}
}

/// Nobody dictates here. The guard is `ui-utils-board`'s, which has its own tests.
struct NoKeyboard;

impl PaneKeyboard for NoKeyboard {
    fn move_dictation_to(&self, _: PageElement) {}

    fn detach_dictation_from(&self, _: PageElement) -> bool {
        false
    }

    fn focus_is_in_typing_surface(&self) -> bool {
        false
    }

    fn guard(&self) -> Rc<dyn PaneGuard> {
        Rc::new(NoGuard(AgentInputFocusGuard::default()))
    }
}

/// Only the guard makes [`PendingChecks`], and it asks for an element type. There is never one of these.
#[derive(Clone, PartialEq)]
enum NoElement {}

macro_rules! never {
    ($(fn $name:ident($($argument:ty),*) $(-> $answer:ty)?;)*) => {
        $(fn $name(&self, $(_: $argument),*) $(-> $answer)? { match *self {} })*
    };
}

impl kangentic_ui_utils_board::page::Element for NoElement {
    never! {
        fn tag_name() -> String;
        fn is_html() -> bool;
        fn is_connected() -> bool;
        fn rect() -> kangentic_ui_utils_board::page::Rect;
        fn client_width() -> f64;
        fn offset_width() -> f64;
        fn parent() -> Option<Self>;
        fn has_class(&str) -> bool;
        fn matches(&str) -> bool;
        fn closest(&str) -> Option<Self>;
        fn contains(&Self) -> bool;
        fn query(&str) -> Option<Self>;
        fn count(&str) -> usize;
        fn focus();
        fn input_type() -> String;
        fn is_disabled() -> bool;
        fn is_read_only() -> bool;
        fn is_content_editable() -> bool;
        fn value() -> String;
        fn set_value(&str);
        fn selection() -> Option<(usize, usize)>;
        fn set_cursor(usize);
        fn dispatch_input();
        fn dispatch_enter();
    }
}

struct NoGuard(AgentInputFocusGuard<NoElement>);

impl PaneGuard for NoGuard {
    fn agent_input_started(&self, _: Option<PageElement>, _: Option<String>) {}

    fn agent_input_ended(&self) -> PendingChecks {
        self.0.agent_input_ended()
    }

    fn check(&self, _: PendingChecks, _: Option<PageElement>) {}

    fn finish(&self, _: PendingChecks, _: Option<PageElement>) {}

    fn user_key_during_drive(&self, _: &[Session], _: &str) -> Option<String> {
        None
    }

    fn user_gesture(&self, _: bool, _: Option<PageElement>) {}
}

impl Window for Stage {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn now(&self) -> i64 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "milliseconds since 1970 fit"
        )]
        let now = Date::parse(NOW) as i64;
        now
    }

    fn current_project(&self) -> Option<OpenProject> {
        None
    }

    fn add_toast(&self, toast: Toast) {
        if let Some(toasts) = &*self.toasts.borrow() {
            let reported = toast.reported.unwrap_or_default();
            toasts.add_toast(NewToast {
                reported,
                ..NewToast::timed(toast.variant, toast.title, toast.message)
            });
        }
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        if self.reported.borrow_mut().insert((area, operation)) {
            self.heard
                .borrow_mut()
                .push(json!(["report", [area, operation]]));
        }
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        let fields = ipc_error::ipc_failure_toast_fields_or(error, reason_fallback, None);
        FailureText {
            message: fields.message,
            reported: fields.reported,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }
}

impl IdWindow for Stage {
    fn new_id(&self) -> String {
        self.last_id.set(self.last_id.get() + 1);
        format!("id-{}", self.last_id.get())
    }
}

/// Functions of the settings, which no pane saves through this store.
macro_rules! unused {
    ($(fn $name:ident($($argument:ty),*) $(-> Answer<$answer:ty>)?;)*) => {
        $(unused!(@ $name($($argument),*) $($answer)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { failed("nothing answers here") }
    };
}

impl ConfigWindow for Stage {
    unused! {
        fn config() -> Answer<AppConfig>;
        fn global_config() -> Answer<AppConfig>;
        fn set_config(&ConfigPatch) -> Answer<ConfigSetResult>;
        fn set_config_now(&ConfigPatch);
        fn project_overrides(&str) -> Answer<Option<ConfigPatch>>;
        fn set_project_overrides(&str, &ConfigPatch) -> Answer<ConfigSetResult>;
        fn save_design_guide(&DesignGuideEdit) -> Answer<ConfigSetResult>;
        fn app_version() -> Answer<String>;
        fn detect_git(Option<bool>) -> Answer<GitDetectResult>;
        fn agents(Option<bool>) -> Answer<Vec<AgentDetectionInfo>>;
        fn leave_settings_field();
        fn remember_theme(&OrUnknown<ThemeMode>);
        fn paint_theme(&OrUnknown<ThemeMode>);
        fn turn_motion(bool);
    }
}

/// Puts what a walk says the stores hold in them, and does what it says happens. The rest stays as it is.
fn fill(stage: &Stage, app: &BrowserApp, state: &Value) {
    app.sessions.set(|sessions| {
        if let Some(rows) = given::<Vec<Session>>(state, "sessions") {
            sessions.sessions = Shared::new(rows.into_iter().map(Shared::new).collect());
        }
        if let Some(activity) = given(state, "activity") {
            sessions.session_activity = Shared::new(activity);
        }
        if let Some(links) = given::<IndexMap<String, _>>(state, "link") {
            let links = links
                .into_iter()
                .map(|(owner, link)| (owner, Shared::new(link)));
            sessions.browser_navigate_requests = Shared::new(links.collect());
        }
        if let Some(tokens) = given(state, "refreshTokens") {
            sessions.browser_url_refresh_tokens = Shared::new(tokens);
        }
    });
    if let Some(Value::Object(more)) = state.get("props") {
        let mut props = PROPS.write();
        if !props.is_object() {
            *props = json!({});
        }
        if let Some(props) = props.as_object_mut() {
            props.extend(more.clone());
        }
    }
    if let Some(session_id) = given::<String>(state, "interrupted") {
        app.drives
            .set(|drives| drives.note_user_interrupt(&session_id));
    }
    if let Some(guest) = state.get("guest") {
        stage.move_guest(guest);
    }
    if let Some(push) = state.get("push") {
        stage.push(push);
    }
}

fn new_app(stage: &Rc<Stage>) -> (BrowserApp, Configs) {
    let configs = Configs::new(Store::default(), stage.clone());
    let toasts = Toasts::new(Store::default(), stage.clone(), configs.clone());
    stage.toasts.replace(Some(toasts.clone()));
    let ids = Rc::clone(stage);
    let app = BrowserApp::new(BrowserParts {
        core: Core::new(MainProcess(Rc::clone(stage))),
        pushes: stage.clone(),
        timers: Rc::new(PageTimers::default()),
        window: stage.clone(),
        // Nothing here saves what they hold.
        sessions: quiet_app().sessions.clone(),
        drives: Store::default(),
        toasts,
        closing: Rc::default(),
        targets:
            kangentic_ui_utils_board::browser_navigation_registry::BrowserNavigationTargets::default(
            ),
        keyboard: Rc::new(NoKeyboard),
        last_focused: Rc::default(),
        write_to_session: Box::new(|_, _| {}),
        webviews: Rc::new(Page(Rc::clone(stage))),
        canvas: Rc::new(PageCanvas),
        create_id: Box::new(move || ids.new_id()),
        is_windows: true,
        is_pop_out: false,
    });
    (app, configs)
}

fn show(walk: Option<Walk>) {
    SHOWN.write().take();
    let Some(walk) = walk else {
        return;
    };
    let stage = Rc::new(Stage {
        screens: Screens::here(),
        heard: RefCell::default(),
        answers: RefCell::new(walk.answers.clone()),
        listeners: Rc::default(),
        guest: Guest::default(),
        hears: Rc::default(),
        last_id: Cell::default(),
        last_listener: Cell::default(),
        reported: RefCell::default(),
        toasts: RefCell::default(),
    });
    let storage = page::window().and_then(|window| window.local_storage().ok()?);
    if let Some(storage) = storage {
        let _ = storage.clear();
        if let Some((key, corner)) = given::<(String, String)>(&walk.state, "corner") {
            let _ = storage.set_item(&key, &corner);
        }
    }
    let (app, configs) = new_app(&stage);
    fill(&stage, &app, &walk.state);
    *PROPS.write() = walk.props.clone();
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown {
        walk,
        stage,
        app,
        configs,
        turn,
    });
}

/// The walk that shows.
fn shown() -> Option<Shown> {
    SHOWN.peek().clone()
}

fn heard() -> String {
    let Some(Shown { stage, app, .. }) = shown() else {
        return json!({ "asked": [], "toasts": [], "panes": { "open": [], "guests": {}, "links": [] } })
            .to_string();
    };
    let toasts = app.toasts.get();
    let toasts = toasts.toasts.iter();
    let toasts: Vec<Value> = toasts
        .map(|toast| json!([toast.variant, toast.title, toast.message]))
        .collect();
    let sessions = app.sessions.get();
    let links: Vec<&String> = sessions.browser_navigate_requests.keys().collect();
    let panes = json!({
        "open": *sessions.browser_open_tasks, "guests": *sessions.browser_guest_tasks, "links": links,
    });
    json!({ "asked": stage.heard.take(), "toasts": toasts, "panes": panes }).to_string()
}

/// Puts the stage where `port-walk.ts` finds it: `window.stage`.
fn offer() {
    let object = Object::new();
    let screens = Screens::here();
    let offer = |name: &str, does: Box<dyn Fn(&str)>| {
        let screens = screens.clone();
        let does = move |text: String| {
            let _screens = screens.enter();
            does(&text);
        };
        let does = Closure::<dyn FnMut(String)>::new(does).into_js_value();
        // Fails only for an object that takes no more properties.
        let _ = Reflect::set(&object, &name.into(), &does);
    };
    offer(
        "show",
        Box::new(|text| match serde_json::from_str(text) {
            Ok(walk) => show(walk),
            Err(error) => tracing::error!(%error, "a walk could not be read"),
        }),
    );
    offer(
        "set",
        Box::new(|text| {
            if let (Some(shown), Ok(state)) = (shown(), serde_json::from_str(text)) {
                fill(&shown.stage, &shown.app, &state);
            }
        }),
    );
    offer(
        "answers",
        Box::new(|text| {
            if let (Some(shown), Ok(more)) = (shown(), serde_json::from_str::<Answers>(text)) {
                shown.stage.answers.borrow_mut().extend(more);
            }
        }),
    );
    let hears = screens.clone();
    let hear = move || {
        let _screens = hears.enter();
        heard()
    };
    let hear: JsValue = Closure::<dyn FnMut() -> String>::new(hear).into_js_value();
    let _ = Reflect::set(&object, &"heard".into(), &hear);
    if let Some(window) = page::window() {
        let _ = Reflect::set(&window, &"stage".into(), &object);
    }
}

#[component]
pub fn Walks() -> Element {
    use_hook(offer);
    let shown = SHOWN();
    rsx! {
        main { "data-walk": "true",
            if let Some(shown) = shown {
                Frame { key: "{shown.turn}", shown }
            }
        }
    }
}

/// The box around the pane.
#[component]
fn Frame(shown: Shown) -> Element {
    let props = PROPS();
    let width = given::<f64>(&props, "width").or(shown.walk.width);
    let (width, height) = (
        width.unwrap_or(640.0),
        given::<f64>(&props, "height").unwrap_or(600.0),
    );
    rsx! {
        div { width: "{width}px", height: "{height}px", margin: "24px",
            OneWalk { shown }
        }
    }
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown { app, configs, .. } = shown;
    use_core_provider(|| app.core.clone());
    use_browser_app_provider(|| app.clone());
    use_pop_out_app_provider(quiet_app);
    use_outside_provider(|| Rc::new(Example::default()));
    use_context_provider(|| AgentDriveVeilPage {
        timers: Rc::clone(&app.timers),
        sessions: app.sessions.store().clone(),
        drives: app.drives.clone(),
    });
    use_context_provider(|| Shortcuts {
        config: configs.store().clone(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    use_hook(|| Rc::new(show_store(app.sessions.store(), &SESSIONS)));
    let props = PROPS();
    let project_id = match props.get("projectId") {
        None => Some("p1".to_owned()),
        Some(project_id) => project_id.as_str().map(str::to_owned),
    };
    let text =
        |name: &str, default: &str| given(&props, name).unwrap_or_else(|| default.to_owned());
    rsx! {
        BrowserPane {
            session_id: text("sessionId", "s1"),
            task_id: text("taskId", "t1"),
            cwd: text("cwd", "C:\\Users\\dev\\shop"),
            project_id,
            visibility: given(&props, "visibility").unwrap_or(BrowserPaneVisibility::Showing),
        }
    }
}
