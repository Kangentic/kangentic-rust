//! The window, the main process and the page inside the pane, for the plays of `fixtures/record/plays.ts`.
//!
//! Nothing in them moves by itself: time goes on with a step, and a question waits for one that answers it.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::future::ready;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Wake, Waker};

use dioxus::prelude::VirtualDom;
use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_core_link::Failure;
use kangentic_port_fixtures::load;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_browser::app::{BrowserApp, BrowserParts};
use kangentic_ui_browser::capture_composite::{Composite, CompositeCanvas};
use kangentic_ui_browser::inspect_script::{MARK_CAPTURE_HOLD_SCRIPT, MARK_CAPTURE_RELEASE_SCRIPT};
use kangentic_ui_browser::pane_keyboard::{PaneGuard, PaneKeyboard};
use kangentic_ui_browser::webview_types::{
    GuestImage, PanePlace, Webview, WebviewEvent, WebviewSetup, Webviews, WheelInput,
};
use kangentic_ui_kit::link::{self, Core, CoreLink, Following, RawUpdate};
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores::config::{ConfigWindow, Configs};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::SessionWindow;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{Sessions, Shared, Store, Subscription};
use kangentic_ui_utils_text::page::{TimerId, Timers};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

struct Timer {
    id: TimerId,
    at: f64,
    run: Box<dyn FnOnce()>,
}

type Outcome = Rc<RefCell<Option<Result<Value, CaughtError>>>>;
type Hear = Rc<dyn Fn(&WebviewEvent)>;

/// A scene, and everything that a pane reaches outside the page.
#[derive(Default)]
pub struct Scene {
    lines: RefCell<Vec<Value>>,
    now: Cell<f64>,
    next_id: Cell<TimerId>,
    created: Cell<u32>,
    timers: RefCell<Vec<Timer>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    questions: RefCell<Vec<(String, Outcome)>>,
    /// Error reporting takes each kind of failure once.
    reported: RefCell<HashSet<(&'static str, &'static str)>>,
    /// The scripts that never end.
    hangs: RefCell<HashSet<String>>,
    hears: Rc<RefCell<Vec<(TimerId, Hear)>>>,
    /// The component of the scene, when it has one.
    pub dom: RefCell<Option<VirtualDom>>,
}

/// The value with sorted keys, as the recorder writes it down.
fn plain(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(plain).collect(),
        Value::Object(members) => {
            let mut members: Vec<(String, Value)> = members.into_iter().collect();
            members.sort_by(|(left, _), (right, _)| left.cmp(right));
            let members = members
                .into_iter()
                .map(|(key, member)| (key, plain(member)));
            members.collect::<Map<_, _>>().into()
        }
        other => other,
    }
}

pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

struct Awake;
impl Wake for Awake {
    fn wake(self: Arc<Self>) {}
}

/// A failed question of the original is an `Error` with this message.
fn refused(message: &str) -> CaughtError {
    CaughtError {
        name: Some("Error".to_owned()),
        message: message.to_owned(),
        ..CaughtError::default()
    }
}

impl Scene {
    pub fn note(&self, line: Value) {
        self.lines.borrow_mut().push(plain(line));
    }

    fn id(&self) -> TimerId {
        self.next_id.set(self.next_id.get() + 1);
        self.next_id.get()
    }

    /// Asks, and waits until a step answers.
    pub fn call(&self, name: &str, arguments: Vec<Value>) -> Answer<Value> {
        let mut line = vec![json!("call"), json!(name)];
        line.extend(arguments);
        self.note(line.into());
        let outcome = Outcome::default();
        let question = (name.to_owned(), Rc::clone(&outcome));
        self.questions.borrow_mut().push(question);
        let answer = std::future::poll_fn(move |_| match outcome.take() {
            Some(outcome) => std::task::Poll::Ready(outcome),
            None => std::task::Poll::Pending,
        });
        Box::pin(answer)
    }

    fn settle_question(&self, name: &Value, outcome: Result<Value, CaughtError>) {
        let mut questions = self.questions.borrow_mut();
        let place = questions.iter().position(|(waits, _)| name == waits);
        let place = place.unwrap_or_else(|| panic!("nothing waits for {name}"));
        questions.remove(place).1.replace(Some(outcome));
    }

    /// What was written down since the last time.
    pub fn heard(&self) -> Vec<Value> {
        self.lines.take()
    }

    /// Answers a question with this failure.
    pub fn fail(&self, name: &str, error: CaughtError) {
        self.settle_question(&json!(name), Err(error));
        self.settle();
    }

    /// Answers a question with this.
    pub fn answer(&self, name: &str, value: Value) {
        self.settle_question(&json!(name), Ok(value));
        self.settle();
    }

    /// Lets go of the work, which holds the scene that holds it.
    pub fn end(&self) {
        self.dom.take();
        self.work.take();
        self.timers.take();
    }

    /// Lets everything go on that can.
    pub fn settle(&self) {
        let waker = Waker::from(Arc::new(Awake));
        let mut context = Context::from_waker(&waker);
        for _ in 0..12 {
            if let Some(dom) = &mut *self.dom.borrow_mut() {
                while std::pin::pin!(dom.wait_for_work())
                    .poll(&mut context)
                    .is_ready()
                {
                    dom.render_immediate(&mut dioxus::core::NoOpMutations);
                }
            }
            let mut work = self.work.take();
            work.retain_mut(|work| work.as_mut().poll(&mut context).is_pending());
            // What it started comes after it.
            let started = self.work.replace(work);
            self.work.borrow_mut().extend(started);
        }
    }

    fn wait(&self, milliseconds: f64) {
        let end = self.now.get() + milliseconds;
        loop {
            let due = {
                let mut timers = self.timers.borrow_mut();
                timers.sort_by(|left, right| {
                    left.at.total_cmp(&right.at).then(left.id.cmp(&right.id))
                });
                let is_due = timers.first().is_some_and(|timer| timer.at <= end);
                is_due.then(|| timers.remove(0))
            };
            let Some(timer) = due else {
                break;
            };
            self.now.set(timer.at);
            (timer.run)();
            self.settle();
        }
        self.now.set(end);
    }

    fn tell_page_event(&self, name: &str) {
        let event = match name {
            "dom-ready" => WebviewEvent::DomReady,
            "did-navigate" => WebviewEvent::DidNavigate,
            "did-navigate-in-page" => WebviewEvent::DidNavigateInPage,
            other => panic!("no event {other}"),
        };
        let hears = self.hears.borrow().clone();
        hears.into_iter().for_each(|(_, hear)| hear(&event));
    }
}

/// Plays every case of a recording. `begin` opens a scene, and gives what does the steps of its own.
pub fn play<Act: Fn(&str, &[Value])>(recording: &str, begin: impl Fn(&Rc<Scene>) -> Act) {
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let scene = Rc::new(Scene::default());
        let act = begin(&scene);
        let steps: Vec<Vec<Value>> = case.argument(0);
        let answer = |step: &Vec<Value>| {
            let (name, values) = step.split_first().unwrap();
            match name.as_str().unwrap() {
                "wait" => scene.wait(values[0].as_f64().unwrap()),
                "answer" => scene.settle_question(&values[0], Ok(values[1].clone())),
                "fail" => {
                    scene.settle_question(&values[0], Err(refused(values[1].as_str().unwrap())))
                }
                "hang" => drop(scene.hangs.borrow_mut().insert(read(&values[0]))),
                "event" => scene.tell_page_event(values[0].as_str().unwrap()),
                name => act(name, values),
            }
            scene.settle();
            let mut lines = scene.lines.take();
            // The effects of a component that goes away end last to first here, and first to last in React. What the
            // page hears and what the main process hears then have no order between them.
            if name == "unmount" {
                lines.reverse();
            }
            Value::from(lines)
        };
        let answers: Vec<Value> = steps.iter().map(answer).collect();
        case.assert_returns(&answers);
        scene.end();
    }
}

/// The app a pane of this scene is in, on Windows.
pub fn app(scene: &Rc<Scene>) -> BrowserApp {
    app_on(scene, true)
}

pub fn app_on(scene: &Rc<Scene>, is_windows: bool) -> BrowserApp {
    let ids = Rc::clone(scene);
    BrowserApp::new(BrowserParts {
        core: Core::new(MainProcess(Rc::clone(scene))),
        pushes: scene.clone(),
        timers: scene.clone(),
        window: scene.clone(),
        sessions: Sessions::new(Store::default(), scene.clone()),
        drives: Store::default(),
        toasts: Toasts::new(
            Store::default(),
            scene.clone(),
            Configs::new(Store::default(), scene.clone()),
        ),
        closing: Rc::default(),
        targets:
            kangentic_ui_utils_board::browser_navigation_registry::BrowserNavigationTargets::default(
            ),
        keyboard: scene.clone(),
        last_focused: Rc::default(),
        write_to_session: Box::new(|_, _| unreachable!("no play types into a terminal")),
        webviews: scene.clone(),
        canvas: scene.clone(),
        create_id: Box::new(move || ids.new_id()),
        is_windows,
        is_pop_out: false,
    })
}

/// The main process. A question is written down as the original asks it: the method, then its arguments.
struct MainProcess(Rc<Scene>);

impl CoreLink for MainProcess {
    fn request(&self, name: &'static str, params: Value) -> link::Answer {
        use kangentic_artifact_viewer::bridge::messages::{browser, config};
        use kangentic_core_link::Request as _;
        let method = match name {
            browser::LoadAnnotations::NAME => "browser.loadAnnotations",
            browser::SaveAnnotations::NAME => "browser.saveAnnotations",
            browser::SaveAnnotationCapture::NAME => "browser.saveAnnotationCapture",
            browser::DiscardAnnotations::NAME => "browser.discardAnnotations",
            browser::GetUrls::NAME => "browser.getUrls",
            browser::SetTaskUrl::NAME => "browser.setTaskUrl",
            browser::ClearTaskUrl::NAME => "browser.clearTaskUrl",
            browser::ClosePaneByUser::NAME => "browser.closePaneByUser",
            browser::CloseOffscreenSurface::NAME => "browser.closeOffscreenSurface",
            browser::CaptureAndSend::NAME => "browser.captureAndSend",
            config::GetProjectOverrides::NAME => "config.getProjectOverrides",
            config::SetProjectOverrides::NAME => "config.setProjectOverrides",
            other => panic!("no play knows {other}"),
        };
        let arguments = params
            .as_object()
            .map(|members| members.values().cloned().collect());
        let answer = self.0.call(method, arguments.unwrap_or_default());
        answer
            .map(|answer| answer.map_err(|error| Failure::new("Error", error.message)))
            .boxed_local()
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

/// The page inside the pane, in the calls the recorder writes down.
impl Webview for Scene {
    fn capture_page(&self) -> Answer<GuestImage> {
        let picture = self.call("guest.capturePage", Vec::new());
        let image = |data_url: Value| GuestImage {
            data_url: read(&data_url),
            width: 800.0,
            height: 900.0,
        };
        picture.map(move |picture| picture.map(image)).boxed_local()
    }

    fn still_picture(&self) -> Answer<Option<String>> {
        unreachable!("no play covers the page")
    }

    fn run_script(&self, script: &str) -> Answer<Value> {
        let last = script.trim().rsplit('\n').next().unwrap_or_default();
        let call = last.rsplit_once("window.__kangenticAnnotations.");
        let call = call.and_then(|(_, call)| call.strip_suffix(");")?.split_once('('));
        let (name, argument) = match script {
            MARK_CAPTURE_HOLD_SCRIPT => ("hold", ""),
            MARK_CAPTURE_RELEASE_SCRIPT => ("release", ""),
            _ if script.contains("window.getSelection()") => ("selection", ""),
            _ => call.unwrap_or_else(|| panic!("no play knows {last}")),
        };
        // Only the hover leaves a page without a layer as it is. Every other call puts the layer in first.
        assert_eq!(
            name == "hover",
            script.starts_with("window."),
            "{name} does not begin as it should"
        );
        if !matches!(name, "hold" | "release" | "afterPaint" | "selection") {
            let argument = (!argument.is_empty()).then(|| serde_json::from_str(argument).unwrap());
            return self.call(&format!("guest.{name}"), Vec::from_iter(argument));
        }
        self.note(json!(["script", name]));
        if self.hangs.borrow().contains(name) {
            return Box::pin(std::future::pending());
        }
        Box::pin(ready(Ok(Value::Null)))
    }

    fn hear(&self, listener: Hear) -> Subscription {
        let (id, hears) = (self.id(), Rc::clone(&self.hears));
        hears.borrow_mut().push((id, listener));
        Subscription::new(move || hears.borrow_mut().retain(|(known, _)| *known != id))
    }

    fn load_url(&self, _: &str) -> Answer<()> {
        Box::pin(ready(Ok(())))
    }
    fn can_go_back(&self) -> bool {
        false
    }
    fn can_go_forward(&self) -> bool {
        false
    }
    fn url(&self) -> Option<String> {
        None
    }
    fn web_contents_id(&self) -> Option<i64> {
        None
    }
    fn reload(&self) {}
    fn go_back(&self) {}
    fn go_forward(&self) {}
    fn send_wheel(&self, _: WheelInput) {}
    fn set_zoom_factor(&self, _: f64) -> bool {
        self.web_contents_id().is_some()
    }
    fn place(&self, _: &PanePlace) {}
    fn close(&self) {}
}

impl Webviews for Scene {
    fn open(&self, _: WebviewSetup) -> Rc<dyn Webview> {
        unreachable!("no play opens a page")
    }
}

impl CompositeCanvas for Scene {
    fn draw(&self, composite: Composite) -> Answer<String> {
        let GuestImage { width, height, .. } = composite.image;
        self.note(json!([
            "draws",
            width,
            height,
            composite.line_width,
            composite.strokes
        ]));
        Box::pin(ready(Ok("data:image/png;base64,DRAWN".to_owned())))
    }
}

impl PaneKeyboard for Scene {
    fn move_dictation_to(&self, _: web_sys::Element) {}
    fn detach_dictation_from(&self, _: web_sys::Element) -> bool {
        false
    }
    fn focus_is_in_typing_surface(&self) -> bool {
        false
    }
    fn guard(&self) -> Rc<dyn PaneGuard> {
        unreachable!("no play has an agent in it")
    }
}

impl Pushes for Scene {
    fn hear(&self, _: &'static str, _: Box<dyn Fn(Value)>) -> Subscription {
        Subscription::new(|| {})
    }
}

impl Timers for Scene {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let (id, at) = (self.id(), self.now.get() + delay_ms);
        self.timers.borrow_mut().push(Timer { id, at, run });
        id
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.timers
            .borrow_mut()
            .retain(|waiting| waiting.id != timer);
    }
}

impl Window for Scene {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.work.borrow_mut().push(work);
    }

    fn now(&self) -> i64 {
        0
    }

    fn current_project(&self) -> Option<OpenProject> {
        None
    }

    fn add_toast(&self, _: Toast) {}

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        if self.reported.borrow_mut().insert((area, operation)) {
            self.note(json!(["report", area, operation]));
        }
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        error.message.clone()
    }

    fn failure_text(&self, error: &CaughtError, _: Option<&str>) -> FailureText {
        FailureText {
            message: error.message.clone(),
            reported: false,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        reason.to_owned()
    }
}

impl IdWindow for Scene {
    fn new_id(&self) -> String {
        self.created.set(self.created.get() + 1);
        format!("id-{}", self.created.get())
    }
}

/// Functions no play needs.
macro_rules! unused {
    ($(fn $name:ident($($argument:ty),*) $(-> $answer:ty)?;)*) => {
        $(fn $name(&self, $(_: $argument),*) $(-> $answer)? {
            unreachable!(concat!("no play calls ", stringify!($name)))
        })*
    };
}

impl ConfigWindow for Scene {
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

impl SessionWindow for Scene {
    /// Closing a pane saves the task's panels later, which is not part of a play.
    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        0
    }

    fn clear_timer(&self, _: u64) {}

    unused! {
        fn is_task_popped_out(&str, &str) -> bool;
        fn read_notes_draft(&Value) -> ArtifactNotesDraft;
        fn spawn_transient(SpawnTransientSessionInput) -> Answer<SpawnTransientSessionResult>;
        fn kill_transient(&str, bool) -> Answer<()>;
        fn set_transient_branch(&str, &str) -> Answer<()>;
        fn inject_settings(SessionInjectSettingsInput) -> Answer<SessionInjectSettingsResult>;
        fn start_shell(&str, &ShellPaneOwner) -> Answer<Session>;
        fn worktree_head(&str) -> Answer<GitWorktreeHeadResult>;
        fn save_detail_view_state(&str, &TaskDetailViewState, Option<&str>) -> Answer<()>;
        fn crashed_surfaces() -> Answer<IndexMap<String, BrowserCrashKind>>;
        fn offscreen_surfaces() -> Answer<Vec<BrowserOffscreenSurface>>;
        fn upsert_session(&Shared<Session>);
        fn claim_arrival_focus(&str);
    }
}
