//! What `../original/walk.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::future::ready;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use js_sys::{Date, Object, Promise, Reflect};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{AgentDetectionInfo, AppConfigAutomation, TaskRunMode};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::outside::{
    DescriptionMentions, DescriptionMentionsOptions, KeybindingOptions, Outside,
    SuggestionMenuOptions, SuggestionMenuState, use_outside_provider,
};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_common::page;
use kangentic_ui_dialogs::add_project_dialogs::AddProjectDialogs;
use kangentic_ui_dialogs::advanced_overrides_section::AdvancedOverridesSection;
use kangentic_ui_dialogs::branch_picker::{BranchPicker, BranchPickerVariant};
use kangentic_ui_dialogs::combobox::{Combobox, ComboboxOption, PlaceholderVariant};
use kangentic_ui_dialogs::description_limit_note::DescriptionLimitNote;
use kangentic_ui_dialogs::font_combobox::FontCombobox;
use kangentic_ui_dialogs::icon_picker_dialog::IconPickerDialog;
use kangentic_ui_dialogs::leftover_processes_dialog::LeftoverProcessesDialog;
use kangentic_ui_dialogs::model_combobox::ModelCombobox;
use kangentic_ui_dialogs::new_task_dialog::{NewTaskDialog, NewTaskWorkflow, use_close_form};
use kangentic_ui_dialogs::project_path_missing_dialog::ProjectPathMissingDialog;
use kangentic_ui_dialogs::task_branch_row::TaskBranchRow;
use kangentic_ui_dialogs::task_changes_dialog::TaskChangesDialog;
use kangentic_ui_dialogs::workflow_task_form::WorkflowTaskInitial;
use kangentic_ui_dialogs::worktree_placement_control::{
    WorktreePlacement, WorktreePlacementControl,
};
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{GLOBE, INFO};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant as ShownVariant};
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;

use crate::outside::Example;
use shared::FakeApp;

// Its `ReportedError` has these, and the styles are made for what `src` and `examples` name:
// py-px leading-[18px] [overflow-wrap:anywhere]
#[expect(
    clippy::unwrap_used,
    reason = "the app of the tests, where data that does not read stops the page"
)]
#[path = "../../tests/shared/mod.rs"]
mod shared;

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

#[derive(Clone)]
struct Shown {
    walk: Walk,
    app: FakeApp,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);
/// Whether the form of a new task is open.
static IS_OPEN: GlobalSignal<bool> = Signal::global(|| true);

/// A property of the original, or its default when the walk leaves it out.
fn given<T: DeserializeOwned + Default>(props: &Value, name: &str) -> T {
    let Some(value) = props.get(name) else {
        return T::default();
    };
    serde_json::from_value(value.clone()).unwrap_or_else(|error| {
        tracing::error!(%error, name, "a property could not be read");
        T::default()
    })
}

fn rows<Row: DeserializeOwned>(state: &Value, name: &str) -> Shared<Vec<Shared<Row>>> {
    let rows: Vec<Row> = given(state, name);
    Shared::new(rows.into_iter().map(Shared::new).collect())
}

/// Puts what a walk says the stores hold in them, and leaves the rest as it is.
fn fill(app: &FakeApp, state: &Value) {
    let has = |name: &str| state.get(name).is_some();
    let stores = &app.app;
    stores.projects.set(|projects| {
        if has("project") {
            projects.current_project = given::<Option<_>>(state, "project").map(Shared::new);
        }
        if has("projects") {
            projects.projects = rows(state, "projects");
        }
        if has("groups") {
            projects.groups = rows(state, "groups");
        }
        if has("missingPathProject") {
            projects.missing_path_project =
                given::<Option<_>>(state, "missingPathProject").map(Shared::new);
        }
    });
    stores.board.set(|board| {
        if has("swimlanes") {
            board.swimlanes = rows(state, "swimlanes");
        }
        if has("boardProfiles") {
            board.board_profiles = Shared::new(given(state, "boardProfiles"));
        }
        if has("boardManagerOpen") {
            board.board_manager_open = given(state, "boardManagerOpen");
        }
    });
    stores.configs.set(|configs| {
        if has("agentList") {
            configs.agent_list = Shared::new(given(state, "agentList"));
        }
        let mut config = (*configs.config).clone();
        if has("worktreesEnabled") {
            config.git.worktrees_enabled = given(state, "worktreesEnabled");
        }
        if has("defaultBaseBranch") {
            config.git.default_base_branch = given(state, "defaultBaseBranch");
        }
        if has("execution") {
            config.agent.execution = given(state, "execution");
        }
        let mode = state.get("permissionMode").cloned();
        if let Some(Ok(mode)) = mode.map(serde_json::from_value) {
            config.agent.permission_mode = mode;
        }
        configs.config = Shared::new(config);
        configs.global_config = configs.config.clone();
    });
    stores.hosts.set(|ssh| {
        if has("hosts") {
            ssh.hosts = Shared::new(given(state, "hosts"));
        }
        match state.get("addProject") {
            Some(Value::String(kind)) if kind == "chooser" => ssh.open_add_project_chooser(None),
            Some(Value::String(_)) => ssh.close_add_project_dialog(),
            Some(remote) => {
                ssh.open_add_remote_project(
                    &given::<String>(remote, "hostId"),
                    given(remote, "groupId"),
                );
            }
            None => {}
        }
    });
    if has("open") {
        *IS_OPEN.write() = given(state, "open");
    }
    if has("working") {
        app.elsewhere.is_agent_working.set(given(state, "working"));
    }
    stores.leftovers.set(|leftovers| {
        let report = state.get("report").cloned().map(serde_json::from_value);
        if let Some(Ok(report)) = report {
            drop(leftovers.add_report(report, None));
        }
        if let Some(id) = given::<Option<String>>(state, "openReport") {
            leftovers.open_report(&id);
        }
    });
}

/// By the page's own timer, which `walk.ts` runs.
async fn after(milliseconds: i32) {
    let waited = Promise::new(&mut |resolve, _| {
        if let Some(window) = page::window() {
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(waited).await;
}

fn answer(app: &FakeApp, answers: Answers) {
    for (name, given) in answers {
        app.window.waits.borrow_mut().remove(&name);
        if let Some(milliseconds) = given.after {
            let wait: shared::Wait = Rc::new(move || Box::pin(after(milliseconds)));
            app.window.waits.borrow_mut().insert(name.clone(), wait);
        }
        match given.says {
            Says::Ok { ok } => app.window.answer(name, ok),
            Says::Error { error } => app.window.fail(name, &error),
        }
    }
}

fn show(walk: Option<Walk>) {
    let Some(walk) = walk else {
        SHOWN.write().take();
        return;
    };
    let screens = Screens::here();
    let app = FakeApp::new(Box::new(move |work| screens.spawn(work)));
    app.elsewhere
        .now
        .set(Date::parse("2026-11-02T09:05:00.000Z"));
    app.app.workflows.set(|workflows| {
        workflows.selected_workflow_id = Some("w".to_owned());
    });
    answer(&app, walk.answers.clone());
    fill(&app, &walk.state);
    *IS_OPEN.write() = true;
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown { walk, app, turn });
}

/// The app of the walk that shows.
fn shown_app() -> Option<FakeApp> {
    SHOWN.peek().as_ref().map(|shown| shown.app.clone())
}

fn heard() -> String {
    let Some(app) = shown_app() else {
        return json!({ "asked": [], "toasts": [], "settings": [false, false] }).to_string();
    };
    let settings = [
        app.app.configs.get().settings_open,
        app.app.board.get().board_manager_open,
    ];
    json!({ "asked": app.asked(), "toasts": app.shown_toasts(), "settings": settings }).to_string()
}

/// Puts the stage where `walk.ts` finds it: `window.stage`.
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
            if let (Some(app), Ok(state)) = (shown_app(), serde_json::from_str(text)) {
                fill(&app, &state);
                // Whether an agent works is no store here.
                kangentic_ui_kit::redraw_everything();
            }
        }),
    );
    offer(
        "answers",
        Box::new(|text| {
            if let (Some(app), Ok(answers)) = (shown_app(), serde_json::from_str(text)) {
                answer(&app, answers);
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

/// What is around the dialogs: that of `ui-common`'s own pages, with what the stores of the walk hold.
struct Around {
    example: Example,
    app: FakeApp,
    reported: RefCell<HashSet<(&'static str, &'static str)>>,
}

impl Outside for Around {
    fn overlay_gate(&self) -> OverlayGate {
        self.example.overlay_gate()
    }

    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        self.example.use_keybinding(action_id, options, handle);
    }

    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        self.example.icon_catalog()
    }

    fn use_spinner_wait(&self) -> bool {
        self.example.use_spinner_wait()
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        self.example.place_popover(trigger, popover, options)
    }

    fn use_suggestion_menu(&self, options: SuggestionMenuOptions) -> SuggestionMenuState {
        self.example.use_suggestion_menu(options)
    }

    fn use_description_mentions(&self, options: DescriptionMentionsOptions) -> DescriptionMentions {
        self.example.use_description_mentions(options)
    }

    fn input_class(&self) -> &'static str {
        self.example.input_class()
    }

    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        self.app.app.configs.get().agent_list.to_vec()
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.app.app.configs.get().global_config.automation.clone()
    }

    fn current_project_id(&self) -> Option<String> {
        HooksWindow::current_project_id(&*self.app.window)
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        _: &CaughtError,
    ) {
        // The app sends one of a kind in a run.
        if self.reported.borrow_mut().insert((area, operation)) {
            let asked = &self.app.window.asked;
            asked
                .borrow_mut()
                .push(("report", json!([area, operation])));
        }
    }

    fn add_toast(&self, toast: TimedToastInput) {
        let message = toast.message.unwrap_or_default();
        // Two crates have these kinds, each its own.
        let variant = match toast.variant {
            ShownVariant::Info => ToastVariant::Info,
            ShownVariant::Warning => ToastVariant::Warning,
            ShownVariant::Error => ToastVariant::Error,
        };
        self.app
            .toasts
            .add_toast(NewToast::timed(variant, toast.title, message));
    }

    fn info_tip(&self, label: &str, text: &str) -> Element {
        let name = format!("About {label}");
        rsx! {
            Tooltip {
                label: text,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        "aria-label": name.clone(),
                        class: "flex flex-shrink-0 rounded text-fg-faint hover:text-fg-tertiary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent cursor-help",
                        ..tip,
                        Icon { icon: INFO, size: 13.0 }
                    }
                },
            }
        }
    }
}

#[component]
pub fn Walks() -> Element {
    use_hook(offer);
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

#[derive(Clone, Copy, PartialEq)]
struct Told(Callback<(&'static str, Value)>);

/// Keeps the value its field changes, as the screen around it does, and tells of each change.
fn use_kept<T: Clone + Into<Value> + 'static>(
    name: &'static str,
    first: T,
) -> (T, EventHandler<T>) {
    let told = use_context::<Told>().0;
    let mut value = use_signal(|| first);
    let change = use_callback(move |next: T| {
        told.call((name, next.clone().into()));
        value.set(next);
    });
    (value(), change)
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown { walk, app, .. } = shown;
    use_outside_provider(|| {
        Rc::new(Around {
            example: Example::default(),
            app: app.clone(),
            reported: RefCell::default(),
        })
    });
    use_core_provider(|| Core::new(FakeCore::default()));
    app.provide();
    let window = app.window.clone();
    let told = use_callback(move |(name, value): (&'static str, Value)| {
        window
            .asked
            .borrow_mut()
            .push(("told", json!([name, value])));
    });
    use_context_provider(|| Told(told));
    let props = walk.props;
    match walk.draw.as_str() {
        "combobox" => rsx! {
            ShownCombobox { walked: props }
        },
        "font" => rsx! {
            ShownFont { walked: props }
        },
        "model" => rsx! {
            ShownModel { walked: props }
        },
        "icons" => rsx! {
            ShownIcons { walked: props }
        },
        "branch" => rsx! {
            ShownBranch { walked: props }
        },
        "branch-row" => rsx! {
            ShownBranchRow { walked: props }
        },
        "placement" => rsx! {
            ShownPlacement { walked: props }
        },
        "run" => rsx! {
            ShownRun { walked: props }
        },
        "limit" => rsx! {
            DescriptionLimitNote { overage: given::<i64>(&props, "overage") }
        },
        "leftover" => rsx! {
            LeftoverProcessesDialog {}
        },
        "missing" => rsx! {
            ProjectPathMissingDialog {}
        },
        "add-project" => rsx! {
            AddProjectDialogs {}
        },
        "changes" => rsx! {
            TaskChangesDialog {
                task: shared::task(&props["task"]),
                onclose: move |()| told.call(("close", Value::Null)),
            }
        },
        "new-task" => rsx! {
            ShownNewTask { walked: props }
        },
        other => rsx! {
            "There is no {other}"
        },
    }
}

fn placeholder_variant(props: &Value) -> PlaceholderVariant {
    match given::<String>(props, "placeholderVariant").as_str() {
        "muted" => PlaceholderVariant::Muted,
        _ => PlaceholderVariant::Resolved,
    }
}

#[component]
fn ShownCombobox(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let (value, onchange) = use_kept("change", given::<String>(&walked, "value"));
    let options: Vec<Value> = given(&walked, "options");
    let options = options.iter().map(|option| ComboboxOption {
        value: given(option, "value"),
        label: given(option, "label"),
        detail: given(option, "detail"),
    });
    rsx! {
        Combobox {
            value,
            onchange,
            options: options.collect::<Vec<_>>(),
            placeholder: given::<Option<String>>(&walked, "placeholder"),
            class: given::<String>(&walked, "className"),
            onopen: move |()| told.call(("open", Value::Null)),
            allow_clear: given::<Option<bool>>(&walked, "allowClear").unwrap_or(true),
            disabled: given::<bool>(&walked, "disabled"),
            placeholder_variant: placeholder_variant(&walked),
            leading_icon: given::<bool>(&walked, "hasIcon").then(|| rsx! {
                Icon { icon: GLOBE, size: 14.0 }
            }),
        }
    }
}

#[component]
fn ShownFont(walked: Value) -> Element {
    let (value, onchange) = use_kept("change", given::<String>(&walked, "value"));
    rsx! {
        FontCombobox { value, onchange, fonts: given::<Vec<String>>(&walked, "fonts") }
    }
}

#[component]
fn ShownModel(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let (value, onchange) = use_kept("change", given::<String>(&walked, "value"));
    rsx! {
        ModelCombobox {
            value,
            onchange,
            available_models: given::<Vec<String>>(&walked, "availableModels"),
            placeholder: given::<Option<String>>(&walked, "placeholder"),
            onopen: move |()| told.call(("open", Value::Null)),
            context_windows: given::<IndexMap<_, _>>(&walked, "contextWindows"),
            model_display_names: given::<IndexMap<_, _>>(&walked, "modelDisplayNames"),
            model_aliases: given::<Vec<_>>(&walked, "modelAliases"),
            placeholder_variant: placeholder_variant(&walked),
        }
    }
}

#[component]
fn ShownIcons(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let (selected_icon, onselect) =
        use_kept("select", given::<Option<String>>(&walked, "selectedIcon"));
    let accent = given::<Option<String>>(&walked, "accentColor");
    rsx! {
        IconPickerDialog {
            onclose: move |()| told.call(("close", Value::Null)),
            onselect,
            selected_icon,
            accent_color: accent.unwrap_or_else(|| "#3b82f6".to_owned()),
            used_icons: given::<HashSet<String>>(&walked, "usedIcons"),
            hide_none: given::<bool>(&walked, "hideNone"),
        }
    }
}

#[component]
fn ShownBranch(walked: Value) -> Element {
    let (value, onchange) = use_kept("change", given::<String>(&walked, "value"));
    let (open, onopenchange) = use_kept("open", false);
    let anchor = page::use_element_ref();
    let default_branch: String = given(&walked, "defaultBranch");
    if given(&walked, "isAnchored") {
        let keep = anchor.clone();
        return rsx! {
            button {
                r#type: "button",
                "data-testid": "anchor",
                onmounted: move |event| keep.keep(&event),
                onclick: move |_| onopenchange.call(!open),
                "Anchor"
            }
            BranchPicker {
                value,
                default_branch,
                onchange,
                open,
                onopenchange,
                hide_trigger: true,
                anchor,
            }
        };
    }
    let variant = match given::<String>(&walked, "variant").as_str() {
        "input" => BranchPickerVariant::Input,
        "segment" => BranchPickerVariant::Segment,
        "subtitle" => BranchPickerVariant::Subtitle,
        _ => BranchPickerVariant::Chip,
    };
    rsx! {
        BranchPicker {
            value,
            default_branch,
            onchange,
            variant,
            project_id: given::<Option<String>>(&walked, "projectId"),
            accepts_typed_ref: given::<bool>(&walked, "acceptsTypedRef"),
        }
    }
}

#[component]
fn ShownBranchRow(walked: Value) -> Element {
    let (custom_branch_name, set_name) =
        use_kept("name", given::<String>(&walked, "customBranchName"));
    let (base_branch, set_base_branch) = use_kept("base", given::<String>(&walked, "baseBranch"));
    let (effective_worktree, set_use_worktree) =
        use_kept("worktree", given::<bool>(&walked, "effectiveWorktree"));
    let hint = given::<Option<String>>(&walked, "branchHint");
    rsx! {
        TaskBranchRow {
            custom_branch_name,
            set_custom_branch_name: given::<bool>(&walked, "isEditable").then_some(set_name),
            fixed_branch_name: given::<Option<String>>(&walked, "fixedBranchName"),
            branch_placeholder: given::<Option<String>>(&walked, "branchPlaceholder"),
            branch_hint: hint.map(|hint| rsx! {
                {hint}
            }),
            base_branch,
            set_base_branch,
            default_base_branch: given::<String>(&walked, "defaultBaseBranch"),
            effective_worktree,
            set_use_worktree,
            worktree_blocker: given::<Option<_>>(&walked, "worktreeBlocker"),
        }
    }
}

#[component]
fn ShownPlacement(walked: Value) -> Element {
    let (value, set_value) = use_kept("change", given::<String>(&walked, "value"));
    rsx! {
        WorktreePlacementControl {
            value: if value == "project" { WorktreePlacement::Project } else { WorktreePlacement::Worktree },
            onchange: move |next| {
                let next = match next {
                    WorktreePlacement::Project => "project",
                    WorktreePlacement::Worktree => "worktree",
                };
                set_value.call(next.to_owned());
            },
            blocked_reason: given::<Option<String>>(&walked, "blockedReason"),
        }
    }
}

#[component]
fn ShownRun(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let mut run_mode = use_signal(|| {
        given::<Option<TaskRunMode>>(&walked, "runMode").unwrap_or(TaskRunMode::ColumnSettings)
    });
    let (agent_override, set_agent_override) = use_kept("agent", String::new());
    let (model_override, set_model_override) = use_kept("model", String::new());
    let (effort_override, set_effort_override) = use_kept("effort", String::new());
    let (permission_override, set_permission_override) = use_kept("permission", String::new());
    let (profile_id, set_profile_id) = use_kept("profile", None::<String>);
    rsx! {
        AdvancedOverridesSection {
            swimlane_id: "lane",
            run_mode: run_mode(),
            set_run_mode: move |next| {
                told.call(("mode", json!(next)));
                run_mode.set(next);
            },
            agent_override,
            set_agent_override,
            model_override,
            set_model_override,
            effort_override,
            set_effort_override,
            permission_override,
            set_permission_override,
            profile_id,
            set_profile_id,
        }
    }
}

/// The planned task a walk opens the form with.
fn initial(planned: &Value) -> Option<WorkflowTaskInitial> {
    let row = planned.get("initial")?;
    Some(WorkflowTaskInitial {
        title: given(row, "title"),
        description: given(row, "description"),
        labels: given(row, "labels"),
        priority: given::<Option<_>>(row, "priority").unwrap_or_else(|| 0.into()),
        project_id: given(row, "project_id"),
        board_id: given(row, "board_id"),
        existing_task_id: given(row, "existing_task_id"),
        run_settings: serde_json::from_value(row.clone()).ok()?,
    })
}

#[component]
fn ShownNewTask(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let onclose = use_close_form(move || {
        told.call(("close", Value::Null));
        *IS_OPEN.write() = false;
    });
    let saves = walked["workflow"]["saves"] == json!(true);
    let onsubmit = use_callback(move |input| -> LocalBoxFuture<'static, bool> {
        told.call(("submit", json!(input)));
        Box::pin(ready(saves))
    });
    if !IS_OPEN() {
        return VNode::empty();
    }
    let workflow = walked.get("workflow").map(|planned| NewTaskWorkflow {
        title: given(planned, "title"),
        submit_label: given(planned, "submitLabel"),
        initial: initial(planned),
        home_project_id: given(planned, "homeProjectId"),
        onsubmit,
    });
    rsx! {
        NewTaskDialog {
            swimlane_id: "lane",
            onclose,
            workflow,
        }
    }
}
