//! What `scripts/port-walk.ts` plays on, made of the port's diff of a file and its comparison of two pictures: the stage
//! of `../original/main.tsx`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::pending;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexSet;
use js_sys::{Date, Object, Promise, Reflect};
use kangentic_artifact_viewer::bridge::messages::{Call, clipboard, git};
use kangentic_core_link::{Failure, Request};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_changes::app::{ChangesApp, ChangesParts, Elsewhere, use_changes_app_provider};
use kangentic_ui_changes::diff_content::{BrowserImages, ImageCompareMode};
use kangentic_ui_changes::diff_error_boundary::DiffErrorBoundary;
use kangentic_ui_changes::diff_viewer::{ChangeDirection, ChangeFocus, DiffViewer};
use kangentic_ui_changes::image_diff_view::ImageDiffView;
use kangentic_ui_changes::use_line_comments::PickedLines;
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_common::page;
use kangentic_ui_helpers_board::page::Spawn;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::link::{self, Core, CoreLink, Following, RawUpdate, use_core_provider};
use kangentic_ui_stores::config::{ConfigWindow, Configs};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores_board::open::{DiffContent, DiffImageContent};
use kangentic_ui_stores_board::pop_out::app::{DiffContentScope, LinkedFiles};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{Shared, Store};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;

use crate::outside::Example;

/// The time in both pages.
const NOW: &str = "2026-11-02T09:05:00.000Z";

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
    draw: String,
    #[serde(default)]
    props: Value,
    width: Option<f64>,
    #[serde(default)]
    state: Value,
    #[serde(default)]
    answers: Answers,
}

/// What is around the diff: the window and the main process.
struct Stage {
    screens: Screens,
    heard: RefCell<Vec<Value>>,
    answers: RefCell<Answers>,
    last_id: Cell<u32>,
    /// Error reporting takes each kind of failure once.
    reported: RefCell<HashSet<(&'static str, &'static str)>>,
    toasts: RefCell<Option<Toasts>>,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    stage: Rc<Stage>,
    app: ChangesApp,
    toasts: Toasts,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
/// The properties of what is drawn, with what the walk changed since.
static PROPS: GlobalSignal<Value> = Signal::global(|| Value::Null);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);

/// A property of the original. `None` when the walk leaves it out.
fn given<T: DeserializeOwned>(from: &Value, name: &str) -> Option<T> {
    let value = from.get(name)?;
    let read = serde_json::from_value(value.clone());
    read.inspect_err(|error| tracing::error!(%error, name, "a value of a walk could not be read"))
        .ok()
}

fn text(props: &Value, name: &str, otherwise: &str) -> String {
    given(props, name).unwrap_or_else(|| otherwise.to_owned())
}

/// Changes one property, as the walk's `set` does.
fn set_prop(name: &str, value: Value) {
    let mut props = PROPS.write();
    if let Some(props) = props.as_object_mut() {
        props.insert(name.to_owned(), value);
    }
}

fn now() -> f64 {
    Date::parse(NOW)
}

/// By the page's own timer, which `port-walk.ts` runs.
async fn after(milliseconds: i32) {
    let waited = Promise::new(&mut |resolve, _| {
        if let Some(window) = page::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(waited).await;
}

impl Stage {
    fn note(&self, name: &str, given: Value) {
        self.heard.borrow_mut().push(json!([name, given]));
    }

    /// Writes down a question, and gives what the walk says to it. Without that it stays open.
    fn asked(&self, name: &str, given: Value) -> LocalBoxFuture<'static, Result<Value, String>> {
        self.note(name, given);
        let Some(answer) = self.answers.borrow().get(name).cloned() else {
            return pending().boxed_local();
        };
        async move {
            if let Some(milliseconds) = answer.after {
                after(milliseconds).await;
            }
            match answer.says {
                Says::Ok { ok } => Ok(ok),
                Says::Error { error } => Err(error),
            }
        }
        .boxed_local()
    }

    /// The same for what a store asks.
    fn asked_for<T: DeserializeOwned + 'static>(&self, name: &str, given: Value) -> Answer<T> {
        let answer = self.asked(name, given);
        Box::pin(async move {
            let answer = answer
                .await
                .and_then(|answer| serde_json::from_value(answer).map_err(|error| error.to_string()));
            answer.map_err(|message| CaughtError {
                name: Some("Error".to_owned()),
                message,
                ..CaughtError::default()
            })
        })
    }

    fn report(&self, area: &'static str, operation: &'static str) {
        if self.reported.borrow_mut().insert((area, operation)) {
            self.note("report", json!([area, operation]));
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
    method_of!(git::Blame, git::FileImage, clipboard::WriteText)
}

impl CoreLink for MainProcess {
    fn request(&self, name: &'static str, params: Value) -> link::Answer {
        let given = match params {
            Value::Object(members) => members.into_iter().map(|(_, value)| value).collect(),
            _ => Value::Array(Vec::new()),
        };
        let answer = self.0.asked(method_of(name).unwrap_or(name), given);
        Box::pin(async move { answer.await.map_err(|message| Failure::new("Error", message)) })
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

impl Spawn for Stage {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }
}

impl HooksWindow for Stage {
    fn current_project_id(&self) -> Option<String> {
        None
    }

    fn add_toast(&self, toast: NewToast) {
        if let Some(toasts) = &*self.toasts.borrow() {
            toasts.add_toast(toast);
        }
    }

    fn open_task(&self, _: &str, _: &str) {}

    fn local_time(&self) -> LocalTime {
        LocalTime::at(now())
    }
}

impl Window for Stage {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn now(&self) -> i64 {
        #[expect(clippy::cast_possible_truncation, reason = "milliseconds since 1970 fit")]
        let now = now() as i64;
        now
    }

    fn current_project(&self) -> Option<OpenProject> {
        None
    }

    fn add_toast(&self, toast: Toast) {
        let reported = toast.reported.unwrap_or_default();
        let toast = NewToast {
            reported,
            ..NewToast::timed(toast.variant, toast.title, toast.message)
        };
        HooksWindow::add_toast(self, toast);
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.report(area, operation);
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

/// Functions of the settings that nothing here calls.
macro_rules! unused {
    ($(fn $name:ident($($argument:ty),*) $(-> Answer<$answer:ty>)?;)*) => {
        $(unused!(@ $name($($argument),*) $($answer)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { Box::pin(pending()) }
    };
}

impl ConfigWindow for Stage {
    fn config(&self) -> Answer<AppConfig> {
        self.asked_for("config.get", json!([]))
    }

    fn global_config(&self) -> Answer<AppConfig> {
        self.asked_for("config.getGlobal", json!([]))
    }

    fn set_config(&self, patch: &ConfigPatch) -> Answer<ConfigSetResult> {
        self.asked_for("config.set", json!([patch]))
    }

    unused! {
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

/// What a report would send is written down.
struct Reports(Rc<Stage>);

impl Elsewhere for Reports {
    fn report_renderer_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.0.report(area, operation);
    }

    fn viewer_failed(&self, error: &kangentic_ui_diff_editor::page::Error) {
        self.0.note("viewer failed", json!([error.to_string()]));
    }
}

fn with(config: &AppConfig, more: &serde_json::Map<String, Value>) -> Option<AppConfig> {
    let mut config = serde_json::to_value(config).ok()?;
    config.as_object_mut()?.extend(more.clone());
    serde_json::from_value(config)
        .inspect_err(|error| tracing::error!(%error, "the settings of a walk could not be read"))
        .ok()
}

/// The store of the original does this whenever the theme changes.
fn paint(theme: &str) {
    let document = page::window().and_then(|window| window.document());
    if let Some(root) = document.and_then(|document| document.document_element()) {
        root.set_class_name(&format!("theme-{theme}"));
    }
}

/// Puts what a walk says the stores hold in them. The rest stays as it is.
fn fill(app: &ChangesApp, state: &Value) {
    if let Some(Value::Object(more)) = state.get("config") {
        if let Some(theme) = more.get("theme").and_then(Value::as_str) {
            paint(theme);
        }
        app.configs.set(|state| {
            for config in [&mut state.config, &mut state.global_config] {
                if let Some(changed) = with(config, more) {
                    *config = Shared::new(changed);
                }
            }
        });
    }
    if let Some(Value::Object(more)) = state.get("props") {
        for (name, value) in more {
            set_prop(name, value.clone());
        }
    }
}

/// `?theme=light` of the address, or `night`.
fn page_theme() -> String {
    let search = page::window().and_then(|window| window.location().search().ok());
    let search = search.unwrap_or_default();
    let mut parts = search.trim_start_matches('?').split('&');
    let theme = parts.find_map(|part| part.strip_prefix("theme="));
    theme.unwrap_or("night").to_owned()
}

fn new_app(stage: &Rc<Stage>) -> (ChangesApp, Toasts) {
    let configs = Configs::new(Store::default(), stage.clone());
    let toasts = Toasts::new(Store::default(), stage.clone(), configs.clone());
    stage.toasts.replace(Some(toasts.clone()));
    let app = ChangesApp::new(ChangesParts {
        core: Core::new(MainProcess(Rc::clone(stage))),
        window: stage.clone(),
        configs,
        images: Rc::new(BrowserImages),
        scrolls: Default::default(),
        elsewhere: Rc::new(Reports(Rc::clone(stage))),
    });
    (app, toasts)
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
        last_id: Cell::default(),
        reported: RefCell::default(),
        toasts: RefCell::default(),
    });
    let (app, toasts) = new_app(&stage);
    fill(&app, &json!({ "config": { "theme": page_theme() } }));
    let props = &walk.props;
    *PROPS.write() = if props.is_object() {
        props.clone()
    } else {
        json!({})
    };
    fill(&app, &walk.state);
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown {
        walk,
        stage,
        app,
        toasts,
        turn,
    });
}

/// The walk that shows.
fn shown() -> Option<Shown> {
    SHOWN.peek().clone()
}

fn heard() -> String {
    let Some(Shown {
        stage, app, toasts, ..
    }) = shown()
    else {
        return json!({ "asked": [], "toasts": [], "settings": [false, null] }).to_string();
    };
    let toasts = toasts.get();
    let toasts = toasts.toasts.iter();
    let toasts: Vec<Value> = toasts
        .map(|toast| json!([toast.variant, toast.title, toast.message]))
        .collect();
    let configs = app.configs.get();
    let settings = json!([configs.settings_open, configs.last_settings_tab]);
    json!({ "asked": stage.heard.take(), "toasts": toasts, "settings": settings }).to_string()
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
                fill(&shown.app, &state);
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

/// The box around what is drawn.
#[component]
fn Frame(shown: Shown) -> Element {
    let props = PROPS();
    let width = given::<f64>(&props, "width").or(shown.walk.width);
    let (width, height) = (
        width.unwrap_or(900.0),
        given::<f64>(&props, "height").unwrap_or(560.0),
    );
    rsx! {
        div { style: "width: {width}px; height: {height}px; margin: 24px;",
            OneWalk { shown }
        }
    }
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown { app, stage, walk, .. } = shown;
    use_core_provider(|| app.core.clone());
    use_changes_app_provider(|| app.clone());
    use_outside_provider(|| Rc::new(Example::default()));
    use_context_provider(|| Shortcuts {
        config: app.configs.store().clone(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    use_context_provider(|| Notes(stage));
    match walk.draw.as_str() {
        "image" => rsx! {
            Picture {}
        },
        "viewer" => rsx! {
            Viewer {}
        },
        _ => rsx! {
            DiffErrorBoundary {
                p { "It shows" }
                Fails {}
            }
        },
    }
}

/// Writes down what a component calls.
#[derive(Clone)]
struct Notes(Rc<Stage>);

#[component]
fn Fails() -> Element {
    if given(&PROPS.read(), "fails").unwrap_or(false) {
        return Err(dioxus::CapturedError::msg("it broke").into());
    }
    rsx! {}
}

#[component]
fn Picture() -> Element {
    let Notes(stage) = use_context();
    let props = PROPS();
    let Some(image) = given::<DiffImageContent>(&props, "image") else {
        return rsx! {};
    };
    rsx! {
        ImageDiffView {
            image: use_same(image),
            layout: given(&props, "layout").unwrap_or(OrUnknown::Known(AppConfigDiffViewMode::Split)),
            mode: given(&props, "mode").unwrap_or(ImageCompareMode::SideBySide),
            onmodechange: move |mode: ImageCompareMode| {
                stage.note("mode", json!([mode]));
                set_prop("mode", json!(mode));
            },
            scalable: given(&props, "scalable").unwrap_or(false),
        }
    }
}

/// The value it got before while the new one is equal, so that a [`Shared`] in it stays the same one.
fn use_same<T: Clone + PartialEq + 'static>(value: T) -> T {
    use_memo_with(value, T::clone)
}

#[component]
fn Viewer() -> Element {
    let Notes(stage) = use_context();
    let props = PROPS();
    let file_path = text(&props, "filePath", "src/sample.ts");
    let content = use_memo_with(
        (
            GitFileContentResult {
                original: text(&props, "original", ""),
                modified: text(&props, "modified", ""),
                language: text(&props, "language", "typescript"),
            },
            given::<Option<DiffImageContent>>(&props, "image").flatten(),
        ),
        |(text, image)| {
            Shared::new(DiffContent {
                text: text.clone(),
                image: image.clone(),
            })
        },
    );
    let (opens, modes, crosses, used, comments) = (
        Rc::clone(&stage),
        Rc::clone(&stage),
        Rc::clone(&stage),
        Rc::clone(&stage),
        stage,
    );
    let open = use_callback(move |path: String| opens.note("opens", json!([path])));
    let listed = given::<IndexSet<String>>(&props, "listed").unwrap_or_default();
    let linked_files = use_memo_with(listed, |listed| LinkedFiles {
        listed: Shared::new(listed.clone()),
        open,
    });
    let sends = given::<bool>(&props, "comments");
    let send = use_callback(move |(picked, comment): (PickedLines, String)| {
        let went = given::<bool>(&PROPS.peek(), "comments").unwrap_or(false);
        let picked = json!({ "lines": picked.lines, "diff": picked.diff });
        comments.note("comments", json!([picked, comment]));
        async move { went }.boxed_local()
    });
    let content_file_path = match props.get("contentFilePath") {
        None => Some(file_path.clone()),
        Some(path) => path.as_str().map(str::to_owned),
    };
    let pending_change_focus = match given::<Option<String>>(&props, "pendingChangeFocus").flatten() {
        Some(focus) if focus == "first" => Some(ChangeFocus::First),
        Some(_) => Some(ChangeFocus::Last),
        None => None,
    };
    rsx! {
        DiffViewer {
            content,
            file_path,
            content_file_path,
            scroll_key: text(&props, "scrollKey", "page"),
            status: given(&props, "status").unwrap_or(GitDiffStatus::M),
            binary: given(&props, "binary").unwrap_or(false),
            view_mode: given(&props, "viewMode").unwrap_or(OrUnknown::Known(AppConfigDiffViewMode::Split)),
            on_view_mode_change: move |mode: AppConfigDiffViewMode| {
                modes.note("viewMode", json!([mode]));
                set_prop("viewMode", json!(mode));
            },
            is_focused: given(&props, "isFocused").unwrap_or(true),
            on_cross_file: move |direction: ChangeDirection| {
                let direction = match direction {
                    ChangeDirection::Next => "next",
                    ChangeDirection::Previous => "prev",
                };
                crosses.note("crosses", json!([direction]));
            },
            pending_change_focus,
            on_pending_change_focus_consumed: move |()| {
                used.note("focus used", json!([]));
                set_prop("pendingChangeFocus", Value::Null);
            },
            blame_eligible: given(&props, "blameEligible").unwrap_or(true),
            content_scope: DiffContentScope {
                worktree_path: None,
                project_path: "/project".to_owned(),
                base_branch: "main".to_owned(),
                scope: None,
                commit_oid: None,
                range: None,
            },
            linked_files,
            pane_settle_count: given(&props, "paneSettleCount").unwrap_or(0),
            line_comments: sends.is_some().then_some(send),
        }
    }
}
