//! The window of a scene, what is around it, and the steps that only it knows.

use std::cell::{Cell, RefCell};
use std::future::Future as _;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_port_fixtures::load;
use kangentic_shared_types::ipc;
use kangentic_shared_types::{
    BoardConfigGetShortcutsResultItem, BoardName, SerializedWorkspace, Swimlane, Task,
};
use kangentic_ui_browser::close_browser::close_browser_for_task;
use kangentic_ui_common::outside::{Outside as _, use_outside};
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_hooks::use_link_opener::Links;
use kangentic_ui_kit::link::{Answer, Core, CoreLink, Following, RawUpdate};
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::{Shared, Subscription, rows};
use kangentic_ui_stores_board::screen::{SESSIONS, show_store};
use kangentic_ui_stores_board::sessions::BrowserOpenOptions;
use kangentic_ui_task_detail::TaskDetailHostProvider;
use kangentic_ui_task_detail::app::{
    TaskDetailApp, TaskDetailPage, TaskDetailParts, use_task_detail_app_provider,
};
use kangentic_ui_utils_board::input::overlay_gate::{OverlayEntry, OverlayGate};
use kangentic_ui_utils_board::page::{Clock, Spawn};
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::page::Microtasks;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_window_manager::components::TaskDetailWindow;
use kangentic_ui_window_manager::store::geometry::ContainerSize;
use kangentic_ui_window_manager::store::types::WindowContentKind;
use kangentic_ui_window_manager::store::window_store::{DockEdge, WindowManagerOptions};
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::{
    GateEvent, GatePage, GatePointer, ManagerResizeGate,
};
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    OpenWindow, WindowManager, WindowManagerLayerOptions, WindowsApp, WindowsHost, WindowsParts,
    use_window_manager_provider, use_windows_app_provider,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::changes::{TASK, change};
use super::keyboard::Keyboard;
use super::shared::{self, FakeApp};
use super::stage::{
    Drawn, RootProps, Scene, SceneCore, SceneOutside, Shown, Stage, Subject, read, root, scene_host,
};
use super::views::{Views, links};

const WINDOW: &str = "w-window-1";

pub const WHOLE: Shown = Shown {
    view: |with| {
        rsx! {
            Whole { with: with.clone() }
        }
    },
    step,
};

/// Over the board Escape never closes the window of an open Artifacts view, so only a window of its own hands the view
/// the way to close it.
#[test]
fn only_a_window_of_its_own_lets_the_artifacts_view_close_it() {
    for owns_os_window in [false, true] {
        let stage = Stage::new();
        stage.listen();
        let signals = Rc::new(Cell::new(None));
        let mut dom = VirtualDom::new_with_props(
            root,
            RootProps {
                stage: stage.clone(),
                outside: Rc::new(SceneOutside(
                    stage.fake.toasts.clone(),
                    Rc::clone(&stage.scene),
                )),
                subject: Subject::Component(WHOLE),
                drawn: Drawn::default(),
                signals: signals.clone(),
            },
        );
        let _shown = dom.in_scope(ScopeId::ROOT, || {
            show_store(stage.fake.app.replica.store(), &SESSIONS)
        });
        dom.rebuild_in_place();
        assert!(change(&stage, "opens", &[json!("artifacts")]));
        let mut props = signals.get().unwrap().props;
        let task = recorded_task();
        dom.in_scope(ScopeId::ROOT, || {
            props.set(Some(
                json!({ "task": task, "ownsOsWindow": owns_os_window }),
            ));
        });
        settle(&mut dom, &stage);

        let world = WORLD.with_borrow(Clone::clone).unwrap();
        let close = world
            .views
            .close_window
            .get()
            .expect("the view is not drawn");
        assert_eq!(close.is_some(), owns_os_window);
        if let Some(close) = close {
            stage.scene.take_lines();
            dom.in_scope(ScopeId::ROOT, || close.call(()));
            settle(&mut dom, &stage);
            let lines = stage.scene.take_lines();
            assert!(lines.contains(&json!(["closes"])), "{lines:?}");
        }
    }
}

/// The task of a recorded window with an open Artifacts view.
fn recorded_task() -> Value {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "newer/open-artifacts");
    let steps: Vec<Vec<Value>> = cases[0].argument(0);
    let shown = steps.into_iter().find(|step| step[0] == "show").unwrap();
    shown[1]["task"].clone()
}

/// Lets everything go on that can.
fn settle(dom: &mut VirtualDom, stage: &Stage) {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    for _ in 0..8 {
        stage.scene.work();
        while std::pin::pin!(dom.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }
}

/// What a scene has besides its [`Stage`].
struct World {
    scene: Rc<Scene>,
    app: WindowsApp,
    views: Rc<Views>,
    links: Links,
    detail: TaskDetailApp,
    manager: WindowManager,
    keyboard: Rc<Keyboard>,
    overlay: OverlayEntry,
}

thread_local! {
    /// The world of the scene that plays now. A step can need it before the window is drawn.
    static WORLD: RefCell<Option<Rc<World>>> = const { RefCell::new(None) };
}

/// Only inside the page: the gate of the overlays is the page's own.
fn world(stage: &Stage, overlays: impl FnOnce() -> OverlayGate) -> Rc<World> {
    let known = WORLD.with_borrow(Clone::clone);
    known
        .filter(|world| Rc::ptr_eq(&world.scene, &stage.scene))
        .unwrap_or_else(|| {
            let made = Rc::new(World::new(stage, overlays()));
            WORLD.set(Some(Rc::clone(&made)));
            made
        })
}

impl World {
    fn new(stage: &Stage, overlays: OverlayGate) -> Self {
        let (scene, fake) = (Rc::clone(&stage.scene), Rc::clone(&stage.fake));
        let page = Rc::new(Quiet(Rc::clone(&scene)));
        let trace = Rc::new(TerminalTrace::new(false, Rc::clone(&page) as _));
        let gate = ManagerResizeGate::new(
            Rc::clone(&page) as _,
            Rc::clone(&scene) as _,
            Rc::clone(&page) as _,
            Rc::clone(&trace),
        );
        let views = Rc::<Views>::default();
        let app = WindowsApp::new(WindowsParts {
            layers: Default::default(),
            host: Rc::new(Host(Rc::clone(&fake), Rc::clone(&scene))),
            views: Rc::clone(&views) as _,
            core: Core::new(WindowCore(Rc::clone(&scene))),
            pushes: Rc::clone(&page) as _,
            timers: Rc::clone(&scene) as _,
            closing: Rc::default(),
            resizes: WindowTerminalResizes::new(gate, Rc::clone(&page) as _, Rc::clone(&page) as _),
            layouts: TerminalLayouts::new(
                Rc::clone(&scene) as _,
                Rc::new(BrowserWindow),
                trace,
                Box::new(|| false),
            ),
            overlays: overlays.clone(),
            board: fake.app.board.store().clone(),
            sessions: fake.app.replica.store().clone(),
            configs: fake.configs.store().clone(),
            projects: fake.app.projects.clone(),
            pop_outs: fake.app.pages.pop_outs.clone(),
        });
        let manager = WindowManager::new(WindowManagerOptions {
            id_prefix: "w",
            kind: WindowContentKind::TaskDetail,
            anchor_to_task_id: None,
        });
        manager.open_window(OpenWindow {
            anchor: TASK.to_owned(),
            title: "Task".to_owned(),
            ..OpenWindow::default()
        });
        hush_terminals(stage);
        write_as_recorded(&scene);
        scene.listen_to_reports();
        Self {
            keyboard: Rc::new(Keyboard::new(Rc::clone(&scene))),
            detail: quiet_detail(&fake.app, page),
            overlay: overlays.create_overlay_entry(),
            links: links(
                &app,
                &fake.app.replica,
                &scene,
                Rc::new(Quiet(Rc::clone(&scene))),
            ),
            views,
            scene,
            app,
            manager,
        }
    }
}

/// The recorder writes nothing down when the terminals are told of a new size. `gate.rs` has when that is.
fn hush_terminals(stage: &Stage) {
    let note = &stage.fake.elsewhere.note;
    let hears = note.take();
    note.replace(hears.map(|hears| -> Rc<dyn Fn(Value)> {
        Rc::new(move |line| {
            if line != json!(["terminals resize"]) {
                hears(line);
            }
        })
    }));
}

fn quiet_detail(app: &TaskDetailApp, page: Rc<Quiet>) -> TaskDetailApp {
    TaskDetailApp::new(TaskDetailParts {
        core: app.core.clone(),
        window: app.window.clone(),
        board: app.board.clone(),
        backlog: app.backlog.clone(),
        sessions: app.sessions.clone(),
        replica: app.replica.clone(),
        configs: app.configs.clone(),
        projects: app.projects.clone(),
        pages: app.pages.clone(),
        captures: app.captures.clone(),
        finds: app.finds.clone(),
        timers: app.timers.clone(),
        computer: app.computer.clone(),
        elsewhere: app.elsewhere.clone(),
        page,
    })
}

/// What the window itself asks as it opens, in the order of its hooks.
const OWN_QUESTIONS: [&str; 5] = [
    "attachments.list",
    "git.listBranches",
    "projects.probePath",
    "git.resolveRef",
    "sessions.reconcile",
];

/// Writes the window's own questions after those of its parts, where nothing else was written between them. The
/// original asks in that order because an effect of a parent runs after those of its children, and here it runs
/// before them. The answers do not depend on each other.
///
/// It also writes three things as the player reads them: it skips an `error` of the original, which here is the one save
/// that fails, an argument left out before another one is `undefined` in a recording, and `shared` has no name for the
/// question of a task that opens.
fn write_as_recorded(scene: &Rc<Scene>) {
    let lines = Arc::clone(&scene.lines);
    let order = std::future::poll_fn(move |_| {
        let mut lines = lines.lock().unwrap();
        lines.retain(|line| *line != json!(["error"]));
        for opened in lines
            .iter_mut()
            .filter(|line| line[1] == ipc::SESSION_RESUME_ON_OPEN)
        {
            opened[1] = json!("sessions.resumeOnOpen");
        }
        for resumed in lines.iter_mut().filter(|line| line[1] == "sessions.resume") {
            if resumed[3].is_null() {
                resumed[3] = json!({ "$js": "undefined" });
            }
        }
        for calls in lines.chunk_by_mut(|left, right| left[0] == "call" && right[0] == "call") {
            // The header asks this too. The window itself does only with the row that shows the branches.
            let has_form = calls.iter().any(|call| call[1] == "git.listBranches");
            let is_own = |own: &str| has_form || own != "git.resolveRef";
            calls.sort_by_key(|call| {
                OWN_QUESTIONS
                    .iter()
                    .position(|own| call[1] == *own && is_own(own))
            });
        }
        Poll::Pending
    });
    shared::Host::spawn(&**scene, Box::pin(order));
}

/// The core of a scene, with the calls whose names `shared` does not know.
struct WindowCore(Rc<Scene>);

impl CoreLink for WindowCore {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        let name = match name {
            ipc::BROWSER_POP_OUT_NAVIGATE => "browser.navigatePopOut",
            ipc::BROWSER_PANE_USER_CLOSE => "browser.closePaneByUser",
            ipc::SHELL_EXEC => "shell.exec",
            known => known,
        };
        SceneCore(Rc::clone(&self.0)).request(name, params)
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}

/// The page of a scene, for what is not written down.
struct Quiet(Rc<Scene>);

impl TaskDetailPage for Quiet {
    fn write_clipboard(&self, text: &str) {
        self.0.write_clipboard(text);
    }
    fn copy_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.0.copy_text(text)
    }
    fn refit_terminals(&self) {}
    fn next_frame(&self, run: Box<dyn FnOnce()>) -> Subscription {
        self.0.next_frame(run)
    }
}

impl GatePage for Quiet {
    fn listen(&self, _: GateEvent, _: Box<dyn Fn(Option<GatePointer>)>) -> Subscription {
        Subscription::new(|| {})
    }
    fn resize_terminals(&self) {}
}

impl Microtasks for Quiet {
    fn queue_microtask(&self, run: Box<dyn FnOnce()>) {
        shared::Host::spawn(&*self.0, Box::pin(async { run() }));
    }
}

impl Clock for Quiet {
    fn now(&self) -> i64 {
        0
    }
}

impl Spawn for Quiet {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        shared::Host::spawn(&*self.0, work);
    }
}

impl Pushes for Quiet {
    fn hear(&self, _: &'static str, _: Box<dyn Fn(Value)>) -> Subscription {
        Subscription::new(|| {})
    }
}

/// What a task window does to the rest of the app. The other actions are for the bridges of the board.
struct Host(Rc<FakeApp>, Rc<Scene>);

impl WindowsHost for Host {
    fn now(&self) -> i64 {
        self.0.window.now.get()
    }
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        shared::Host::spawn(&*self.1, work);
    }
    fn add_toast(&self, toast: NewToast) {
        self.0.toasts.add_toast(toast);
    }
    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.1.note(json!(["reported", area, operation]));
    }
    fn close_browser_for_task(&self, task_id: &str, project_id: &str) {
        let (task_id, project_id) = (task_id.to_owned(), Some(project_id.to_owned()));
        let app = &self.0.app;
        let window = Rc::clone(&self.0.window) as _;
        drop(close_browser_for_task(
            &Core::new(WindowCore(Rc::clone(&self.1))),
            &window,
            &app.sessions,
            task_id,
            project_id,
        ));
    }
    fn open_project(&self, _: &str) {
        unreachable!()
    }
    fn load_archived_tasks(&self) -> LocalBoxFuture<'static, ()> {
        unreachable!()
    }
    fn show_board_of_task(&self, _: &str) {
        unreachable!()
    }
    fn set_detail_task_id(&self, _: Option<&str>) {
        unreachable!()
    }
    fn clear_conversation(&self) {
        unreachable!()
    }
    fn resume_on_open(&self, _: &str, _: &str) {
        unreachable!()
    }
    fn set_browser_open(&self, _: &str, _: bool, _: &BrowserOpenOptions) {
        unreachable!()
    }
    fn save_workspace_for_project(&self, _: &str, _: SerializedWorkspace) {
        unreachable!()
    }
    fn flush_workspace_for_project(&self, _: &str, _: SerializedWorkspace) {
        unreachable!()
    }
}

/// What a scene changes about the host of the window.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct HostChange {
    project_id: Option<String>,
    swimlanes: Option<Vec<Swimlane>>,
    boards: Vec<BoardName>,
    shortcuts: Vec<BoardConfigGetShortcutsResultItem>,
    shortcuts_suppressed: bool,
    browser_enabled: Option<bool>,
}

/// `Shows` of the recorder.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shows {
    task: Task,
    is_focused: Option<bool>,
    #[serde(default)]
    is_maximized: bool,
    #[serde(default)]
    initial_edit: bool,
    retained_project_id: Option<String>,
    #[serde(default)]
    parked: bool,
    #[serde(default)]
    owns_os_window: bool,
    #[serde(default)]
    host: HostChange,
}

/// The columns of the recorder.
fn lanes() -> Vec<Swimlane> {
    let lanes = [
        ("todo", "To Do", Some("todo"), "main"),
        ("executing", "Executing", None, "main"),
        ("review", "Code Review", None, "isolated"),
        ("done", "Done", Some("done"), "main"),
    ];
    let lane = |(position, (id, name, role, session_target))| {
        read(&json!({
            "id": id, "name": name, "description": null, "role": role, "position": position, "color": "#000000",
            "icon": null, "is_archived": false, "is_ghost": false, "permission_mode": null, "auto_spawn": false,
            "auto_command": null, "auto_command_mode": "immediate", "plan_exit_target_id": null,
            "agent_override": null, "model_override": null, "effort_override": null, "handoff_context": false,
            "session_target": session_target, "session_spawn_strategy": "create_or_resume",
            "first_message_enabled": false, "first_message": null, "first_message_filter": null,
            "first_message_condition": null, "plan_approval": "manual", "max_agents": null,
            "created_at": "2026-01-01T00:00:00.000Z",
        }))
    };
    lanes.into_iter().enumerate().map(lane).collect()
}

#[component]
fn Whole(with: Value) -> Element {
    let given = use_context::<RootProps>();
    let outside = use_outside();
    let world = use_hook(|| world(&given.stage, || outside.overlay_gate()));
    use_windows_app_provider(|| world.app.clone());
    use_task_detail_app_provider(|| world.detail.clone());
    use_context_provider(|| world.links.clone());
    use_context_provider(|| Shortcuts {
        config: world.app.configs.clone(),
        rebind: Rc::default(),
        page: Rc::clone(&world.keyboard) as _,
        is_mac: false,
    });
    let shows: Shows = read(&with);
    let mut host = scene_host();
    // A host has the same functions for as long as it lives.
    host.actions = use_hook(|| Rc::clone(&host.actions));
    if let Some(project_id) = shows.host.project_id {
        host.project_id = project_id;
    }
    host.swimlanes = rows(shows.host.swimlanes.unwrap_or_else(lanes)).into();
    host.boards = shows.host.boards;
    host.shortcuts = Shared::new(shows.host.shortcuts);
    host.shortcuts_suppressed = shows.host.shortcuts_suppressed;
    if let Some(browser_enabled) = shows.host.browser_enabled {
        let mut config = (*host.config).clone();
        config.browser_enabled = browser_enabled;
        host.config = Rc::new(config);
    }
    let layer = WindowManagerLayerOptions {
        min_size: ContainerSize {
            width: 300.0,
            height: 200.0,
        },
        owns_os_window: shows.owns_os_window,
        ..WindowManagerLayerOptions::default()
    };
    use_window_manager_provider(&world.manager, &layer);
    let (drags, closes) = (Rc::clone(&world.scene), Rc::clone(&world.scene));
    let title_bar_pointer_down = use_callback(move |_| drags.note(json!(["drags"])));
    let request_close = use_callback(move |()| closes.note(json!(["closes"])));
    rsx! {
        TaskDetailHostProvider { value: host,
            TaskDetailWindow {
                task: Shared::new(shows.task),
                window_id: WINDOW,
                is_focused: shows.is_focused.unwrap_or(true),
                is_maximized: shows.is_maximized,
                initial_edit: shows.initial_edit,
                title_bar_pointer_down,
                request_close,
                retained_project_id: shows.retained_project_id,
                parked: shows.parked,
            }
        }
    }
}

fn step(stage: &Stage, name: &str, values: &[Value]) {
    if change(stage, name, values) {
        return;
    }
    let world = world(stage, || {
        SceneOutside(stage.fake.toasts.clone(), Rc::clone(&stage.scene)).overlay_gate()
    });
    let sessions = &stage.fake.app.replica;
    let text = |at: usize| values.get(at).and_then(Value::as_str).unwrap_or_default();
    match name {
        "hits" => {
            let (key, held) = (text(0), text(1));
            let is_letter =
                key.len() == 1 && key.starts_with(|key: char| key.is_ascii_alphabetic());
            let code = if is_letter {
                format!("Key{}", key.to_uppercase())
            } else {
                key.to_owned()
            };
            let pressed = json!({
                "key": key,
                "code": code,
                "ctrlKey": held.contains("Ctrl"),
                "shiftKey": held.contains("Shift"),
                "altKey": held.contains("Alt"),
                "metaKey": false,
            });
            let is_repeat = values.get(2).is_some_and(|repeat| repeat == true);
            world.keyboard.press(read(&pressed), is_repeat);
        }
        "overlay" if values[0] == true => world.overlay.open(),
        "overlay" => world.overlay.close(),
        "drawer" => world.views.has_drawer.set(values[0] == true),
        "link" => {
            let scene = Rc::clone(&world.scene);
            let outside = Rc::new(move |url: &str| scene.note(json!(["outside", url])));
            let is_taken = world
                .links
                .browsers
                .open(TASK, "https://example.com/pull/44", outside);
            world.scene.note(json!(["link", is_taken]));
        }
        "dismiss" => world.app.layers.closers.request_close(WINDOW),
        "layer" => match text(0) {
            "openWindow" => {
                world.manager.open_window(read(&values[1]));
            }
            "dockWindow" => {
                let is_left = text(2) == "left";
                let edge = if is_left {
                    DockEdge::Left
                } else {
                    DockEdge::Right
                };
                world.manager.dock_window(text(1), edge);
            }
            "untileWindow" => world.manager.untile_window(text(1)),
            other => unreachable!("{other}"),
        },
        "where" => {
            let state = world.manager.get().window(WINDOW).unwrap().state;
            world.scene.note(json!(["window", state]));
        }
        "open" => {
            let state = sessions.store().get();
            let mut open = Vec::new();
            for (name, tasks) in [
                ("browser", &state.browser_open_tasks),
                ("changes", &state.changes_open_tasks),
                ("shell", &state.shell_open_entities),
                ("artifacts", &state.artifacts_open_tasks),
            ] {
                if tasks.contains(TASK) {
                    open.push(name);
                }
            }
            world.scene.note(json!(["open", open]));
        }
        "claims" => {
            let claims = json!(sessions.store().get().dialog_session_ids);
            world.scene.note(json!(["claims", claims]));
        }
        "toasts" => world.scene.note(json!(["toasts", stage.toasts()])),
        other => unreachable!("{other}"),
    }
}
