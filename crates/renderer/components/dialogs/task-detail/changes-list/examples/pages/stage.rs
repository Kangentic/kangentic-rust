//! What `../original/walks.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexSet;
use js_sys::{Date, Object, Promise, Reflect};
use kangentic_core_link::Failure;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::git::GitActionsAvailable;
use kangentic_shared_types::{
    GitCommitGraphCommit, GitDiffFileEntry, GitDiffScope, GitResolveRefResultOkKind, PRChecks,
    PRMergeReadiness, PRState, Task,
};
use kangentic_ui_app::browser_page::{BrowserPage, ScreenWork};
use kangentic_ui_app::hooks::use_popover_position::place_popover;
use kangentic_ui_board::browser_page::BrowserFrames;
use kangentic_ui_changes_list::changes_scope::to_live_scope;
use kangentic_ui_changes_list::commit_graph_panel::{Commits, LoadedCommits, StaticCommitHistory};
use kangentic_ui_changes_list::outside::{Outside, use_outside_provider};
use kangentic_ui_changes_list::{
    BodyHeight, ChangesHistorySection, ChangesNextStep, ChangesNextStepStaging,
    ChangesPanelSkeleton, ChangesPullRequestSection, ChangesRailSection, ChangesStageTarget,
    CommitGraphPanel, CommitSelectionBar, CountScope, FileTreePanel, FileTreeStaging, PickedFiles,
    SelectedHistoryCommit, SelectedPath, WindowDictation,
};
use kangentic_ui_common::outside as common;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_hooks::dictation::use_dictation::DictationPage;
use kangentic_ui_hooks::dictation::use_dictation_chip_position::ChipPositionPage;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate, use_core_provider};
use kangentic_ui_stores::dictation::{DictationState, Element as TargetElement};
use kangentic_ui_stores::{Shared, Subscription};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_task_detail::app::{TaskDetailPage, use_task_detail_app_provider};
use kangentic_ui_task_detail::git::use_git_actions::GitActions;
use kangentic_ui_task_detail::git::use_staging_actions::DiscardRestoresTo;
use kangentic_ui_utils_board::page::Page as _;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_window_api::messages::{self, Call};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;

use crate::outside::Example;
use crate::shared::{FakeApp, Host};
use crate::silence::{Silence, window_of};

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

type HearsDiff = Rc<dyn Fn()>;

/// Main and the page around the parts: it says only what the walk makes it say, and writes down what it is asked.
#[derive(Clone)]
struct Around {
    heard: Rc<RefCell<Vec<Value>>>,
    answers: Rc<RefCell<Answers>>,
    hears_diff: Rc<RefCell<Vec<HearsDiff>>>,
    screens: Screens,
}

impl Around {
    fn hear(&self, name: &str, what: Value) {
        self.heard.borrow_mut().push(json!([name, what]));
    }
}

/// What the methods of `window.electronAPI` that these parts call are named, by channel.
fn method_of(channel: &'static str) -> &'static str {
    fn of<Message: Call>() -> (&'static str, &'static str) {
        (Message::NAME, Message::METHOD)
    }
    let methods = [
        of::<messages::config::Set>(),
        of::<messages::git::CommitGraph>(),
        of::<messages::git::FileHistory>(),
        of::<messages::shell::OpenExternal>(),
        of::<messages::shell::OpenPath>(),
        of::<messages::shell::ShowItemInFolder>(),
    ];
    let method = methods.iter().find(|(name, _)| *name == channel);
    method.map_or(channel, |(_, method)| method)
}

/// Without what has no value.
fn with_values(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let members = members.into_iter().filter(|(_, member)| !member.is_null());
            members
                .map(|(key, member)| (key, with_values(member)))
                .collect()
        }
        Value::Array(items) => items.into_iter().map(with_values).collect(),
        other => other,
    }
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

impl CoreLink for Around {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let method = method_of(name);
        let arguments = match params {
            Value::Object(members) => members
                .into_iter()
                .map(|(_, value)| with_values(value))
                .collect(),
            other => vec![other],
        };
        self.hear(method, arguments.into());
        let Some(given) = self.answers.borrow().get(method).cloned() else {
            return Box::pin(std::future::pending());
        };
        Box::pin(async move {
            if let Some(milliseconds) = given.after {
                after(milliseconds).await;
            }
            match given.says {
                Says::Ok { ok } => Ok(ok),
                Says::Error { error } => Err(Failure::new("Error", error)),
            }
        })
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

impl Host for Around {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        0
    }

    fn clear_timer(&self, _: u64) {}
}

impl Timers for Around {
    fn now(&self) -> f64 {
        0.0
    }

    fn set_timeout(&self, _: f64, _: Box<dyn FnOnce()>) -> TimerId {
        0
    }

    fn clear_timeout(&self, _: TimerId) {}
}

impl TaskDetailPage for Around {
    fn write_clipboard(&self, text: &str) {
        self.hear("clipboard", json!([text]));
    }

    fn copy_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.write_clipboard(text);
        Box::pin(std::future::ready(Ok(())))
    }

    fn refit_terminals(&self) {}

    fn next_frame(&self, _: Box<dyn FnOnce()>) -> Subscription {
        Subscription::new(|| {})
    }
}

fn now() -> f64 {
    Date::parse("2026-11-02T09:05:00.000Z")
}

impl Outside for Around {
    fn on_diff_changed(&self, run: Box<dyn Fn()>) -> Subscription {
        let run: HearsDiff = Rc::from(run);
        self.hears_diff.borrow_mut().push(Rc::clone(&run));
        let hears = Rc::clone(&self.hears_diff);
        Subscription::new(move || hears.borrow_mut().retain(|other| !Rc::ptr_eq(other, &run)))
    }

    fn local_time(&self) -> LocalTime {
        LocalTime {
            now: now(),
            ..LocalTime::now()
        }
    }
}

type Dictation = (DictationPage<BrowserPage>, ChipPositionPage<BrowserPage>);

#[derive(Clone)]
struct Shown {
    walk: Walk,
    around: Around,
    app: Rc<FakeApp>,
    dictation: Dictation,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);
/// The properties of the part that shows. What the panel around it would keep is in here too.
static PROPS: GlobalSignal<Value> = Signal::global(|| Value::Null);

/// The walk that shows.
fn shown_now() -> Option<Shown> {
    SHOWN.peek().clone()
}

fn tell(name: &str, value: Value) {
    if let Some(shown) = shown_now() {
        shown.around.hear("told", json!([name, value]));
    }
}

/// These properties change, and the rest stays.
fn change(more: Value) {
    let mut props = PROPS.write();
    let Value::Object(more) = more else {
        return;
    };
    for (name, value) in more {
        props[name] = value;
    }
}

/// A property of the original, or its default when the walk leaves it out.
fn given<T: DeserializeOwned + Default>(props: &Value, name: &str) -> T {
    let Some(value) = props.get(name).filter(|value| !value.is_null()) else {
        return T::default();
    };
    read(value).unwrap_or_default()
}

fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    let read = serde_json::from_value(value.clone());
    read.inspect_err(|error| tracing::error!(%error, %value, "a property could not be read"))
        .ok()
}

/// What `read` makes of a property, the same one until the property changes. In React it is the array itself.
fn use_same<T: Clone + 'static>(value: &Value, read: impl FnOnce(&Value) -> T) -> T {
    let kept = use_hook(|| Rc::new(RefCell::new(None::<(Value, T)>)));
    let mut kept = kept.borrow_mut();
    match &*kept {
        Some((of, same)) if of == value => same.clone(),
        _ => {
            let made = read(value);
            *kept = Some((value.clone(), made.clone()));
            made
        }
    }
}

/// Puts what a walk says the stores hold in them, and leaves the rest as it is.
fn fill(shown: &Shown, state: &Value) {
    if let Some(Value::Object(patch)) = state.get("config") {
        shown.app.configs.store().set(|configs| {
            let mut config = json!(*configs.config);
            for (name, value) in patch {
                config[name] = value.clone();
            }
            if let Some(config) = read(&config) {
                configs.config = Shared::new(config);
            }
        });
    }
    if state.get("diffChanged").is_some() {
        let hears = shown.around.hears_diff.borrow().clone();
        hears.iter().for_each(|run| run());
    }
    if let Some(props) = state.get("props") {
        change(props.clone());
    }
    if let Some(dictation) = state.get("dictation") {
        let at: Option<String> = given(dictation, "at");
        let page = &shown.dictation.0.page;
        let element = at
            .as_ref()
            .and_then(|at| page.query(&format!("[data-testid=\"{at}\"]")));
        let element = element.map(TargetElement::new);
        let is_rich = at.as_deref() == Some("rich");
        shown.dictation.0.dictation.set(|state| {
            *state = DictationState::default();
            state.status = given(dictation, "status");
            state.will_submit = given(dictation, "willSubmit");
            state.target_kind = given(dictation, "targetKind");
            state.target_session_id = given(dictation, "targetSessionId");
            state.refusal = given(dictation, "refusal");
            state.busy_reason = given(dictation, "busyReason");
            state.error = given(dictation, "error");
            state.model_progress = given::<Option<_>>(dictation, "modelProgress").map(Shared::new);
            if is_rich {
                state.content_editable_element = element;
            } else {
                state.target_element = element;
            }
        });
    }
}

fn show(walk: Option<Walk>) {
    let Some(walk) = walk else {
        SHOWN.write().take();
        return;
    };
    let around = Around {
        heard: Rc::default(),
        answers: Rc::new(RefCell::new(walk.answers.clone())),
        hears_diff: Rc::default(),
        screens: Screens::here(),
    };
    let core = Core::new(around.clone());
    let app = FakeApp::around(Rc::new(around.clone()), core, Rc::new(around.clone()));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time in milliseconds is a whole number"
    )]
    app.window.now.set(now() as i64);
    let frames = Rc::new(BrowserFrames::here());
    let mut dictation = window_of(&Rc::<Silence>::default(), BrowserPage, frames);
    dictation.0.spawner = Rc::new(ScreenWork(Screens::here()));
    let turn = *TURN.peek() + 1;
    let shown = Shown {
        app: Rc::new(app),
        around,
        dictation,
        turn,
        walk,
    };
    *PROPS.write() = shown.walk.props.clone();
    fill(&shown, &shown.walk.state);
    *TURN.write() = turn;
    *SHOWN.write() = Some(shown);
}

fn heard() -> String {
    let Some(shown) = shown_now() else {
        return json!({ "asked": [], "toasts": [] }).to_string();
    };
    let toasts = shown.app.toasts.get();
    let toasts = toasts
        .toasts
        .iter()
        .map(|toast| json!([toast.variant, toast.title, toast.message]));
    json!({ "asked": shown.around.heard.take(), "toasts": toasts.collect::<Vec<_>>() }).to_string()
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
            if let (Some(shown), Ok(state)) = (shown_now(), serde_json::from_str(text)) {
                fill(&shown, &state);
            }
        }),
    );
    offer(
        "answers",
        Box::new(|text| {
            if let (Some(shown), Ok(more)) = (shown_now(), serde_json::from_str::<Answers>(text)) {
                shown.around.answers.borrow_mut().extend(more);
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

/// An Escape that no menu kept for itself reaches the window behind, which closes.
fn hear_escape() -> Rc<Option<Listener>> {
    use wasm_bindgen::JsCast;
    let screens = Screens::here();
    let listener = page::document().map(|document| {
        Listener::bubble(&document, "keydown", move |event| {
            let _screens = screens.enter();
            let key = event.dyn_ref::<web_sys::KeyboardEvent>();
            if key.is_some_and(|key| key.key() == "Escape") {
                tell("escape", Value::Null);
            }
        })
    });
    Rc::new(listener)
}

/// `&theme=light` in the address shows that theme, as in the page of the original.
fn set_theme() {
    let search = page::window().and_then(|window| window.location().search().ok());
    let is_light = search.is_some_and(|search| search.contains("theme=light"));
    if let Some(root) = page::document().and_then(|document| document.document_element()) {
        root.set_class_name(if is_light {
            "theme-light"
        } else {
            "theme-night"
        });
    }
}

#[component]
pub fn Walks() -> Element {
    use_hook(set_theme);
    use_hook(offer);
    use_hook(hear_escape);
    let shown = SHOWN();
    rsx! {
        main { "data-walk": "true",
            for shown in shown {
                div {
                    key: "{shown.turn}",
                    width: "{shown.walk.width.unwrap_or(400.0)}px",
                    margin: "24px",
                    OneWalk { shown: shown.clone() }
                }
            }
        }
    }
}

/// `ui-common`'s example of an app, with the real place of a popover.
#[derive(Default)]
struct Window(Example);

impl common::Outside for Window {
    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        place_popover(trigger, popover, options)
    }

    fn use_link_opener(&self, task_id: Option<&str>) -> common::LinkOpener {
        self.0.use_link_opener(task_id)
    }

    fn pr_state_label(
        &self,
        state: Option<PRState>,
        readiness: Option<PRMergeReadiness>,
    ) -> String {
        self.0.pr_state_label(state, readiness)
    }

    fn pr_merge_readiness_tooltip(
        &self,
        state: Option<PRState>,
        readiness: Option<PRMergeReadiness>,
    ) -> Option<String> {
        self.0.pr_merge_readiness_tooltip(state, readiness)
    }
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown {
        walk,
        around,
        app,
        dictation: (own, chip),
        ..
    } = shown;
    let core = Core::new(around.clone());
    use_core_provider(move || core);
    common::use_outside_provider(|| Rc::new(Window::default()));
    use_outside_provider(move || Rc::new(around));
    use_task_detail_app_provider(move || app.app.clone());
    use_context_provider(|| own);
    use_context_provider(|| chip);
    match walk.draw.as_str() {
        "files" => rsx! {
            ShownFiles {}
        },
        "graph" => rsx! {
            ShownGraph {}
        },
        "rail" => rsx! {
            ShownRail {}
        },
        "history" => rsx! {
            ShownHistory {}
        },
        "bar" => rsx! {
            ShownBar {}
        },
        "next" => rsx! {
            ShownNextStep {}
        },
        "pull-request" => rsx! {
            ShownPullRequest {}
        },
        "skeleton" => rsx! {
            div { style: "height: 300px;", ChangesPanelSkeleton {} }
        },
        "dictation" => rsx! {
            ShownDictation {}
        },
        other => rsx! {
            "There is no {other}"
        },
    }
}

fn bar(props: &Value, on_close: EventHandler<()>) -> Element {
    rsx! {
        CommitSelectionBar {
            short_hash: given::<String>(props, "shortHash"),
            subject: given::<Option<String>>(props, "subject"),
            back_label: given::<String>(props, "backLabel"),
            on_close,
        }
    }
}

fn files_of(value: &Value) -> Shared<Vec<GitDiffFileEntry>> {
    Shared::new(read(value).unwrap_or_default())
}

#[component]
fn ShownFiles() -> Element {
    let props = PROPS();
    let nothing = json!([]);
    let files = use_same(props.get("files").unwrap_or(&nothing), files_of);
    let staged = props.get("stagedFiles").unwrap_or(&Value::Null);
    let staged_files = use_same(staged, |staged| {
        (!staged.is_null()).then(|| files_of(staged))
    });
    let viewed_files = use_same(props.get("viewedFiles").unwrap_or(&nothing), |viewed| {
        Shared::new(read::<IndexSet<String>>(viewed).unwrap_or_default())
    });

    let on_select = use_callback(|SelectedPath { path, group }: SelectedPath| {
        tell("select", json!([path, group]));
        change(json!({ "selectedFile": path, "selectedGroup": group }));
    });
    let on_pick_files = use_callback(|picked: Option<PickedFiles>| {
        let picked =
            picked.map(|PickedFiles { group, paths }| json!({ "group": group, "paths": paths }));
        tell("pick", json!(picked));
        change(json!({ "pickedFiles": picked }));
    });
    let on_toggle_viewed = use_callback(|path: String| {
        tell("viewed", json!(path));
        let mut viewed: Vec<String> = given(&PROPS.peek(), "viewedFiles");
        if viewed.contains(&path) {
            viewed.retain(|other| *other != path);
        } else {
            viewed.push(path);
        }
        change(json!({ "viewedFiles": viewed }));
    });
    let stage = use_callback(|(paths, is_staged)| tell("stage", json!([paths, is_staged])));
    let request_discard = use_callback(|(path, restores_to): (String, DiscardRestoresTo)| {
        let restores_to = match restores_to {
            DiscardRestoresTo::Commit => "commit",
            DiscardRestoresTo::Staged => "staged",
            DiscardRestoresTo::Deleted => "deleted",
        };
        tell("discard", json!([path, restores_to]));
    });
    let on_scope_change = use_callback(|scope| {
        let scope = GitDiffScope::from(scope);
        tell("scope", json!(scope));
        change(json!({ "scope": scope }));
    });
    let on_history = use_callback(
        |SelectedHistoryCommit { path, commit }: SelectedHistoryCommit| {
            tell("history", json!([path, commit.hash]));
        },
    );
    let on_window = use_callback(|path: String| tell("window", json!(path)));
    let on_close = use_callback(|()| {
        tell("close", Value::Null);
        change(json!({ "selection": null }));
    });

    let has = |name: &str| given::<bool>(&props, name);
    let selection = props
        .get("selection")
        .filter(|selection| !selection.is_null());
    let picked = props.get("pickedFiles").filter(|picked| !picked.is_null());
    let picked_files = picked.and_then(|picked| {
        Some(PickedFiles {
            group: read(&picked["group"])?,
            paths: read(&picked["paths"])?,
        })
    });
    let staging = props.get("staging").map(|staging| FileTreeStaging {
        busy: given(staging, "busy"),
        disabled_reason: given(staging, "disabledReason"),
        stage,
        request_discard,
    });
    let selected_group = given::<Option<_>>(&props, "selectedGroup");
    let base_label_kind = given::<Option<_>>(&props, "baseLabelKind");
    let height = given::<Option<f64>>(&props, "height").unwrap_or(420.0);
    rsx! {
        div { style: "height: {height}px;",
            FileTreePanel {
                files,
                staged_files,
                selected_file: given::<Option<String>>(&props, "selectedFile"),
                selected_group: selected_group.unwrap_or(kangentic_shared_types::ChangesFileGroup::Changes),
                on_select,
                picked_files,
                on_pick_files: has("picks").then_some(on_pick_files),
                staging,
                total_insertions: given::<f64>(&props, "totalInsertions"),
                total_deletions: given::<f64>(&props, "totalDeletions"),
                branch_summary: given::<Option<_>>(&props, "branchSummary"),
                show_branch_header: given::<Option<bool>>(&props, "showBranchHeader").unwrap_or(true),
                shows_project_folder: has("showsProjectFolder"),
                selection: selection.map(|selection| bar(selection, on_close)),
                viewed_files,
                on_toggle_viewed,
                scope: given::<Option<GitDiffScope>>(&props, "scope").map(|scope| to_live_scope(Some(scope))),
                on_scope_change: has("hasScope").then_some(on_scope_change),
                base_label: given::<Option<String>>(&props, "baseLabel"),
                base_label_custom: has("baseLabelCustom"),
                base_label_kind: base_label_kind.unwrap_or(GitResolveRefResultOkKind::Branch),
                loaded: given::<Option<bool>>(&props, "loaded").unwrap_or(true),
                worktree_path: given::<Option<String>>(&props, "worktreePath"),
                project_path: given::<Option<String>>(&props, "projectPath"),
                on_select_history_commit: has("hasHistory").then_some(on_history),
                on_open_in_new_window: has("opensWindow").then_some(on_window),
            }
        }
    }
}

fn history_of(value: &Value) -> Option<StaticCommitHistory> {
    let commits: Vec<GitCommitGraphCommit> = read(value.get("commits")?)?;
    Some(StaticCommitHistory {
        commits: Commits::new(commits),
        truncated: given(value, "truncated"),
        web_provider_name: given(value, "webProviderName"),
    })
}

#[component]
fn ShownGraph() -> Element {
    let props = PROPS();
    let task = use_same(&props["task"], |task| read::<Task>(task).map(Shared::new));
    let history = props.get("staticHistory").unwrap_or(&Value::Null);
    let static_history = use_same(history, history_of);
    let height = given::<Option<f64>>(&props, "height").unwrap_or(300.0);
    rsx! {
        div { style: "height: {height}px;",
            if let Some(task) = task {
                CommitGraphPanel {
                    project_path: given::<String>(&props, "projectPath"),
                    worktree_path: given::<Option<String>>(&props, "worktreePath"),
                    base_branch: given::<String>(&props, "baseBranch"),
                    task,
                    on_select_commit: |commit: GitCommitGraphCommit| {
                        tell("commit", json!(commit.hash));
                        change(json!({ "selectedCommit": commit.hash }));
                    },
                    selected_commit: given::<Option<String>>(&props, "selectedCommit"),
                    compact: given::<bool>(&props, "compact"),
                    static_history,
                    on_loaded: |LoadedCommits { commits, truncated }: LoadedCommits| {
                        tell("loaded", json!([commits.len(), truncated]));
                    },
                }
            }
        }
    }
}

/// Opens what is shut, and the other way round.
fn toggle(_: ()) {
    tell("toggle", Value::Null);
    let is_open: bool = given(&PROPS.peek(), "open");
    change(json!({ "open": !is_open }));
}

#[component]
fn ShownRail() -> Element {
    let props = PROPS();
    let body_height = props["bodyHeight"]
        .as_f64()
        .map_or(BodyHeight::Content, BodyHeight::Pixels);
    let has_parts = given::<bool>(&props, "hasParts");
    let rows = given::<Option<f64>>(&props, "rows").unwrap_or(1.0);
    rsx! {
        ChangesRailSection {
            open: given::<bool>(&props, "open"),
            on_toggle: toggle,
            label: rsx! { "Label" },
            test_id_prefix: "rail",
            trailing: has_parts.then(|| rsx! {
                i { "trailing" }
            }),
            actions: has_parts.then(|| rsx! {
                b { "actions" }
            }),
            body_height,
            max_body_height: given::<Option<f64>>(&props, "maxBodyHeight"),
            collapsible: given::<Option<bool>>(&props, "collapsible").unwrap_or(true),
            animate_height: given::<bool>(&props, "animateHeight"),
            div { style: "height: {rows * 20.0}px;", "body" }
        }
    }
}

#[component]
fn ShownHistory() -> Element {
    let props = PROPS();
    rsx! {
        ChangesHistorySection {
            open: given::<bool>(&props, "open"),
            on_toggle: toggle,
            body_height: given::<f64>(&props, "bodyHeight"),
            commit_count: given::<Option<usize>>(&props, "commitCount"),
            truncated: given::<bool>(&props, "truncated"),
            count_scope: if props["countScope"] == "task" { CountScope::Task } else { CountScope::Branch },
            animate_height: given::<bool>(&props, "animateHeight"),
            "body"
        }
    }
}

#[component]
fn ShownBar() -> Element {
    let on_close = use_callback(|()| tell("close", Value::Null));
    bar(&PROPS(), on_close)
}

#[component]
fn ShownNextStep() -> Element {
    let props = PROPS();
    let does = |name: &'static str| move |()| tell(name, Value::Null);
    let (open_commit, push) = (use_callback(does("commit")), use_callback(does("push")));
    let (pull_pull_request, open_create_pull_request) =
        (use_callback(does("pull")), use_callback(does("create")));
    let on_stage = use_callback(|ChangesStageTarget { paths, staged }: ChangesStageTarget| {
        tell("stage", json!({ "paths": paths, "staged": staged }));
    });
    let git = &props["git"];
    let git = GitActions {
        state: given(git, "state"),
        available: GitActionsAvailable::default(),
        next_step: given(git, "nextStep"),
        busy: given(git, "busy"),
        disabled_reason: given(git, "disabledReason"),
        commit_disabled_reason: given(git, "commitDisabledReason"),
        push_disabled_reason: given(git, "pushDisabledReason"),
        pull_disabled_reason: given(git, "pullDisabledReason"),
        push_tip: given(git, "pushTip"),
        pull_tip: given(git, "pullTip"),
        create_pull_request_disabled_reason: given(git, "createPullRequestDisabledReason"),
        open_commit,
        push,
        pull_pull_request,
        open_create_pull_request,
        dialogs: None,
    };
    let staging = props.get("staging").map(|staging| ChangesNextStepStaging {
        target: staging
            .get("target")
            .filter(|target| !target.is_null())
            .map(|target| ChangesStageTarget {
                paths: given(target, "paths"),
                staged: given(target, "staged"),
            }),
        staged_count: given(staging, "stagedCount"),
        changed_count: given(staging, "changedCount"),
        busy: given(staging, "busy"),
        disabled_reason: given(staging, "disabledReason"),
        on_stage,
    });
    rsx! {
        ChangesNextStep { git, staging }
    }
}

#[component]
fn ShownPullRequest() -> Element {
    let props = PROPS();
    let Some(task) = read::<Task>(&props["task"]) else {
        return VNode::empty();
    };
    rsx! {
        ChangesPullRequestSection {
            task,
            checks: given::<Option<PRChecks>>(&props, "checks"),
            open: given::<bool>(&props, "open"),
            on_toggle: toggle,
            sending: given::<bool>(&props, "sending"),
            on_send: |()| tell("send", Value::Null),
        }
    }
}

#[component]
fn ShownDictation() -> Element {
    let props = PROPS();
    let chip = use_context::<ChipPositionPage<BrowserPage>>();
    let registration = use_hook(|| Rc::new(RefCell::new(None)));
    let keep = Rc::clone(&registration);
    let [left, top, wide] = ["left", "top", "wide"].map(|name| given::<f64>(&props, name));
    let place = |top: f64, height: f64| {
        format!(
            "position: fixed; left: {left}px; top: {top}px; width: {wide}px; height: {height}px;"
        )
    };
    rsx! {
        input { "data-testid": "field", style: place(top, 30.0) }
        div {
            "data-testid": "rich",
            contenteditable: "true",
            style: place(top + 60.0, 30.0),
            "text"
        }
        div {
            "data-testid": "pane",
            style: place(top + 120.0, 200.0),
            onmounted: move |_| {
                let pane = chip.page.query("[data-testid=\"pane\"]");
                keep.replace(Some(chip.terminals.register(Some("a"), pane)));
            },
        }
        WindowDictation::<BrowserPage> {}
    }
}
