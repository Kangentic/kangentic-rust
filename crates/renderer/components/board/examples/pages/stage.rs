//! What `scripts/port-walk.ts` plays on, made of the port's board: the stage of `../original/main.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use js_sys::{Object, Reflect};
use kangentic_i18n::Locale;
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_board::kanban_board::KanbanBoard;
use kangentic_ui_board::toolbar::prompts_button::PromptLaunch;
use kangentic_ui_board::toolbar::prompts_menu::PromptsFlyout;
use kangentic_ui_board::toolbar::view_toggle::ViewToggle;
use kangentic_ui_common::page;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stores_board::screen::Screens;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element as PageElement, MouseEvent, MouseEventInit, PointerEvent, PointerEventInit};

use crate::app::main_process::{Answers, MainProcess};
use crate::app::{board_state, read, use_app_with};

/// `NOW` of `fixtures/record/scenarios.ts`: noon in UTC on the second of January 2026.
const NOW: f64 = 1_767_355_200_000.0;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    draw: String,
    #[serde(default)]
    props: Value,
    width: Option<f64>,
    #[serde(default)]
    state: Value,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    main: Rc<MainProcess>,
    /// Set when the walk is drawn.
    page: Rc<RefCell<Option<BoardPage>>>,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);

fn show(text: &str) {
    let walk: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    if walk.is_null() {
        SHOWN.write().take();
        return;
    }
    let answers: Answers = walk.get("answers").map(read).unwrap_or_default();
    let walk: Walk = read(&walk);
    let main = Rc::new(MainProcess::default());
    main.answers.replace(Some(answers));
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown {
        walk,
        main,
        page: Rc::default(),
        turn,
    });
}

/// The app of the walk that shows.
fn shown_app() -> Option<(Rc<MainProcess>, BoardPage)> {
    let shown = SHOWN.peek().clone()?;
    let page = shown.page.borrow().clone()?;
    Some((shown.main, page))
}

fn set(state: &Value) {
    let Some((_, page)) = shown_app() else {
        return;
    };
    if let Some(index) = state["openToast"].as_u64() {
        let toasts = page.toasts.get().toasts.clone();
        let toast = usize::try_from(index)
            .ok()
            .and_then(|index| toasts.get(index));
        if let Some(open) = toast.and_then(|toast| toast.on_open.clone()) {
            open.run();
        }
    }
    if let Some(fields) = state.get("board") {
        page.board
            .store()
            .set(|board| *board = board_state(board.clone(), fields));
    }
}

fn answer(more: &str) {
    let Some((main, _)) = shown_app() else {
        return;
    };
    let more: Answers = read(&serde_json::from_str(more).unwrap_or(Value::Null));
    main.answers
        .borrow_mut()
        .get_or_insert_default()
        .extend(more);
}

fn heard() -> String {
    let Some((main, page)) = shown_app() else {
        return json!({ "asked": [] }).to_string();
    };
    let toasts = page.toasts.get();
    let toasts = toasts.toasts.iter().map(|toast| {
        json!([
            toast.variant,
            toast.title,
            toast.title_tag,
            toast.message,
            toast.on_open.is_some()
        ])
    });
    let (sessions, board, settings) = (page.sessions.get(), page.board.get(), page.configs.get());
    let (workflows, open) = (page.workflows.get(), page.workflows_page.get());
    let config = &settings.config;
    let focus = workflows.link_focus.as_ref();
    json!({
        "asked": main.asked.take(),
        "toasts": toasts.collect::<Vec<_>>(),
        "detail": [sessions.detail_task_id, sessions.detail_task_initial_edit, sessions.completed_view_request],
        "manager": [board.board_manager_open, board.board_manager_initial_id],
        "settings": [
            settings.settings_open, settings.project_settings_path, settings.project_settings_project_name,
            settings.project_settings_initial_tab,
        ],
        "kept": [
            config.skip_delete_confirm, config.skip_board_config_confirm, config.collapsed_columns_by_project,
        ],
        "workflows": [
            open.page_open, open.view, open.origin, workflows.selected_workflow_id, workflows.selected_task_key,
            focus.map(|focus| json!([focus.task_id, focus.kept])),
        ],
    })
    .to_string()
}

fn tell_mouse(element: &PageElement, name: &str, given: &MouseEventInit) {
    if let Ok(event) = MouseEvent::new_with_mouse_event_init_dict(name, given) {
        // Fails only for an event that is on its way already.
        let _ = element.dispatch_event(&event);
    }
}

fn tell_pointer(element: &PageElement, name: &str, bubbles: bool) {
    let given = PointerEventInit::new();
    given.set_bubbles(bubbles);
    given.set_pointer_type("mouse");
    let body = page::window().and_then(|window| window.document()?.body());
    given.set_related_target(body.as_ref().map(AsRef::as_ref));
    if let Ok(event) = PointerEvent::new_with_event_init_dict(name, &given) {
        let _ = element.dispatch_event(&event);
    }
}

/// What a mouse does that `port-walk.ts` has no step for.
fn poke(state: &Value) {
    let find = |selector: &str| {
        let document = page::window()?.document()?;
        document.query_selector(selector).ok()?
    };
    if let Some([task_id, x, y]) = state["contextMenu"].as_array().map(Vec::as_slice) {
        let task_id = task_id.as_str().unwrap_or_default();
        let given = MouseEventInit::new();
        given.set_bubbles(true);
        given.set_cancelable(true);
        given.set_button(2);
        given.set_client_x(
            x.as_i64()
                .and_then(|x| x.try_into().ok())
                .unwrap_or_default(),
        );
        given.set_client_y(
            y.as_i64()
                .and_then(|y| y.try_into().ok())
                .unwrap_or_default(),
        );
        if let Some(card) = find(&format!("[data-task-id=\"{task_id}\"]")) {
            tell_mouse(&card, "contextmenu", &given);
        }
    }
    if let Some(left) = state["leave"].as_str().and_then(find) {
        for (name, bubbles) in [
            ("pointerout", true),
            ("mouseout", true),
            ("pointerleave", false),
            ("mouseleave", false),
        ] {
            tell_pointer(&left, name, bubbles);
        }
    }
}

/// Puts the stage where `port-walk.ts` finds it: `window.stage`.
fn offer() {
    let object = Object::new();
    let screens = Screens::here();
    let offer = |name: &str, does: fn(&str)| {
        let screens = screens.clone();
        let does = move |text: String| {
            let _screens = screens.enter();
            does(&text);
        };
        let does = Closure::<dyn FnMut(String)>::new(does).into_js_value();
        // Fails only for an object that takes no more properties.
        let _ = Reflect::set(&object, &name.into(), &does);
    };
    offer("show", show);
    offer("answers", answer);
    let sets = screens.clone();
    let set = move |text: String| {
        let state: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        // The page hears of a mouse by itself, as from a real one.
        poke(&state);
        let _screens = sets.enter();
        set(&state);
    };
    let set = Closure::<dyn FnMut(String)>::new(set).into_js_value();
    let _ = Reflect::set(&object, &"set".into(), &set);
    let hears = screens.clone();
    let hear = move || {
        let _screens = hears.enter();
        heard()
    };
    let hear: JsValue = Closure::<dyn FnMut() -> String>::new(hear).into_js_value();
    let _ = Reflect::set(&object, &"heard".into(), &hear);
    if let Some(window) = page::window() {
        let _ = Reflect::set(window.unchecked_ref(), &"stage".into(), &object);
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

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown {
        walk, main, page, ..
    } = shown;
    let time = LocalTime {
        now: NOW,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    let app = use_app_with(&walk.state, Some(time), &main);
    use_hook(|| page.replace(Some(app)));
    let told = use_callback(move |what: Value| main.tell("told", what));
    match walk.draw.as_str() {
        "KanbanBoard" => rsx! {
            div { height: "600px", KanbanBoard {} }
        },
        // Low in a menu, where its list has no room below its row.
        "PromptsFlyout" => rsx! {
            div { position: "relative", width: "220px", height: "300px",
                div { height: "250px" }
                PromptsFlyout {
                    project_path: walk.props["projectPath"].as_str().map(str::to_owned),
                    onpick: move |id: String| told.call(json!(["pick", id])),
                    onclose: move |()| told.call(json!(["close"])),
                    test_id_prefix: "task",
                }
            }
        },
        "ViewToggle" => rsx! {
            ViewToggle {
                onlaunchprompt: move |launch: PromptLaunch| {
                    told.call(json!(["prompt", launch.project_id, launch.prompt_id]));
                },
                ontogglecommandterminal: move |()| told.call(json!(["terminal"])),
                command_terminal_open: walk.props["commandTerminalOpen"] == json!(true),
            }
        },
        other => rsx! { "There is no {other}" },
    }
}
