//! What `scripts/port-walk.ts` plays on, made of the port's diff of a file and its comparison of two pictures: the stage
//! of `../original/main.tsx`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::future::pending;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexSet;
use js_sys::{Date, Object, Promise, Reflect};
use kangentic_artifact_viewer::bridge::messages::{
    Call, analytics, clipboard, config, git, pop_out, shell, tasks,
};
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
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::link::{self, Core, CoreLink, Following, RawUpdate, use_core_provider};
use kangentic_ui_pop_out::app::{DiffContentScope, LinkedFiles};
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::{DiffContent, DiffImageContent};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::page::Spawn;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;

use crate::outside::Example;
use crate::panel::{self, Folders, Panel, PanelPage};
use crate::shared::FakeApp;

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
pub struct Stage {
    pub screens: Screens,
    pub timers: PageTimers,
    pub folders: Folders,
    heard: RefCell<Vec<Value>>,
    answers: RefCell<Answers>,
    /// Error reporting takes each kind of failure once.
    reported: RefCell<HashSet<(&'static str, &'static str)>>,
    toasts: RefCell<Option<Toasts>>,
}

#[derive(Clone)]
pub struct Shown {
    walk: Walk,
    pub stage: Rc<Stage>,
    app: ChangesApp,
    pub fake: Rc<FakeApp>,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
/// The properties of what is drawn, with what the walk changed since.
pub static PROPS: GlobalSignal<Value> = Signal::global(|| Value::Null);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);

/// A property of the original. `None` when the walk leaves it out.
pub fn given<T: DeserializeOwned>(from: &Value, name: &str) -> Option<T> {
    let value = from.get(name)?;
    let read = serde_json::from_value(value.clone());
    read.inspect_err(|error| tracing::error!(%error, name, "a value of a walk could not be read"))
        .ok()
}

pub fn text(props: &Value, name: &str, otherwise: &str) -> String {
    given(props, name).unwrap_or_else(|| otherwise.to_owned())
}

/// Changes one property, as the walk's `set` does.
pub fn set_prop(name: &str, value: Value) {
    let mut props = PROPS.write();
    if let Some(props) = props.as_object_mut() {
        props.insert(name.to_owned(), value);
    }
}

pub fn now() -> f64 {
    Date::parse(NOW)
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
    pub fn note(&self, name: &str, given: Value) {
        self.heard.borrow_mut().push(json!([name, given]));
    }

    /// The answer for this commit, file or scope, or else the one for every question of the name.
    fn answer_to(&self, name: &str, first: &Value) -> Option<Given> {
        let answers = self.answers.borrow();
        let parts = ["commitOid", "filePath", "scope"];
        let of_part = parts
            .iter()
            .filter_map(|part| first.get(part)?.as_str())
            .find_map(|part| answers.get(&format!("{name}:{part}")));
        of_part.or_else(|| answers.get(name)).cloned()
    }

    /// Writes down a question, and gives what the walk says to it. Without that it stays open.
    fn asked(&self, name: &str, given: Value) -> LocalBoxFuture<'static, Result<Value, String>> {
        let answer = self.answer_to(name, &given[0]);
        self.note(name, given);
        let Some(answer) = answer else {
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

    pub fn report(&self, area: &'static str, operation: &'static str) {
        if self.reported.borrow_mut().insert((area, operation)) {
            self.note("report", json!([area, operation]));
        }
    }
}

/// The main process: it writes down what it is asked, and answers what the walk says.
struct MainProcess(Rc<Stage>);

/// Without the members that have no value, and in the order of their names: the types both ends share have an order of
/// their own.
fn with_values(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let mut members: Vec<(String, Value)> = members
                .into_iter()
                .filter(|(_, member)| !member.is_null())
                .collect();
            members.sort_by(|(one, _), (other, _)| one.cmp(other));
            members
                .into_iter()
                .map(|(key, member)| (key, with_values(member)))
                .collect()
        }
        Value::Array(items) => items.into_iter().map(with_values).collect(),
        other => other,
    }
}

/// The method of the original for a message's name.
fn method_of(name: &str) -> Option<&'static str> {
    macro_rules! method_of {
        ($($message:ty),* $(,)?) => {
            $(if name == <$message as Request>::NAME { Some(<$message as Call>::METHOD) } else)* { None }
        };
    }
    method_of!(
        analytics::TrackFeatureUsed,
        clipboard::WriteText,
        config::Set,
        git::Blame,
        git::BranchSummary,
        git::CommitGraph,
        git::DiffFiles,
        git::DiscardFile,
        git::FileContent,
        git::FileHistory,
        git::FileImage,
        git::FileSnapshot,
        git::ResolveRef,
        git::StageFiles,
        git::SubscribeDiff,
        git::UnsubscribeDiff,
        git::WorkState,
        pop_out::Focus,
        pop_out::Open,
        pop_out::SetPrewarmDemand,
        shell::OpenExternal,
        shell::OpenPath,
        shell::ShowItemInFolder,
        tasks::ListPrChecks,
        tasks::SendChangesComment,
        tasks::SendPrChecks,
        tasks::SetDetailViewState,
    )
}

impl CoreLink for MainProcess {
    fn request(&self, name: &'static str, mut params: Value) -> link::Answer {
        // The kind of a window and what it shows are one value in the message, and two in the original.
        if name == pop_out::Open::NAME
            && let Some(members) = params.as_object_mut()
        {
            let first = members
                .values_mut()
                .next()
                .map(Value::take)
                .unwrap_or_default();
            let rest: Vec<Value> = members.values_mut().skip(1).map(Value::take).collect();
            let all = [first["kind"].clone(), first["params"].clone()]
                .into_iter()
                .chain(rest);
            params = all
                .enumerate()
                .map(|(at, value)| (at.to_string(), value))
                .collect();
        }
        let mut given: Vec<Value> = match params {
            Value::Object(members) => members
                .into_iter()
                .map(|(_, value)| with_values(value))
                .collect(),
            _ => Vec::new(),
        };
        // An argument that was left out has no value in the message.
        while given.last().is_some_and(Value::is_null) {
            given.pop();
        }
        let answer = self.0.asked(method_of(name).unwrap_or(name), given.into());
        Box::pin(async move {
            answer
                .await
                .map_err(|message| Failure::new("Error", message))
        })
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

/// What a report would send is written down.
struct Reports(Rc<Stage>);

impl Elsewhere for Reports {
    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        _: &CaughtError,
    ) {
        self.0.report(area, operation);
    }

    fn viewer_failed(&self, error: &kangentic_diff_editor::page::Error) {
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
fn fill(shown: &Shown, state: &Value) {
    let app = &shown.app;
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
    if let Some(theme) = given::<Option<ThemeMode>>(state, "themePreview") {
        app.configs.set(|state| state.set_theme_preview(theme));
        paint(&app.configs.get().shown_theme().to_string());
    }
    if let Some(more) = state.get("kept") {
        panel::keep(&shown.fake, more);
    }
    if let Some(folder) = state.get("changedFolder").and_then(Value::as_str) {
        shown.stage.folders.tell(folder);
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

fn new_app(stage: &Rc<Stage>) -> (ChangesApp, FakeApp) {
    let core = Core::new(MainProcess(Rc::clone(stage)));
    let fake = FakeApp::around(
        stage.clone(),
        core.clone(),
        Rc::new(PanelPage(Rc::clone(stage))),
    );
    #[expect(
        clippy::cast_possible_truncation,
        reason = "milliseconds since 1970 fit"
    )]
    fake.window.now.set(now() as i64);
    stage.toasts.replace(Some(fake.toasts.clone()));
    let app = ChangesApp::new(ChangesParts {
        core,
        window: stage.clone(),
        configs: fake.configs.clone(),
        images: Rc::new(BrowserImages),
        scrolls: Default::default(),
        elsewhere: Rc::new(Reports(Rc::clone(stage))),
    });
    (app, fake)
}

fn show(walk: Option<Walk>) {
    SHOWN.write().take();
    let Some(walk) = walk else {
        return;
    };
    let stage = Rc::new(Stage {
        screens: Screens::here(),
        timers: PageTimers::default(),
        folders: Folders::default(),
        heard: RefCell::default(),
        answers: RefCell::new(walk.answers.clone()),
        reported: RefCell::default(),
        toasts: RefCell::default(),
    });
    let (app, fake) = new_app(&stage);
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    let shown = Shown {
        walk,
        stage,
        app,
        fake: Rc::new(fake),
        turn,
    };
    fill(&shown, &json!({ "config": { "theme": page_theme() } }));
    let props = &shown.walk.props;
    *PROPS.write() = if props.is_object() {
        props.clone()
    } else {
        json!({})
    };
    fill(&shown, &shown.walk.state);
    *SHOWN.write() = Some(shown);
}

/// The walk that shows.
fn shown() -> Option<Shown> {
    SHOWN.peek().clone()
}

fn heard() -> String {
    let Some(Shown {
        walk,
        stage,
        app,
        fake,
        ..
    }) = shown()
    else {
        return json!({ "asked": [], "toasts": [], "settings": [false, null] }).to_string();
    };
    let toasts = fake.toasts.get();
    let toasts = toasts.toasts.iter();
    let toasts: Vec<Value> = toasts
        .map(|toast| json!([toast.variant, toast.title, toast.message]))
        .collect();
    let configs = app.configs.get();
    let settings = json!([configs.settings_open, configs.last_settings_tab]);
    // React runs the effects of a child first, and Dioxus those of its parent. So the graph has a list of its own.
    let all = stage.heard.take().into_iter();
    let (graph, asked): (Vec<Value>, Vec<Value>) = all.partition(|one| one[0] == "git.commitGraph");
    let mut heard =
        json!({ "asked": asked, "graph": graph, "toasts": toasts, "settings": settings });
    if walk.draw == "panel" {
        heard["kept"] = panel::kept(&fake);
    }
    heard.to_string()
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
                fill(&shown, &state);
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
    panel::use_app_around(&shown);
    let Shown {
        app, stage, walk, ..
    } = shown;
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
        "panel" => rsx! {
            Panel {}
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
pub struct Notes(pub Rc<Stage>);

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
    let pending_change_focus = match given::<Option<String>>(&props, "pendingChangeFocus").flatten()
    {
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
