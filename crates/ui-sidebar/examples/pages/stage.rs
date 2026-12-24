//! What `scripts/port-walk.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Object, Promise, Reflect};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{AgentDetectionInfo, AppConfigAutomation};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::outside::{
    DescriptionMentions, DescriptionMentionsOptions, KeybindingOptions, Outside, SuggestionMenuOptions,
    SuggestionMenuState, use_outside_provider,
};
use kangentic_ui_common::page;
use kangentic_ui_common::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_helpers_board::open::{TimedToastInput, ToastVariant as ShownVariant};
use kangentic_ui_helpers_board::overlay_gate::OverlayGate;
use kangentic_ui_helpers_text::icon_registry::IconCatalogSource;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::provide_drag_help;
use kangentic_ui_kit::icon::INFO;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::Screens;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;

use crate::outside::Example;
use shared::FakeApp;
use shared::draws::{Draw, Help, fill};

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

/// By the page's own timer, which the walk runs.
async fn after(milliseconds: i32) {
    let waited = Promise::new(&mut |resolve, _| {
        if let Some(window) = page::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(waited).await;
}

fn answer(app: &FakeApp, answers: Answers) {
    let window = &app.dialogs.window;
    for (name, given) in answers {
        window.waits.borrow_mut().remove(&name);
        if let Some(milliseconds) = given.after {
            let wait: shared::dialogs::Wait = Rc::new(move || Box::pin(after(milliseconds)));
            window.waits.borrow_mut().insert(name.clone(), wait);
        }
        match given.says {
            Says::Ok { ok } => window.answer(name, ok),
            Says::Error { error } => window.fail(name, &error),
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
    answer(&app, walk.answers.clone());
    fill(&app, &walk.state);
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
        return json!({ "asked": [], "toasts": [], "opened": null }).to_string();
    };
    let configs = app.app.configs.get();
    let opened = json!({
        "settings": [configs.settings_open, configs.project_settings_path, configs.project_settings_project_name],
        "addProject": app.app.hosts.get().add_project_dialog,
        "commandTerminal": app.app.sessions.get().pending_open_command_terminal,
        "missing": app.app.projects.get().missing_path_project.as_ref().map(|project| project.id.clone()),
    });
    json!({ "asked": app.asked(), "toasts": app.shown_toasts(), "opened": opened }).to_string()
}

/// Puts the stage where a walk finds it: `window.stage`.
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

/// What is around the screens: that of `ui-common`'s own pages, with what the stores of the walk hold.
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

    fn effective_combo(&self, action_id: &str) -> String {
        self.example.effective_combo(action_id)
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
        HooksWindow::current_project_id(&*self.app.dialogs.window)
    }

    fn report_renderer_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        // The app sends one of a kind in a run.
        if self.reported.borrow_mut().insert((area, operation)) {
            let asked = &self.app.dialogs.window.asked;
            asked.borrow_mut().push(("report", json!([area, operation])));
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
        let toasts = &self.app.app.toasts;
        toasts.add_toast(NewToast::timed(variant, toast.title, message));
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
                    style: "width: {shown.walk.width.unwrap_or(400.0)}px; height: 560px; margin: 24px;",
                    OneWalk { shown: shown.clone() }
                }
            }
        }
    }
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
    app.provide();
    provide_drag_help(Rc::new(Help));
    let window = app.dialogs.window.clone();
    let tell = use_callback(move |(name, value): (&'static str, Value)| {
        window.asked.borrow_mut().push(("told", json!([name, value])));
    });
    rsx! {
        Draw { name: walk.draw, props: Rc::new(walk.props), tell }
    }
}
