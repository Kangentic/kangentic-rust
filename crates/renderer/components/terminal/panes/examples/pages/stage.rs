//! What `scripts/port-walk.ts` plays on, made of the port's terminals and monitor: the stage of `../original/main.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::{Object, Reflect};
use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_types::{ActivityState, AppConfig};
use kangentic_ui_common::page;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::SessionState;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::sessions::set_sessions;
use kangentic_ui_terminal::monitor::monitor_page::MonitorPage;
use kangentic_ui_terminal::monitor::use_monitor_detail_ownership::use_monitor_detail_ownership;
use kangentic_ui_terminal::terminal_panel::TerminalPanel;
use kangentic_ui_terminal::terminals_page::TerminalsPage;
use kangentic_ui_window_manager::store::window_store::WindowStoreState;
use kangentic_ui_window_manager::window_managers;
use kangentic_window_api::messages::{Push, monitor, task_detail_ownership};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::app::asks::PageTime;
use crate::app::board::main_process::{Answers, MainProcess};
use crate::app::board::{board_state, read};
use crate::app::draws::{Given, Told, whole};
use crate::app::play::TerminalPlay;
use crate::app::windows::Said;
use crate::app::{fill_monitor, fill_session_field, use_terminals_app};

/// `NOW` of `fixtures/record/scenarios.ts`: noon in UTC on the second of January 2026.
const NOW: f64 = 1_767_355_200_000.0;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    draw: String,
    #[serde(default)]
    props: Value,
    width: Option<f64>,
    #[serde(default)]
    state: Map<String, Value>,
}

/// The app of a walk.
#[derive(Clone)]
struct Playing {
    page: TerminalsPage,
    play: Rc<TerminalPlay>,
    said: Said,
    time: Rc<PageTime>,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    main: Rc<MainProcess>,
    /// Set when the walk is drawn.
    playing: Rc<RefCell<Option<Playing>>>,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);
/// The first walk that asked for the agents again. The original does that once a minute for the whole page, and its
/// clock starts over with every walk, so no later one asks.
static AGENTS_ASKED: GlobalSignal<Option<usize>> = Signal::global(|| None);

fn show(text: &str) {
    let walk: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    if walk.is_null() {
        SHOWN.write().take();
        return;
    }
    // The windows are the page's, not the walk's.
    for layer in window_managers().all() {
        layer
            .store()
            .set(|state| *state = WindowStoreState::default());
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
        playing: Rc::default(),
        turn,
    });
}

/// The app of the walk that shows.
fn shown_app() -> Option<(Rc<MainProcess>, Playing)> {
    let shown = SHOWN.peek().clone()?;
    let playing = shown.playing.borrow().clone()?;
    Some((shown.main, playing))
}

fn fill_sessions(state: &mut SessionState, fields: &Value) {
    for (name, value) in fields.as_object().into_iter().flatten() {
        match name.as_str() {
            "sessions" => set_sessions(state, read(value)),
            "sessionUsage" => state.session_usage = read(value),
            "sessionActivity" => state.session_activity = read(value),
            "sessionActivityReason" => state.session_activity_reason = read(value),
            "sessionEvents" => state.session_events = read(value),
            "sessionFirstOutput" => state.session_first_output = read(value),
            "sessionMessageTrails" => state.session_message_trails = read(value),
            "activeSessionId" => state.active_session_id = read(value),
            "queueSnapshot" => state.queue_snapshot = read(value),
            "spawnProgress" => state.spawn_progress = read(value),
            "pendingCommandLabel" => state.pending_command_label = read(value),
            _ => fill_session_field(state, name, value),
        }
    }
}

/// The settings a walk names, over the ones the app comes with.
fn fill_config(page: &TerminalsPage, fields: &Value) {
    let Ok(Value::Object(defaults)) = serde_json::to_value(AppConfig::default()) else {
        return;
    };
    let settings: Map<String, Value> = fields.get("config").map(read).unwrap_or_default();
    let config: AppConfig = read(&deep_merge_config(defaults, &settings).into());
    page.configs.store().set(|state| {
        state.global_config = read(&json!(config));
        state.config = read(&json!(config));
        if let Some(agents) = fields.get("agentList") {
            state.agent_list = read(agents);
        }
    });
}

/// What the main process says on its own, by its name in `window.electronAPI`.
fn say(said: &Said, name: &str, what: &Value) {
    let channel = match name {
        monitor::OnPeek::METHOD => monitor::OnPeek::CHANNEL,
        task_detail_ownership::OnOpenHere::METHOD => task_detail_ownership::OnOpenHere::CHANNEL,
        task_detail_ownership::OnCloseHere::METHOD => task_detail_ownership::OnCloseHere::CHANNEL,
        task_detail_ownership::OnRemoteOwnersChanged::METHOD => {
            task_detail_ownership::OnRemoteOwnersChanged::CHANNEL
        }
        _ => return,
    };
    said.say(channel, what);
}

fn set(state: &Value) {
    let Some((
        _,
        Playing {
            page,
            play,
            said,
            time,
        },
    )) = shown_app()
    else {
        return;
    };
    if let Some(passed) = state["passes"].as_f64() {
        time.pass(passed);
    }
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
    if let Some(fields) = state.get("session") {
        page.sessions
            .set(|sessions| fill_sessions(sessions, fields));
    }
    if let Some(fields) = state.get("config") {
        fill_config(&page, fields);
    }
    if let Some(is_open) = state["settingsOpen"].as_bool() {
        page.configs
            .store()
            .set(|state| state.settings_open = is_open);
    }
    if let Some(fields) = state.get("monitor") {
        page.monitor()
            .store()
            .set(|state| fill_monitor(state, fields));
    }
    if state["openMonitor"] == json!(true) {
        page.monitor().open();
    }
    if let Some(snapshot) = state.get("snapshot") {
        page.monitor().apply_snapshot(read(snapshot));
    }
    if let Some([session_id, activity, reason]) = state["activity"].as_array().map(Vec::as_slice) {
        let activity: ActivityState = read(activity);
        page.monitor()
            .apply_activity(&read::<String>(session_id), activity, read(reason));
    }
    if let Some(news) = state.get("terminal") {
        play.set(news);
    }
    if let Some([name, what]) = state["says"].as_array().map(Vec::as_slice) {
        say(&said, name.as_str().unwrap_or_default(), what);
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

/// What was asked, without the arguments at its end that say nothing: the original leaves those out.
fn spoken((name, mut given): (&'static str, Value)) -> Value {
    if let Value::Array(given) = &mut given {
        while given.last().is_some_and(Value::is_null) {
            given.pop();
        }
    }
    json!([name, given])
}

fn heard() -> String {
    let Some((main, Playing { page, .. })) = shown_app() else {
        return json!({ "asked": [] }).to_string();
    };
    let turn = *TURN.peek();
    let is_asked = |(name, _): &(&'static str, Value)| {
        *name != "agents.list" || *AGENTS_ASKED.write().get_or_insert(turn) == turn
    };
    let asked = main.asked.take().into_iter().filter(is_asked);
    let asked: Vec<Value> = asked.map(spoken).collect();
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
    let (sessions, settings, monitor) = (
        page.sessions.get(),
        page.configs.get(),
        page.monitor().get(),
    );
    let windows = window_managers().monitor.get();
    let windows = windows.live_windows().map(|window| {
        json!([
            window.id,
            window.anchor,
            window.state,
            window.geometry,
            window.z_index,
            window.session_id,
            windows.focused_window_id.as_ref() == Some(&window.id),
        ])
    });
    let rows: Vec<&str> = monitor
        .rows
        .iter()
        .map(|row| row.session_id.as_str())
        .collect();
    json!({
        "asked": asked,
        "toasts": toasts.collect::<Vec<_>>(),
        "session": [
            sessions.active_session_id, sessions.detail_task_id, sessions.detail_task_initial_edit,
            sessions.remote_detail_task_ids, sessions.changes_open_tasks, sessions.scroll_to_event_key,
        ],
        "monitor": [monitor.monitor_open, monitor.view, rows, monitor.loading, monitor.loaded, monitor.snapshot_generation],
        "settings": [settings.settings_open, settings.project_settings_path, settings.project_settings_initial_tab],
        "kept": [settings.config.skip_delete_confirm, settings.global_config.monitor_workspace],
        "windows": windows.collect::<Vec<_>>(),
        "project": page.project_id(),
    })
    .to_string()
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
        // Fails only for an object that takes no more properties, here and below.
        let _ = Reflect::set(&object, &name.into(), &does);
    };
    offer("show", show);
    offer("answers", answer);
    offer("set", |text| {
        set(&serde_json::from_str(text).unwrap_or(Value::Null));
    });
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
        walk,
        main,
        playing,
        ..
    } = shown;
    // The browser's own zone, as in the page of the original.
    let time = LocalTime::at(NOW);
    let data = use_hook(|| {
        let mut data = walk.state.clone();
        data.insert("props".to_owned(), walk.props.clone());
        Value::Object(data)
    });
    let page = use_terminals_app(&data, Some(time), &main);
    let (play, said, time) = (use_context(), use_context(), use_context());
    use_hook(|| {
        playing.replace(Some(Playing {
            page,
            play,
            said,
            time,
        }))
    });
    let props = Given(walk.props);
    match walk.draw.as_str() {
        "Monitor" => rsx! { MonitorOverBoard {} },
        "TerminalPanel" => rsx! {
            div { height: "400px", FoldingPanel {} }
        },
        "TerminalTab" | "ShellPane" => rsx! {
            div { height: "400px", {whole(&walk.draw, &props)} }
        },
        "ActivityLog" => rsx! {
            div { height: "200px", {whole(&walk.draw, &props)} }
        },
        "MonitorBody" => rsx! {
            div { height: "600px", display: "flex", flex_direction: "column", {whole(&walk.draw, &props)} }
        },
        draw => whole(draw, &props),
    }
}

/// The monitor as the app has it: its windows are heard of for as long as the app is there.
#[component]
fn MonitorOverBoard() -> Element {
    use_monitor_detail_ownership();
    let page = use_context::<TerminalsPage>();
    let is_open = use_store(page.monitor().store(), |state| state.monitor_open);
    rsx! {
        // The windows go here, and a walk sees them.
        div { id: "monitor-detail-layer-root" }
        button { "data-testid": "toggle-monitor", onclick: move |_| page.monitor().toggle(), "Monitor" }
        if is_open {
            MonitorPage {}
        }
    }
}

/// The panel with the app's part of folding it.
#[component]
fn FoldingPanel() -> Element {
    let told = use_context::<Told>();
    let mut is_folded = use_signal(|| false);
    let ontogglecollapse = use_callback(move |()| {
        told.say(json!(["toggle"]));
        is_folded.toggle();
    });
    rsx! {
        TerminalPanel {
            collapsed: is_folded(),
            show_content: !is_folded(),
            ontogglecollapse: Some(ontogglecollapse),
        }
    }
}
