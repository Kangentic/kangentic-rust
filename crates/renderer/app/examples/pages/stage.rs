//! What `scripts/port-walk.ts` plays on, made of the port's hooks: the stage of `../original/main.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Array, Function, Object, Reflect};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::Project;
use kangentic_ui_app::browser_page::BrowserPage;
use kangentic_ui_app::hooks::use_popover_position::place_popover;
use kangentic_ui_app::hooks::use_portaled_menu_dismiss::use_portaled_menu_dismiss;
use kangentic_ui_app::hooks::use_project_relocation::use_project_relocation;
use kangentic_ui_app::hooks::use_search_palette::use_search_palette;
use kangentic_ui_app::hooks::use_sidebar_resize::use_sidebar_resize;
use kangentic_ui_app::hooks::use_suggestion_menu::use_suggestion_menu;
use kangentic_ui_app::hooks::use_task_split_resize::use_task_split_resize;
use kangentic_ui_app::hooks::use_terminal_file_drop::{DropTarget, use_terminal_file_drop};
use kangentic_ui_app::use_terminal_presses;
use kangentic_ui_common::outside::{
    KeybindingOptions, Outside, SuggestionMenuOptions, SuggestionMenuState, use_outside_provider,
};
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverHorizontal, PopoverMode, PopoverOptions, PopoverPlacement, PopoverStrategy,
    PopoverVertical, PreferRight, use_popover_position,
};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant as ShownVariant};
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::app::{Answers, WalkedApp};
use crate::outside::Example;
use crate::terminal::ShownTerminal;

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
    app: WalkedApp,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);
/// What a walk makes the drawn hook do, for a hook that gives functions to its screen.
pub static ACTS: GlobalSignal<Option<Callback<(String, Value)>>> = Signal::global(|| None);

/// A value of the walk, or `None` when it leaves it out.
pub fn read<T: DeserializeOwned>(of: &Value, name: &str) -> Option<T> {
    serde_json::from_value(of.get(name)?.clone())
        .inspect_err(|error| tracing::error!(%error, name, "a value of a walk could not be read"))
        .ok()
}

pub fn given<T: DeserializeOwned + Default>(of: &Value, name: &str) -> T {
    read(of, name).unwrap_or_default()
}

/// Puts what a walk says the stores hold in them, and leaves the rest as it is.
fn fill(app: &WalkedApp, state: &Value) {
    let stores = &app.window.stores;
    if let Some(tasks) = read(state, "tasks") {
        stores.board.set(|board| board.tasks = tasks);
    }
    stores.replica.set(|sessions| {
        if let Some(rows) = read(state, "sessions") {
            sessions.sessions = rows;
        }
        if let Some(activity) = read(state, "sessionActivity") {
            sessions.session_activity = activity;
        }
        if let Some(ratios) = read(state, "dividerRatio") {
            sessions.divider_ratio = ratios;
        }
    });
    stores.configs.set(|configs| {
        if let Some(is_open) = read(state, "settingsOpen") {
            configs.settings_open = is_open;
        }
        let mut config = (*configs.config).clone();
        if let Some(sidebar) = read(state, "sidebar") {
            config.sidebar = sidebar;
        }
        if let Some(is_visible) = read(state, "sidebarVisible") {
            config.sidebar_visible = is_visible;
        }
        if let Some(terminal) = read(state, "terminal") {
            config.terminal = terminal;
        }
        configs.config = Shared::new(config);
        configs.global_config = configs.config.clone();
    });
    if let Some((method, values)) = read::<(String, Vec<Value>)>(state, "push") {
        app.main.push(&method, values);
    }
    for (session_id, text) in given::<Vec<(String, String)>>(state, "prints") {
        app.main.print(&session_id, &text);
    }
    if let Some((name, value)) = read(state, "act") {
        let act = *ACTS.peek();
        if let Some(act) = act {
            act.call((name, value));
        }
    }
    if let Some(event) = read::<Fired>(state, "fire") {
        fire(&event).unwrap_or_else(|error| tracing::error!(?error, "an event could not be made"));
    }
}

/// An event of the browser that `scripts/port-walk.ts` has no step for, such as a key as an old library reads it.
#[derive(Deserialize)]
struct Fired {
    /// `KeyboardEvent`
    kind: String,
    /// `keydown`
    r#type: String,
    /// A selector, or nothing for the window.
    on: Option<String>,
    #[serde(default)]
    init: serde_json::Map<String, Value>,
    /// It carries a file of this name.
    file: Option<String>,
}

fn fire(event: &Fired) -> Result<(), JsValue> {
    let window = page::window().ok_or("no window")?;
    let init = Object::new();
    for (name, value) in &event.init {
        let value = match value {
            Value::Bool(value) => (*value).into(),
            Value::Number(value) => value.as_f64().into(),
            other => other.as_str().into(),
        };
        Reflect::set(&init, &name.into(), &value)?;
    }
    let make = |name: &str, given: &Array| {
        let kind: Function = Reflect::get(&window, &name.into())?.dyn_into()?;
        Reflect::construct(&kind, given)
    };
    if let Some(name) = &event.file {
        let carried = make("DataTransfer", &Array::new())?;
        let file = make(
            "File",
            &Array::of2(&Array::of1(&"text".into()), &name.into()),
        )?;
        let items = Reflect::get(&carried, &"items".into())?;
        let add: Function = Reflect::get(&items, &"add".into())?.dyn_into()?;
        add.call1(&items, &file)?;
        Reflect::set(&init, &"dataTransfer".into(), &carried)?;
    }
    let made = make(
        &event.kind,
        &Array::of2(&event.r#type.as_str().into(), &init),
    )?;
    let made: web_sys::Event = made.dyn_into()?;
    let on = match &event.on {
        Some(selector) => page::document()
            .and_then(|document| document.query_selector(selector).ok().flatten())
            .map(web_sys::EventTarget::from),
        None => Some(window.into()),
    };
    on.ok_or("nothing hears it")?.dispatch_event(&made)?;
    Ok(())
}

fn show(walk: Option<Walk>) {
    ACTS.write().take();
    let Some(walk) = walk else {
        SHOWN.write().take();
        return;
    };
    let app = WalkedApp::new(Screens::here());
    app.main.answer(walk.answers.clone());
    fill(&app, &walk.state);
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown { walk, app, turn });
}

/// The app of the walk that shows.
fn shown_app() -> Option<WalkedApp> {
    SHOWN.peek().as_ref().map(|shown| shown.app.clone())
}

fn heard() -> String {
    let Some(app) = shown_app() else {
        return json!({ "asked": [], "toasts": [] }).to_string();
    };
    let asked = app.main.heard.take();
    let toasts = app.window.stores.toasts.store().get();
    let toasts = toasts.toasts.iter();
    let toasts: Vec<Value> = toasts
        .map(|toast| json!([toast.variant, toast.title, toast.message]))
        .collect();
    json!({ "asked": asked, "toasts": toasts }).to_string()
}

/// The time in both pages.
fn hold_the_clock() {
    let now = Function::new_no_args("return Date.parse('2026-11-02T09:05:00.000Z')");
    let date = page::window().and_then(|window| Reflect::get(&window, &"Date".into()).ok());
    if let Some(date) = date {
        let _ = Reflect::set(&date, &"now".into(), &now);
    }
    tracing::info!(now = BrowserPage.now(), "the time of every walk");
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

/// Puts the stage where the walks find it: `window.stage`.
fn offer() {
    hold_the_clock();
    set_theme();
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
            }
        }),
    );
    offer(
        "answers",
        Box::new(|text| {
            if let (Some(app), Ok(answers)) = (shown_app(), serde_json::from_str(text)) {
                app.main.answer(answers);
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

/// What is around the hooks: that of `ui-common`'s own pages, with this crate's popovers and the walk's stores.
struct Around {
    example: Example,
    app: WalkedApp,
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
        place_popover(trigger, popover, options)
    }

    fn use_suggestion_menu(&self, options: SuggestionMenuOptions) -> SuggestionMenuState {
        use_suggestion_menu(options)
    }

    fn input_class(&self) -> &'static str {
        self.example.input_class()
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        _: &CaughtError,
    ) {
        self.app.main.note("report", json!([area, operation]));
    }

    fn add_toast(&self, toast: TimedToastInput) {
        let message = toast.message.unwrap_or_default();
        // Two crates have these kinds, each its own.
        let variant = match toast.variant {
            ShownVariant::Info => ToastVariant::Info,
            ShownVariant::Warning => ToastVariant::Warning,
            ShownVariant::Error => ToastVariant::Error,
        };
        let toast = NewToast::timed(variant, toast.title, message);
        self.app.window.stores.toasts.add_toast(toast);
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
pub struct Told(pub Callback<(&'static str, Value)>);

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown { walk, app, .. } = shown;
    use_outside_provider(|| {
        Rc::new(Around {
            example: Example::default(),
            app: app.clone(),
        })
    });
    use_core_provider(|| Core::new(FakeCore::default()));
    use_context_provider(|| Shortcuts {
        config: app.window.stores.configs.store().clone(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    // Not through the providers of the crate, which keep one app for the window. Each walk has its own.
    use_context_provider(|| app.frame.clone());
    use_context_provider(|| app.terminals.clone());
    use_terminal_presses(&app.terminals);
    use_context_provider(|| Rc::clone(&app.inits));
    let main = Rc::clone(&app.main);
    let told = use_callback(move |(name, value): (&'static str, Value)| {
        main.note("told", json!([name, value]));
    });
    use_context_provider(|| Told(told));
    let walked = walk.props;
    match walk.draw.as_str() {
        "menu" => rsx! {
            ShownMenu {}
        },
        "popover" => rsx! {
            ShownPopover { walked }
        },
        "suggestions" => rsx! {
            ShownSuggestions { walked }
        },
        "sidebar" => rsx! {
            ShownSidebar { app: Same(app) }
        },
        "split" => rsx! {
            ShownSplit {}
        },
        "palette" => rsx! {
            ShownPalette { walked }
        },
        "relocate" => rsx! {
            ShownRelocation { walked }
        },
        "drop" => rsx! {
            ShownDrop { walked }
        },
        "terminal" => rsx! {
            ShownTerminal { walked, app: Same(app) }
        },
        other => rsx! {
            "There is no {other}"
        },
    }
}

/// The app of a walk as a property. It is the same one for as long as the walk stands.
#[derive(Clone)]
pub struct Same(pub WalkedApp);

impl PartialEq for Same {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0.main, &other.0.main)
    }
}

const MENU: &str = "fixed min-w-[170px] bg-surface-raised border border-edge-input rounded-md shadow-xl z-[2147483646] py-1";
const FLYOUT: &str = "absolute min-w-[150px] bg-surface-raised border border-edge-input rounded-md shadow-xl z-50 py-1";

#[component]
fn ShownMenu() -> Element {
    let told = use_context::<Told>().0;
    let mut open = use_signal(|| false);
    let (trigger, menu) = (use_element_ref(), use_element_ref());
    let onclose = use_callback(move |()| {
        told.call(("close", Value::Null));
        open.set(false);
    });
    use_portaled_menu_dismiss(open(), onclose, &trigger, &menu);
    use_popover_position(&trigger, &menu, open(), PopoverOptions::FIXED);
    let keep = trigger.clone();
    rsx! {
        button {
            r#type: "button",
            "data-testid": "trigger",
            onmounted: move |event| keep.keep(&event),
            onclick: move |_| open.toggle(),
            span { "data-testid": "inside-trigger", "Menu" }
        }
        input { r#type: "text", "data-testid": "outside" }
        div {
            "data-testid": "around",
            onkeydown: move |event| told.call(("key", event.key().to_string().into())),
            OverlayPopover {
                open: open(),
                popover: menu,
                portal: true,
                class: MENU,
                "data-testid": "menu",
                button {
                    r#type: "button",
                    "data-testid": "row",
                    onclick: move |_| told.call(("row", Value::Null)),
                    "Rename"
                }
            }
        }
    }
}

fn options_of(walked: &Value) -> PopoverOptions {
    let usual = PopoverOptions::default();
    let text = |name: &str| given::<String>(walked, name);
    PopoverOptions {
        mode: if text("mode") == "flyout" {
            PopoverMode::Flyout
        } else {
            PopoverMode::Dropdown
        },
        viewport_padding: read(walked, "viewportPadding").unwrap_or(usual.viewport_padding),
        prefer_right: match walked.get("preferRight") {
            Some(Value::Bool(true)) => PreferRight::Yes,
            Some(Value::Bool(false)) => PreferRight::No,
            _ => PreferRight::Auto,
        },
        prefer_vertical: match text("preferVertical").as_str() {
            "above" => PopoverVertical::Above,
            _ => PopoverVertical::Below,
        },
        strategy: match text("strategy").as_str() {
            "fixed" => PopoverStrategy::Fixed,
            _ => PopoverStrategy::Absolute,
        },
        match_trigger_width: given(walked, "matchTriggerWidth"),
    }
}

/// A trigger at a place of the window, and a popover of a size.
#[component]
fn ShownPopover(walked: Value) -> Element {
    let mut open = use_signal(|| false);
    let (trigger, popover) = (use_element_ref(), use_element_ref());
    let options = options_of(&walked);
    let placement = use_popover_position(&trigger, &popover, open(), options);
    let (x, y): (f64, f64) = given(&walked, "at");
    let (width, height): (f64, f64) = given(&walked, "size");
    let trigger_width: f64 = read(&walked, "triggerWidth").unwrap_or(120.0);
    let is_fixed =
        options.strategy == PopoverStrategy::Fixed && options.mode == PopoverMode::Dropdown;
    let vertical = match placement.vertical {
        PopoverVertical::Above => "above",
        PopoverVertical::Below => "below",
    };
    let horizontal = match placement.horizontal {
        PopoverHorizontal::Left => "left",
        PopoverHorizontal::Right => "right",
    };
    let keep = trigger.clone();
    rsx! {
        div { position: "fixed", left: "{x}px", top: "{y}px",
            button {
                r#type: "button",
                "data-testid": "trigger",
                width: "{trigger_width}px",
                onmounted: move |event| keep.keep(&event),
                onclick: move |_| open.toggle(),
                "Open"
            }
            OverlayPopover {
                open: open(),
                popover,
                portal: is_fixed,
                class: if is_fixed { MENU } else { FLYOUT },
                "data-testid": "popover",
                div { width: "{width}px", height: "{height}px", "{vertical} {horizontal}" }
            }
        }
    }
}

#[component]
fn ShownSuggestions(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let mut open = use_signal(|| false);
    let mut text = use_signal(String::new);
    let items: Vec<String> = given(&walked, "items");
    let anchor = use_element_ref();
    let rows = items.clone();
    let SuggestionMenuState {
        highlight,
        set_highlight,
        popover,
        placement,
        handle_menu_key,
    } = use_suggestion_menu(SuggestionMenuOptions {
        anchor: anchor.clone(),
        item_count: items.len(),
        open: open(),
        onchoose: use_callback(move |at: usize| {
            told.call(("choose", json!(at)));
            text.set(rows.get(at).cloned().unwrap_or_default());
            open.set(false);
        }),
        ondismiss: use_callback(move |()| {
            told.call(("dismiss", Value::Null));
            open.set(false);
        }),
        onreopen: use_callback(move |()| {
            told.call(("reopen", Value::Null));
            open.set(true);
        }),
    });
    rsx! {
        div { onkeydown: move |event| told.call(("key", event.key().to_string().into())),
            input {
                r#type: "text",
                "data-testid": "field",
                value: "{text}",
                onmounted: move |event| anchor.keep(&event),
                oninput: move |event| {
                    text.set(event.value());
                    open.set(true);
                },
                onkeydown: move |event| {
                    if !handle_menu_key.call(event) {
                        told.call(("form", Value::Null));
                    }
                },
            }
        }
        OverlayPopover {
            open: open(),
            popover,
            portal: true,
            transform_origin: placement.center_origin(),
            class: MENU,
            "data-testid": "suggestions",
            for (at , item) in items.iter().enumerate() {
                button {
                    key: "{item}",
                    r#type: "button",
                    role: "option",
                    "aria-selected": highlight == Some(at),
                    onmouseenter: move |_| set_highlight.call(Some(at)),
                    "{item}"
                }
            }
        }
    }
}

#[component]
fn ShownSidebar(app: Same) -> Element {
    let config = use_store(app.0.window.stores.configs.store(), |state| {
        state.config.clone()
    });
    let sidebar = use_sidebar_resize(&config);
    rsx! {
        div {
            "data-testid": "sidebar",
            width: if sidebar.open { "{sidebar.width}px" } else { "0px" },
            height: "80px",
            if sidebar.open { "open" } else { "closed" }
            if sidebar.is_resizing { " resizing" }
            if sidebar.ready { " ready" }
        }
        div {
            "data-testid": "divider",
            width: "8px",
            height: "40px",
            onmousedown: move |event| sidebar.onresizestart.call(event),
        }
        button {
            r#type: "button",
            "data-testid": "toggle",
            onclick: move |_| sidebar.toggle.call(()),
            "Toggle"
        }
    }
}

#[component]
fn ShownSplit() -> Element {
    let container = use_element_ref();
    let split = use_task_split_resize("task", &container);
    rsx! {
        div {
            "data-testid": "container",
            height: "60px",
            onmounted: move |event| container.keep(&event),
            div {
                "data-testid": "pane",
                width: "{split.ratio * 100.0}%",
                height: "20px",
                if split.is_resizing { "resizing" }
            }
            div {
                "data-testid": "divider",
                width: "8px",
                height: "20px",
                onmousedown: move |event| split.onresizestart.call(event),
            }
        }
    }
}

#[component]
fn ShownPalette(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let claims = read::<bool>(&walked, "claims");
    let claim = claims.map(|claims| {
        let claim = move || {
            told.call(("plain-find", Value::Null));
            claims
        };
        Rc::new(claim) as Rc<dyn Fn() -> bool>
    });
    let palette = use_search_palette(claim);
    rsx! {
        input { r#type: "text", "data-testid": "field" }
        textarea { "data-testid": "area" }
        select { "data-testid": "select",
            option { value: "a", "A" }
        }
        div { "data-testid": "editable", "contenteditable": "true", tabindex: "0", "Text" }
        button { r#type: "button", "data-testid": "button", onclick: move |_| palette.open.call(()), "Find" }
        if palette.is_open {
            div { "data-testid": "palette",
                button { r#type: "button", "data-testid": "close", onclick: move |_| palette.close.call(()), "Close" }
            }
        }
    }
}

#[component]
fn ShownRelocation(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let project = read::<Shared<Project>>(&walked, "project");
    let relocation = use_project_relocation(Some(Rc::new(move |project: &Project| {
        told.call(("relocated", project.path.clone().into()));
    })));
    rsx! {
        button {
            r#type: "button",
            "data-testid": "move",
            onclick: move |_| {
                if let Some(project) = project.clone() {
                    relocation.request_move.call(project);
                }
            },
            "Move..."
        }
        {relocation.relocation_dialog}
    }
}

#[component]
fn ShownDrop(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let takes: bool = read(&walked, "takes").unwrap_or(true);
    let drop = use_terminal_file_drop(DropTarget {
        session_id: read(&walked, "sessionId"),
        shell_name: read(&walked, "shellName"),
        paste_image_capability: read(&walked, "capability"),
        focus: Rc::new(move || told.call(("focus", Value::Null))),
        paste: Rc::new(move |text: &str| {
            told.call(("paste", text.into()));
            takes
        }),
    });
    rsx! {
        div {
            "data-testid": "overlay",
            height: "60px",
            ondragenter: move |event| drop.ondragenter.call(event),
            ondragleave: move |event| drop.ondragleave.call(event),
            ondragover: move |event| drop.ondragover.call(event),
            ondrop: move |event| drop.ondrop.call(event),
            if drop.file_drag_active { "active" }
            if drop.hovering_overlay { " hovering" }
        }
    }
}
