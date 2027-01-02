//! The app's real stores in a scene, and what a step changed in them. `fixtures/record/app-stores.ts` says what the
//! lines mean.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use jiff::tz::TimeZone;
use kangentic_core_link::Failure;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_port_fixtures::Case;
use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_types::{
    ActivityReason, ActivityState, ArtifactPublishEndedEvent, BoardConfigGetShortcutsResultItem,
    DesignGuideChangedEvent, LocalArtifactsChangedEvent, OrUnknown, PermissionWaitKind,
    PopOutAdoption,
};
use kangentic_ui_app::app_window::{AppStores, AppWindowParts, StorePage};
use kangentic_ui_app::frame::FramePage;
use kangentic_ui_app::hooks::use_project_switch_effect::ShownProject;
use kangentic_ui_app::main_window::event_sound_player::{OpenSound, SoundSource};
use kangentic_ui_app::main_window::focus_top_board_terminal::BoardCover;
use kangentic_ui_app::main_window::{MainPage, MainWindowOutside};
use kangentic_ui_app::{Frame, MainWindow, MainWindowParts};
use kangentic_ui_hooks::input::panel_drag::PanelCursor;
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate};
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_pop_out::page::{HearKey, PopOutPage};
use kangentic_ui_stores::toasts::Toast;
use kangentic_ui_stores::workflows_page::WorkflowOrigin;
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocus;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::look::icon_registry::{IconCatalogSource, IconRegistry};
use kangentic_ui_utils_text::open::{AgentWaitKind, AgentWaitKindOf};
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_ui_window_manager::app::AppHost;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::{
    GateEvent, GatePage, GatePointer, ManagerResizeGate,
};
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    BoardTaskDetail, ConversationInput, ConversationView, ManagedWindow, OpenWindow,
    TaskWorkflowPanelInput, WindowManagers, WindowViews, WindowsApp, WindowsParts,
};
use kangentic_window_api::window_start::WindowStart;
use serde_json::{Map, Value, json};

use crate::messages::{MESSAGES, Message, settings_of};
use crate::play::{FakeWindow, plain, play, read};
use crate::with_unhandled;

/// The page, the main process and the rest of the app.
struct Around(Rc<FakeWindow>, Cell<u32>);

impl CoreLink for Around {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let Message { method, parameters } = &MESSAGES[name];
        let mut arguments: Vec<Value> =
            parameters.iter().map(|name| params[name].clone()).collect();
        // What a call leaves out at its end is no argument.
        while arguments.last().is_some_and(Value::is_null) {
            arguments.pop();
        }
        let answer = self.0.call::<Value>(method, &arguments);
        let is_settings = ["config.get", "config.getGlobal"].contains(&method.as_str());
        Box::pin(async move {
            let answer = answer
                .await
                .map_err(|error| Failure::new(error.name.unwrap_or_default(), error.message))?;
            Ok(if is_settings {
                settings_of(&answer)
            } else {
                answer
            })
        })
    }

    fn follow(&self, _topic: &'static str, _hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        unreachable!("the app follows no topic")
    }
}

impl Pushes for Around {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let method = &MESSAGES[channel].method;
        self.0
            .follow(method, Rc::new(move |push| listener(push.clone())))
    }
}

impl StorePage for Around {
    fn leave_settings_field(&self) {}
    fn remember_theme(&self, _theme: &str) {}
    fn paint_theme(&self, _theme: &str) {}
    fn turn_motion(&self, _on: bool) {}
    fn on_dark_change(&self, listener: Box<dyn Fn(bool)>) -> Subscription {
        self.0.follow(
            "dark",
            Rc::new(move |dark| listener(dark.as_bool().unwrap())),
        )
    }
    fn leave_unhandled(&self, error: &CaughtError) {
        self.0.note(json!(["unhandled", error.message]));
    }
    fn new_id(&self) -> String {
        self.1.set(self.1.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.1.get())
    }
    fn time_zone(&self) -> TimeZone {
        TimeZone::UTC
    }
}

impl PopOutPage for Around {
    fn window_start(&self) -> WindowStart {
        WindowStart::read::<&str>(&[])
    }
    fn adopt(&self, _adoption: &PopOutAdoption) {
        unreachable!("this is the main window")
    }
    fn address_hash(&self) -> String {
        String::new()
    }
    fn set_title(&self, _title: &str) {}
    fn on_key_down(&self, _listener: HearKey) -> Subscription {
        Subscription::new(|| ())
    }
    fn on_before_unload(&self, _listener: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| ())
    }
    fn has_window_in_a_layer(&self) -> bool {
        false
    }
}

impl IconCatalogSource for Around {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        std::future::pending().boxed_local()
    }
}

impl GatePage for Around {
    fn listen(&self, _event: GateEvent, _run: Box<dyn Fn(Option<GatePointer>)>) -> Subscription {
        Subscription::new(|| ())
    }
    fn resize_terminals(&self) {}
}

impl WindowViews for Around {
    fn use_conversation(&self, _of: ConversationInput) -> ConversationView {
        unreachable!("nothing is drawn here")
    }
    fn command_terminal(&self, _window: Shared<ManagedWindow>, _is_maximized: bool) -> Element {
        unreachable!("nothing is drawn here")
    }
    fn task_detail(&self, _of: BoardTaskDetail) -> Element {
        unreachable!("nothing is drawn here")
    }
    fn task_workflow_panel(&self, _of: TaskWorkflowPanelInput) -> Element {
        unreachable!("nothing is drawn here")
    }
    fn runnable_shortcuts(
        &self,
        shortcuts: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem> {
        shortcuts.to_vec()
    }
}

impl MainWindowOutside for Around {
    fn reopen_command_terminal_panel(&self, project_id: &str) {
        self.0.note(json!([
            "reopenCommandTerminalPanelAfterRestart",
            project_id
        ]));
    }
    fn pop_outs_changed(&self, open_instance_keys: Vec<String>) {
        self.0
            .note(json!(["receivePopOutOpenSet", open_instance_keys]));
    }
    fn artifacts_changed(&self, event: &LocalArtifactsChangedEvent) {
        self.0.note(plain(json!(["handleArtifactsChanged", event])));
    }
    fn publish_ended(&self, event: &ArtifactPublishEndedEvent) {
        self.0.note(plain(json!(["toastPublishEnded", event])));
    }
    fn design_guide_changed(&self, event: &DesignGuideChangedEvent) {
        self.0
            .note(plain(json!(["receiveDesignGuideChanged", event])));
    }
    fn agent_wait_kind(&self) -> AgentWaitKindOf {
        wait_kind
    }
    fn app_layout(&self) -> Element {
        rsx! {}
    }
    fn activity_debug_overlay(&self) -> Element {
        rsx! {}
    }
    fn devtools_bootstrap(&self) -> Element {
        rsx! {}
    }
    fn test_harness(&self) -> Element {
        rsx! {}
    }
}

/// `agentWaitKind`, which another crate ports.
pub fn wait_kind(
    state: Option<ActivityState>,
    reason: Option<&ActivityReason>,
) -> Option<AgentWaitKind> {
    if state != Some(ActivityState::Permission) {
        return None;
    }
    let Some(ActivityReason::Permission { wait_kind, .. }) = reason else {
        return Some(AgentWaitKind::Unknown);
    };
    Some(match wait_kind.as_ref().and_then(OrUnknown::known) {
        Some(PermissionWaitKind::Question) => AgentWaitKind::Question,
        Some(PermissionWaitKind::Approval) => AgentWaitKind::Approval,
        None => AgentWaitKind::Unknown,
    })
}

/// A sound that plays until it is stopped.
struct QuietSound;

impl OpenSound for QuietSound {
    fn play(&self) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        std::future::ready(Ok(())).boxed_local()
    }
    fn stop(&self) {}
}

impl MainPage for Around {
    fn on_online(&self, listener: Box<dyn Fn()>) -> Subscription {
        self.0.follow("online", Rc::new(move |_| listener()))
    }
    fn on_before_unload(&self, listener: Box<dyn Fn()>) -> Subscription {
        self.0.follow("beforeunload", Rc::new(move |_| listener()))
    }
    fn open_sound(&self, source: SoundSource, _on_over: Rc<dyn Fn()>) -> Rc<dyn OpenSound> {
        let name = match source {
            SoundSource::BuiltIn(sound) => json!(sound),
            SoundSource::Custom(_) => json!("custom"),
        };
        self.0.note(json!(["sound", name]));
        Rc::new(QuietSound)
    }
    fn focus_board_terminal(&self, _cover: &BoardCover<'_>) {
        unreachable!("no page covers the board here")
    }
    fn time_mount(&self) -> Subscription {
        Subscription::new(|| ())
    }
}

impl FramePage for Around {
    fn on_resize(&self, _run: Box<dyn Fn()>) -> Subscription {
        unreachable!("no panel is drawn here")
    }
    fn set_body_cursor(&self, _cursor: PanelCursor) {
        unreachable!("no panel is drawn here")
    }
    fn resize_terminals(&self) {
        unreachable!("no panel is drawn here")
    }
}

/// What every store holds, by its name in the recordings, then by field.
type Seen = BTreeMap<&'static str, Map<String, Value>>;

/// The main window of a scene.
pub struct Scene {
    pub window: Rc<FakeWindow>,
    pub app: MainWindow,
    pub failures: Rc<RendererFailures>,
    before: RefCell<Seen>,
}

impl Scene {
    pub fn new() -> Self {
        let window = Rc::<FakeWindow>::default();
        let around = Rc::new(Around(Rc::clone(&window), Cell::default()));
        let failures = Rc::new(RendererFailures::new(String::new));
        let notes = Rc::clone(&window);
        failures.set_sink(Some(Rc::new(move |failure| {
            notes.note(json!(["failure", failure.tags.area, failure.tags.op]));
        })));
        let trace = Rc::new(TerminalTrace::new(false, Rc::clone(&window) as _));
        let layers = WindowManagers::default();
        let stores = AppStores::start(
            AppWindowParts {
                spawn: Rc::clone(&window) as _,
                clock: Rc::clone(&window) as _,
                core: Core::new(Around(Rc::clone(&window), Cell::default())),
                pushes: Rc::clone(&around) as _,
                timers: Rc::clone(&window) as _,
                page: Rc::clone(&around) as _,
                pop_out: Rc::clone(&around) as _,
                failures: Rc::clone(&failures),
                icons: IconRegistry::new(Rc::clone(&around) as _, Rc::clone(&window) as _),
                arrival: Rc::new(ArrivalFocus::new(
                    Rc::clone(&window) as _,
                    Rc::clone(&trace),
                )),
                windows: layers.clone(),
                read_notes_draft: Rc::new(|_| unreachable!("no artifact has notes here")),
                current_workflow_origin: Rc::new(|stores| {
                    let project_id = stores.project_id()?;
                    Some(WorkflowOrigin::Board { project_id })
                }),
            },
            false,
        );
        let gate = ManagerResizeGate::new(
            Rc::clone(&around) as _,
            Rc::clone(&window) as _,
            Rc::clone(&window) as _,
            Rc::clone(&trace),
        );
        let host = AppHost {
            core: Core::new(Around(Rc::clone(&window), Cell::default())),
            window: stores.window.clone(),
            board: stores.board.clone(),
            sessions: stores.sessions.clone(),
            replica: stores.replica.clone(),
            configs: stores.configs.clone(),
            projects: stores.projects.clone(),
            toasts: stores.toasts.clone(),
        };
        let windows = WindowsApp::new(WindowsParts {
            layers,
            host: Rc::new(host),
            views: Rc::clone(&around) as _,
            core: Core::new(Around(Rc::clone(&window), Cell::default())),
            pushes: Rc::clone(&around) as _,
            timers: Rc::clone(&window) as _,
            closing: Rc::default(),
            resizes: WindowTerminalResizes::new(
                gate,
                Rc::clone(&around) as _,
                Rc::clone(&window) as _,
            ),
            layouts: TerminalLayouts::new(
                Rc::clone(&window) as _,
                Rc::new(BrowserWindow),
                Rc::clone(&trace),
                Box::new(|| false),
            ),
            overlays: kangentic_ui_utils_board::input::overlay_gate::OverlayGate::default(),
            board: stores.board.store().clone(),
            sessions: stores.replica.store().clone(),
            configs: stores.configs.store().clone(),
            projects: stores.projects.store().clone(),
            pop_outs: stores.pop_outs.store().clone(),
        });
        let app = MainWindow::new(MainWindowParts {
            updates: SessionUpdates::new(
                Rc::new(stores.replica.clone()),
                Rc::clone(&window) as _,
                Rc::clone(&window) as _,
                Rc::clone(&window) as _,
            ),
            webgl: WebglAttachments::new(Rc::clone(&window) as _, trace, Rc::clone(&failures)),
            stores,
            windows,
            page: Rc::clone(&around) as _,
            outside: around,
            shown_project: ShownProject::default(),
            is_ephemeral_preview: false,
        });
        let before = RefCell::new(seen(&app));
        Self {
            window,
            app,
            failures,
            before,
        }
    }

    /// What the hooks of the window work with.
    pub fn frame(&self) -> Frame {
        let page = Rc::new(Around(Rc::clone(&self.window), Cell::default()));
        self.app.frame(page, Rc::clone(&self.window) as _)
    }

    /// Sends what the main process sends, with its values in their order.
    pub fn push(&self, method: &str, values: &[Value]) {
        let message = MESSAGES.values().find(|message| message.method == method);
        let names = message.unwrap().parameters.iter().cloned();
        let push: Map<String, Value> = names.zip(values.iter().cloned()).collect();
        self.window.push(method, &push.into());
    }

    /// Lays fields over what a store holds. The names are those of the original's state.
    fn lay(&self, store: &str, patch: &Value) {
        let stores = &self.app.stores;
        let patch = patch.as_object().unwrap();
        for (field, value) in patch {
            let value = value.clone();
            match (store, field.as_str()) {
                ("project", "currentProject") => {
                    stores
                        .projects
                        .set(|state| state.current_project = read(&value));
                }
                ("project", "projects") => {
                    stores.projects.set(|state| state.projects = read(&value));
                }
                ("board", "openBoardId") => {
                    stores.board.set(|state| state.open_board_id = read(&value));
                }
                ("board", "tasks") => {
                    stores.board.set(|state| state.tasks = read(&value));
                }
                ("board", "swimlanes") => {
                    stores.board.set(|state| state.swimlanes = read(&value));
                }
                ("board", "boardManagerOpen") => {
                    stores
                        .board
                        .set(|state| state.board_manager_open = read(&value));
                }
                ("config", "config") => {
                    let config = json!(*stores.configs.get().config)
                        .as_object()
                        .unwrap()
                        .clone();
                    let config: Value =
                        deep_merge_config(config, value.as_object().unwrap()).into();
                    stores.configs.set(|state| state.config = read(&config));
                }
                ("config", "globalConfig") => {
                    let config = json!(*stores.configs.get().global_config);
                    let config = deep_merge_config(
                        config.as_object().unwrap().clone(),
                        value.as_object().unwrap(),
                    );
                    stores
                        .configs
                        .set(|state| state.global_config = read(&config.clone().into()));
                }
                ("config", "agentList") => {
                    stores.configs.set(|state| state.agent_list = read(&value));
                }
                ("updater", "pageOpen") => {
                    stores.updater.set(|state| state.page_open = read(&value));
                }
                ("usageDashboard", "statsOpen") => {
                    stores
                        .usage_dashboard
                        .set(|state| state.stats_open = read(&value));
                }
                ("workflow", "summaries") => {
                    stores.workflows.set(|state| state.summaries = read(&value));
                }
                ("session", field) => drop(stores.replica.set(|state| match field {
                    "sessions" => state.sessions = read(&value),
                    "sessionActivity" => state.session_activity = read(&value),
                    "browserOpenTasks" => state.browser_open_tasks = read(&value),
                    "browserHeldTasks" => state.browser_held_tasks = read(&value),
                    "_pendingOpenTaskId" => state.pending_open_task_id = read(&value),
                    "_pendingOpenConversation" => state.pending_open_conversation = read(&value),
                    "_pendingScrollToTurnUuid" => state.pending_scroll_to_turn_uuid = read(&value),
                    "activeSessionId" => state.active_session_id = read(&value),
                    "detailTaskId" => state.detail_task_id = read(&value),
                    "dialogSessionIds" => state.dialog_session_ids = read(&value),
                    "conversationSessionId" => state.conversation_session_id = read(&value),
                    "scrollToTurnUuid" => state.scroll_to_turn_uuid = read(&value),
                    "pendingTuiAnchor" => state.pending_tui_anchor = read(&value),
                    "sessionEvents" => state.session_events = read(&value),
                    "transientSessions" => state.transient_sessions = read(&value),
                    other => unreachable!("nothing lays {other}"),
                })),
                other => unreachable!("nothing lays {other:?}"),
            }
        }
    }

    fn act(&self, step: &str, values: &[Value]) {
        let text = |at: usize| values[at].as_str().unwrap();
        match step {
            "lay" => self.lay(text(0), &values[1]),
            "window" => {
                let window = json!({ "kind": values[0], "anchor": values[1], "title": values[1] });
                let window: OpenWindow = read(&window);
                self.app.windows.layers.board.open_window(window);
            }
            "click" => {
                let toasts = self.app.stores.toasts.get();
                let toast = toasts.toasts.last().unwrap();
                let click = if text(0) == "card" {
                    toast.on_open.clone()
                } else {
                    toast.action.as_ref().map(|action| action.on_click.clone())
                };
                if let Some(click) = click {
                    click.run();
                }
            }
            other => unreachable!("no step {other}"),
        }
    }

    /// Writes down what is another value than after the step before.
    fn see(&self) {
        let now = seen(&self.app);
        let before = self.before.replace(now.clone());
        for (store, fields) in now {
            let before = &before[store];
            let changed: Map<String, Value> = changes_in(&fields, before)
                .into_iter()
                .map(|(field, value)| {
                    let shown = shown(&field, value, &before[&field]);
                    (field, shown)
                })
                .collect();
            if !changed.is_empty() {
                self.window.note(json!([store, changed]));
            }
        }
    }
}

fn changes_in(now: &Map<String, Value>, before: &Map<String, Value>) -> Map<String, Value> {
    let value = |members: &Map<String, Value>, name: &String| {
        members.get(name).cloned().unwrap_or_default()
    };
    let names: std::collections::BTreeSet<&String> = now.keys().chain(before.keys()).collect();
    names
        .into_iter()
        .filter(|name| value(now, name) != value(before, name))
        .map(|name| (name.clone(), value(now, name)))
        .collect()
}

fn shown(field: &str, now: Value, before: &Value) -> Value {
    match (now, before) {
        (Value::Object(now), Value::Object(before))
            if ["config", "globalConfig"].contains(&field) =>
        {
            changes_in(&now, before).into()
        }
        (Value::Array(rows), Value::Array(before)) => {
            let shown = |row: Value| match row["id"].as_str() {
                Some(id) if before.contains(&row) => json!(format!("={id}")),
                _ => row,
            };
            rows.into_iter().map(shown).collect()
        }
        (now, _) => now,
    }
}

fn toast_line(toast: &Shared<Toast>) -> Value {
    let mut line =
        json!({ "title": toast.title, "message": toast.message, "variant": toast.variant });
    let action = toast.action.as_ref();
    let more = [
        ("titleTag", json!(toast.title_tag)),
        ("since", json!(toast.since)),
        ("reported", json!(toast.reported.then_some(true))),
        (
            "durationMs",
            json!((!toast.persistent).then_some(toast.duration_ms)),
        ),
        (
            "action",
            json!(action.map(|action| json!([action.label, action.icon]))),
        ),
        ("opens", json!(toast.on_open.as_ref().map(|_| true))),
    ];
    for (name, value) in more {
        if !value.is_null() {
            line[name] = value;
        }
    }
    line
}

fn window_line(window: &ManagedWindow) -> Value {
    let mut line = json!({
        "id": window.id, "kind": window.kind, "anchor": window.anchor, "title": window.title,
    });
    let more = [
        ("retainedProjectId", json!(window.retained_project_id)),
        ("parked", json!(window.parked.then_some(true))),
        (
            "skipEnterAnimation",
            json!(window.skip_enter_animation.then_some(true)),
        ),
    ];
    for (name, value) in more {
        if !value.is_null() {
            line[name] = value;
        }
    }
    line
}

fn seen(app: &MainWindow) -> Seen {
    let stores = &app.stores;
    let board = app.windows.layers.board.get();
    let toasts = stores.toasts.get();
    let pop_outs = stores.pop_outs.get();
    let states = [
        ("accounts", json!(*stores.accounts.get())),
        ("announcements", json!(*stores.announcements.get())),
        ("backlog", json!(*stores.backlog.get())),
        ("board", json!(*stores.board.get())),
        ("config", json!(*stores.configs.get())),
        ("leftoverProcesses", json!(*stores.leftover_processes.get())),
        ("localArtifacts", json!(*stores.local_artifacts.get())),
        ("monitor", json!(*stores.monitor.get())),
        (
            "popOut",
            json!({
                "openInstanceKeys": pop_outs.open_instance_keys.iter().map(|key| (key, true)).collect::<BTreeMap<_, _>>(),
            }),
        ),
        ("project", json!(*stores.projects.get())),
        ("session", json!(*stores.replica.get())),
        (
            "toast",
            json!({ "toasts": toasts.toasts.iter().map(toast_line).collect::<Vec<_>>() }),
        ),
        ("updater", json!(*stores.updater.get())),
        ("usageDashboard", json!(*stores.usage_dashboard.get())),
        (
            "windows",
            json!({
                "windows": board.windows.values().map(|window| window_line(window)).collect::<Vec<_>>(),
                "order": *board.order, "focusedWindowId": board.focused_window_id,
            }),
        ),
        ("workflow", json!(*stores.workflows.get())),
        ("workflowsPage", json!(*stores.workflows_page.get())),
    ];
    let fields = |(name, state)| match plain(state) {
        Value::Object(fields) => (name, fields),
        _ => unreachable!("a state is an object"),
    };
    states.into_iter().map(fields).collect()
}

/// Plays the steps of a case on the real stores, and compares every line. `act` does the steps only this kind of
/// scene has, and says whether it did.
pub fn compare(fixture: &str, act: impl Fn(&Scene, &str, &[Value]) -> bool) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&lines_of(&case, &act));
    }
}

/// What each step of a case does on the real stores.
pub fn lines_of(case: &Case, act: impl Fn(&Scene, &str, &[Value]) -> bool) -> Vec<Vec<Value>> {
    let scene = Scene::new();
    let steps: Vec<Vec<Value>> = case.argument(0);
    let with_looks = steps
        .into_iter()
        .flat_map(|step| [step, vec![json!("see")]]);
    let lines = play(
        &scene.window,
        &with_looks.collect::<Vec<_>>(),
        |step, values| {
            if step == "see" {
                scene.see();
            } else if !act(&scene, step, values) {
                scene.act(step, values);
            }
        },
    );
    let mut lines: Vec<Vec<Value>> = lines.chunks(2).map(<[_]>::concat).collect();
    if !case.is_newer() {
        // With 0.74.0 a project had one board, so which one is open never changed there.
        let is_open_board = |line: &Value| {
            let fields = line[1].as_object();
            line[0] == "board" && fields.is_some_and(|fields| fields.keys().eq(["openBoardId"]))
        };
        let asks_for_boards = |line: &Value| line[0] == "call" && line[1] == "projectBoards.list";
        for lines in &mut lines {
            lines.retain(|line| !is_open_board(line) && !asks_for_boards(line));
        }
    }
    with_unhandled(lines)
}
