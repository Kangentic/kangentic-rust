//! What ties the windows to the stores. `fixtures/record/bridges.ts` says what the steps do and what is written down.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{AppConfig, SerializedWorkspace, Task, WindowLightDismiss};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::pop_out::PopOutState;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastStay};
use kangentic_ui_stores_board::sessions::{BrowserOpenOptions, TaskRequest};
use kangentic_ui_stores_board::{
    BoardState, Ids, SessionState, Shared, State, Store, Subscription,
};
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_text::page::Timers;
use kangentic_ui_window_manager::bridge::pane_open_action::{
    PaneOpenFacts, resolve_pane_open_action,
};
use kangentic_ui_window_manager::bridge::use_click_outside_to_close::{
    DeadSpaceClicks, DismissScope, PressTarget, close_by_click,
};
use kangentic_ui_window_manager::bridge::use_window_focus_reconcile::{
    WindowFocusReconcile, is_focus_lost, terminal_selector,
};
use kangentic_ui_window_manager::bridge::window_parking::should_park_task_detail_window_on_close;
use kangentic_ui_window_manager::components::BoardBridges;
use kangentic_ui_window_manager::components::use_board_task_window;
use kangentic_ui_window_manager::dnd::gesture_page::Pointer;
use kangentic_ui_window_manager::persistence::restore_workspace::{
    restore_workspace_for_project, resume_restored_tasks,
};
use kangentic_ui_window_manager::persistence::workspace_saver::{WorkspaceSaver, WorkspaceTarget};
use kangentic_ui_window_manager::store::types::WindowMap;
use kangentic_ui_window_manager::{
    ManagedWindow, OpenWindow, WindowManager, WindowManagerLayerOptions, WindowManagers,
    WindowsApp, WindowsHost, WindowsParts, use_window_manager_provider, use_windows_app,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::gate::{FakeWindow, resizes_of};
use super::markup::{FakeViews, use_page};
use super::pieces::pieces;
use super::scene::{Scene, SceneLink, Step, read};
use super::{cases, samples, store};

#[derive(Deserialize)]
struct FakeTask {
    id: String,
    #[serde(default = "todo")]
    lane: String,
    #[serde(default)]
    archived: bool,
}

fn todo() -> String {
    "todo".to_owned()
}

#[derive(Deserialize)]
pub struct FakeSession {
    pub id: String,
    #[serde(alias = "taskId")]
    pub task: String,
    pub status: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct World {
    project: Option<String>,
    tasks: Vec<FakeTask>,
    archived: Vec<FakeTask>,
    all_archived: bool,
    sessions: Vec<FakeSession>,
}

fn tasks(all: Vec<FakeTask>) -> Vec<Shared<Task>> {
    let task = |FakeTask { id, lane, archived }| {
        let archived_at = archived.then_some("2026-04-30T00:00:00Z");
        let title = format!("Task {id}");
        samples::task(&json!({
            "id": id, "title": title, "swimlane_id": lane, "archived_at": archived_at,
        }))
        .into()
    };
    all.into_iter().map(task).collect()
}

/// The stores of a scene, whose actions mostly only write down that they were called.
#[derive(Clone, Default)]
pub struct Stores {
    scene: Rc<Scene>,
    layers: WindowManagers,
    board: Store<BoardState>,
    pub sessions: Store<SessionState>,
    configs: Store<ConfigState>,
    projects: Store<ProjectsState>,
    pop_outs: Store<PopOutState>,
    /// What a click on the last toast does.
    on_open: Rc<RefCell<Option<Callback>>>,
}

impl Stores {
    fn new(world: World) -> Self {
        let stores = Self::default();
        stores.set_lanes(&[
            ("todo", Some("todo")),
            ("doing", None),
            ("done", Some("done")),
        ]);
        stores.set_tasks(world.tasks);
        stores.set_archived(world.archived, world.all_archived);
        stores.set_sessions(world.sessions);
        stores.set_project(world.project.as_deref());
        stores
    }

    fn set_lanes(&self, lanes: &[(&str, Option<&str>)]) {
        let lane = |(id, role): &_| samples::swimlane(&json!({ "id": id, "role": role })).into();
        let lanes = lanes.iter().map(lane).collect();
        self.board.set(|state| state.swimlanes = Shared::new(lanes));
    }

    fn set_tasks(&self, all: Vec<FakeTask>) {
        self.board
            .set(|state| state.tasks = Shared::new(tasks(all)));
    }

    fn set_archived(&self, all: Vec<FakeTask>, is_whole: bool) {
        self.board.set(|state| {
            state.archived_tasks = Shared::new(tasks(all));
            state.archived_fully_loaded = is_whole;
        });
    }

    pub fn set_sessions(&self, all: Vec<FakeSession>) {
        let session = |FakeSession { id, task, status }| {
            let status = status.as_deref().unwrap_or("running");
            let session = samples::session(&json!({ "id": id, "taskId": task, "status": status }));
            Shared::new(session)
        };
        let made: Vec<_> = all.into_iter().map(session).collect();
        self.sessions.set(|state| {
            let by_task = made
                .iter()
                .map(|session| (session.task_id.clone(), session.clone()));
            state.session_by_task_id = Shared::new(by_task.collect());
            state.sessions = Shared::new(made);
        });
    }

    pub fn set_project(&self, id: Option<&str>) {
        self.projects
            .set(|state| state.current_project = id.map(|id| samples::project(id).into()));
    }

    fn app(&self) -> WindowsApp {
        self.app_with(FakeViews::default())
    }

    pub fn app_with(&self, views: FakeViews) -> WindowsApp {
        let scene = &self.scene;
        let (resizes, layouts) = resizes_of(&Rc::new(FakeWindow::default()));
        WindowsApp::new(WindowsParts {
            resizes,
            layouts,
            layers: self.layers.clone(),
            host: Rc::new(self.clone()),
            views: Rc::new(views),
            core: Core::new(SceneLink(Rc::clone(scene))),
            pushes: Rc::clone(scene) as _,
            timers: Rc::clone(scene) as _,
            closing: Rc::default(),
            overlays: OverlayGate::default(),
            board: self.board.clone(),
            sessions: self.sessions.clone(),
            configs: self.configs.clone(),
            projects: self.projects.clone(),
            pop_outs: self.pop_outs.clone(),
        })
    }

    fn layer(&self, prefix: &str) -> WindowManager {
        let layer = self
            .layers
            .all()
            .into_iter()
            .find(|layer| layer.options().id_prefix.trim_end_matches('-') == prefix);
        layer.expect("a layer").clone()
    }

    /// Writes down each change of what can be seen, at the moment it comes.
    fn watch(&self) -> Vec<Subscription> {
        let layers = self.layers.all().into_iter().map(|layer| {
            let (name, state) = (
                format!("windows {}", layer.options().id_prefix),
                layer.store().clone(),
            );
            self.watch_one(&name, layer.store(), move || {
                windows_of(&state.get().windows, &state)
            })
        });
        let mut watches: Vec<_> = layers.collect();
        let sessions = self.sessions.clone();
        watches.push(self.watch_one("sessions", &self.sessions, move || {
            session_part(&sessions.get())
        }));
        watches
    }

    fn watch_one<S: State>(
        &self,
        name: &str,
        store: &Store<S>,
        read: impl Fn() -> Value + 'static,
    ) -> Subscription {
        let (scene, name) = (Rc::clone(&self.scene), name.to_owned());
        let last = RefCell::new(read());
        store.subscribe(move |_, _| {
            let now = read();
            if last.replace(now.clone()) != now {
                scene.note(json!([name, now]));
            }
        })
    }
}

fn windows_of(
    windows: &WindowMap,
    store: &Store<kangentic_ui_window_manager::store::window_store::WindowStoreState>,
) -> Value {
    let window = |window: &Shared<ManagedWindow>| {
        let mut seen = json!({
            "id": window.id, "kind": window.kind, "anchor": window.anchor, "sessionId": window.session_id,
            "title": window.title, "state": window.state, "zIndex": window.z_index,
        });
        let more = [
            ("initialEdit", json!(window.initial_edit.then_some(true))),
            ("openedDone", json!(window.opened_done.then_some(true))),
            (
                "skipEnterAnimation",
                json!(window.skip_enter_animation.then_some(true)),
            ),
            ("retainedProjectId", json!(window.retained_project_id)),
            ("parked", json!(window.parked.then_some(true))),
            ("guestPendingUntil", json!(window.guest_pending_until)),
            ("conversationTab", json!(window.conversation_tab)),
        ];
        for (name, value) in more {
            if !value.is_null() {
                seen[name] = value;
            }
        }
        seen
    };
    let state = store.get();
    json!({
        "windows": windows.values().map(window).collect::<Vec<_>>(),
        "focusedWindowId": state.focused_window_id, "order": *state.order,
    })
}

fn session_part(state: &SessionState) -> Value {
    let sorted = |ids: &Ids| {
        let mut ids: Vec<String> = ids.iter().cloned().collect();
        ids.sort();
        ids
    };
    json!({
        "detailTaskId": state.detail_task_id, "conversationSessionId": state.conversation_session_id,
        "conversationTab": state.conversation_tab, "dialogSessionIds": *state.dialog_session_ids,
        "open": sorted(&state.browser_open_tasks), "held": sorted(&state.browser_held_tasks),
        "pendingOpenTaskId": state.pending_open_task_id,
        "browserUrlRefreshTokens": *state.browser_url_refresh_tokens,
    })
}

fn put(ids: &mut Ids, id: &str, is_in: bool) {
    ids.change(|ids| {
        if is_in {
            ids.insert(id.to_owned());
        } else {
            ids.shift_remove(id);
        }
    });
}

impl WindowsHost for Stores {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a scene waits whole milliseconds"
    )]
    fn now(&self) -> i64 {
        Timers::now(&*self.scene) as i64
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.scene.work_on(work);
    }

    fn add_toast(&self, toast: NewToast) {
        let mut shown =
            json!({ "title": toast.title, "message": toast.message, "variant": toast.variant });
        // The original names none of these for a toast that stays the usual time.
        if !matches!(toast.stay, ToastStay::Timed { duration_ms: None }) {
            shown["stay"] = json!(format!("{:?}", toast.stay));
        }
        self.scene
            .note(json!(["toast", shown, toast.on_open.is_some()]));
        self.on_open.replace(toast.on_open);
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _error: &CaughtError) {
        self.scene.note(json!(["report", area, operation]));
    }

    fn open_project(&self, project_id: &str) {
        self.scene.note(json!(["open project", project_id]));
    }

    fn show_board_of_task(&self, task_id: &str) {
        self.scene.note(json!(["show board of", task_id]));
    }

    fn load_archived_tasks(&self) -> LocalBoxFuture<'static, ()> {
        let (answer, stores) = (
            self.scene.call("tasks.listArchived", Vec::new()),
            self.clone(),
        );
        answer
            .map(move |answer| {
                if let Ok(answer) = answer {
                    stores.set_archived(read(&[answer["archived"].clone()], 0), true);
                }
            })
            .boxed_local()
    }

    fn set_detail_task_id(&self, task_id: Option<&str>) {
        self.scene.note(json!(["detail", task_id]));
        self.sessions
            .set(|state| state.detail_task_id = task_id.map(str::to_owned));
    }

    fn clear_conversation(&self) {
        self.scene.note(json!(["conversation", null]));
        self.sessions
            .set(|state| state.conversation_session_id = None);
    }

    fn resume_on_open(&self, task_id: &str, project_id: &str) {
        self.scene.note(json!(["resume", task_id, project_id]));
    }

    fn close_browser_for_task(&self, _task_id: &str, _project_id: &str) {
        unreachable!("no scene draws a task here")
    }

    fn set_browser_open(&self, owner_key: &str, open: bool, options: &BrowserOpenOptions) {
        let line = json!(["browser", owner_key, open, options.hold, options.project_id]);
        self.scene.note(line);
        self.sessions.set(|state| {
            put(&mut state.browser_open_tasks, owner_key, open);
            put(&mut state.browser_held_tasks, owner_key, options.hold);
        });
    }

    fn save_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.scene.note(json!(["save", project_id, workspace]));
    }

    fn flush_workspace_for_project(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.scene.note(json!(["save now", project_id, workspace]));
    }
}

/// The bridges, in the layer of the board.
#[expect(non_snake_case, reason = "a component")]
fn Bridges() -> Element {
    let app = use_windows_app();
    use_window_manager_provider(&app.layers.board, &WindowManagerLayerOptions::default());
    rsx! {
        BoardBridges {}
    }
}

#[test]
fn the_bridges_of_the_board() {
    for case in cases("board-bridges").chain(cases("newer/board-bridges")) {
        let stores = Stores::new(case.argument(0));
        let _watches = stores.watch();
        let app = stores.app();
        let mounts = RefCell::new(HashMap::<String, Subscription>::new());
        let layer = |prefix: &str, is_mounted: bool| {
            let before = mounts.borrow_mut().remove(prefix);
            drop(before);
            if is_mounted {
                let mount = stores.layers.mounts.mark_mounted(&stores.layer(prefix));
                mounts.borrow_mut().insert(prefix.to_owned(), mount);
            }
        };
        layer("board", true);
        let set = |change: &dyn Fn(&mut SessionState)| drop(stores.sessions.set(change));
        let ids = |values: &[Value], index| {
            Ids::new(read::<Vec<String>>(values, index).into_iter().collect())
        };
        let left = stores
            .scene
            .play(&case.argument::<Vec<Step>>(1), |name, values| match name {
                "mount" => {
                    let mut dom = VirtualDom::new(Bridges).with_root_context(app.clone());
                    dom.rebuild_in_place();
                    stores.scene.dom.replace(Some(dom));
                }
                "unmount" => drop(stores.scene.dom.take()),
                "project" => stores.set_project(read::<Option<String>>(values, 0).as_deref()),
                "closing" => app.closing.mark(),
                "lanes" => {
                    let lanes: Vec<(String, Option<String>)> = read(values, 0);
                    let lanes: Vec<_> = lanes
                        .iter()
                        .map(|(id, role)| (id.as_str(), role.as_deref()))
                        .collect();
                    stores.set_lanes(&lanes);
                }
                "tasks" => stores.set_tasks(read(values, 0)),
                "archived" => stores.set_archived(read(values, 0), read(values, 1)),
                "sessions" => stores.set_sessions(read(values, 0)),
                "completing" => {
                    let completing = ids(values, 0);
                    stores
                        .board
                        .set(|state| state.completing_task_ids = completing);
                }
                "detail" => set(&|state| {
                    state.detail_task_id = read(values, 0);
                    state.detail_task_initial_edit = values.get(1) == Some(&true.into());
                }),
                "board asked" => set(&|state| {
                    let task_id = read(values, 0);
                    state.task_board_request = Some(Shared::new(TaskRequest { task_id }));
                }),
                "conversation" => set(&|state| {
                    state.conversation_session_id = read(values, 0);
                    state.conversation_request_id = read(values, 1);
                    state.conversation_tab = read::<Option<_>>(values, 2).map(Shared::new);
                }),
                "dialogs" => set(&|state| state.dialog_session_ids = Shared::new(read(values, 0))),
                "panes" => set(&|state| {
                    state.browser_open_tasks = ids(values, 0);
                    state.browser_held_tasks = ids(values, 1);
                    let guests = read::<Vec<String>>(values, 2).into_iter().map(|id| (id, 1));
                    state.browser_guest_tasks = Shared::new(guests.collect());
                }),
                "popped" => {
                    let open: Vec<String> = read(values, 0);
                    stores.pop_outs.set(|state| state.set_open(open));
                }
                "layer" => layer(&read::<String>(values, 0), read(values, 1)),
                "push" => stores.scene.push(&read::<String>(values, 0), &values[1..]),
                "do" => {
                    let action = store::Step(values[1..].to_vec());
                    store::act(&stores.layer(&read::<String>(values, 0)), &action);
                }
                "click" => {
                    let on_open = stores.on_open.borrow().clone();
                    if let Some(on_open) = on_open {
                        on_open.run();
                    }
                }
                other => panic!("no step {other}"),
            });
        case.assert_returns(&left);
        drop(stores.scene.dom.take());
    }
}

/// The first window of the board, with what the app gives it.
#[expect(non_snake_case, reason = "a component")]
fn Content() -> Element {
    let app: WindowsApp = use_context();
    use_page(|| app.clone());
    use_window_manager_provider(&app.layers.board, &WindowManagerLayerOptions::default());
    let window = use_store(app.layers.board.store(), |state| {
        state.window("board-window-1").cloned()
    });
    rsx! {
        if let Some(window) = window {
            BoardWindow { window }
        }
    }
}

/// Draws what the window of the task is given.
#[component]
fn BoardWindow(window: Shared<ManagedWindow>) -> Element {
    let (press, close) = (use_callback(|_| {}), use_callback(|()| {}));
    let given = use_board_task_window(&window, (true, false), press, close).map(|of| {
        json!({
            "title": of.task.title, "lane": of.task.swimlane_id, "windowId": of.window_id, "isFocused": of.is_focused,
            "isMaximized": of.is_maximized, "initialEdit": of.initial_edit, "retainedProjectId": of.retained_project_id,
            "parked": of.parked,
        })
    });
    rsx! {
        if let Some(given) = given {
            p { {given.to_string()} }
        }
    }
}

#[test]
fn the_task_a_window_shows() {
    for case in cases("window-content") {
        let stores = Stores::new(case.argument(0));
        stores.layers.board.open_window(OpenWindow {
            anchor: "a".to_owned(),
            title: "a".to_owned(),
            initial_edit: true,
            ..OpenWindow::default()
        });
        let app = stores.app();
        let board = stores.board.clone();
        let _watch = stores.watch_one("viewers", &stores.board, move || {
            json!(board.get().archive_viewers)
        });
        let dom = &stores.scene.dom;
        let left = stores
            .scene
            .play(&case.argument::<Vec<Step>>(1), |name, values| match name {
                "mount" => {
                    let mut page = VirtualDom::new(Content).with_root_context(app.clone());
                    page.rebuild_in_place();
                    dom.replace(Some(page));
                }
                "unmount" => drop(dom.take()),
                "tasks" => stores.set_tasks(read(values, 0)),
                "archived" => stores.set_archived(read(values, 0), read(values, 1)),
                "keep" => stores.layers.retained_tasks.capture(tasks(read(values, 0))),
                "do" => drop(store::act(
                    &stores.layers.board,
                    &store::Step(values.to_vec()),
                )),
                "look" => {
                    let html = dioxus_ssr::render(dom.borrow().as_ref().expect("a page"));
                    let shown = pieces(&html)
                        .into_iter()
                        .find(|piece| piece.starts_with('{'));
                    let shown =
                        shown.map(|piece| serde_json::from_str::<Value>(&piece).expect("JSON"));
                    stores.scene.note(json!(["look", shown]));
                }
                other => panic!("no step {other}"),
            });
        case.assert_returns(&left);
        drop(dom.take());
    }
}

#[test]
fn bringing_the_windows_back() {
    for case in cases("restore-workspace") {
        let stores = Stores::new(case.argument(0));
        let _watches = stores.watch();
        let app = stores.app();
        stores.configs.set(|state| {
            state.config.change(|config: &mut AppConfig| {
                config.workspace_by_project = case.argument(1);
            });
        });
        let waits = Rc::new(RefCell::new(HashMap::<String, Subscription>::new()));
        let left = stores
            .scene
            .play(&case.argument::<Vec<Step>>(2), |name, values| match name {
                "sessions" => stores.set_sessions(read(values, 0)),
                "tasks" => stores.set_tasks(read(values, 0)),
                "project" => stores.set_project(read::<Option<String>>(values, 0).as_deref()),
                "listen" => {
                    let name: String = read(values, 0);
                    let (stopped, started): (Option<String>, Option<String>) =
                        (read(values, 1), read(values, 2));
                    let (scene, held, restores) = (
                        Rc::clone(&stores.scene),
                        Rc::clone(&waits),
                        stores.layers.restores.clone(),
                    );
                    let own = name.clone();
                    let wait = stores.layers.restores.subscribe(move |id| {
                        scene.note(json!(["restored", own, id]));
                        if let Some(stopped) = &stopped {
                            let stops = held.borrow_mut().remove(stopped);
                            drop(stops);
                        }
                        if let Some(started) = &started
                            && !held.borrow().contains_key(started)
                        {
                            let (scene, name) = (Rc::clone(&scene), started.clone());
                            let wait =
                                restores.subscribe(move |_| scene.note(json!(["restored", name])));
                            held.borrow_mut().insert(started.clone(), wait);
                        }
                    });
                    waits.borrow_mut().insert(name, wait);
                }
                "restore" => restore_workspace_for_project(&app, &read::<String>(values, 0)),
                "resume" => resume_restored_tasks(&app, &read::<String>(values, 0)),
                "do" => drop(store::act(
                    &stores.layers.board,
                    &store::Step(values.to_vec()),
                )),
                other => panic!("no step {other}"),
            });
        case.assert_returns(&left);
        waits.take();
    }
}

/// A project that a step can change, and nothing to save but its name.
#[derive(Clone)]
struct NamedProject {
    scene: Rc<Scene>,
    project: Rc<RefCell<Option<String>>>,
}

impl WorkspaceTarget for NamedProject {
    fn project_id(&self) -> Option<String> {
        self.project.borrow().clone()
    }

    fn workspace(&self) -> SerializedWorkspace {
        WindowManagers::default().board.serialize_workspace()
    }

    fn save(&self, project_id: &str, _workspace: SerializedWorkspace) {
        self.scene.note(json!(["save", project_id]));
    }
}

/// The same, with a way to save at once.
struct SavesAtOnce(NamedProject);

impl WorkspaceTarget for SavesAtOnce {
    fn project_id(&self) -> Option<String> {
        self.0.project_id()
    }

    fn workspace(&self) -> SerializedWorkspace {
        self.0.workspace()
    }

    fn save(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.0.save(project_id, workspace);
    }

    fn save_now(&self, project_id: &str, _workspace: SerializedWorkspace) {
        self.0.scene.note(json!(["save now", project_id]));
    }
}

#[test]
fn when_the_windows_are_saved() {
    for case in cases("workspace-saver") {
        let target = NamedProject {
            scene: Rc::default(),
            project: Rc::new(RefCell::new(Some("p".to_owned()))),
        };
        let (scene, project) = (Rc::clone(&target.scene), Rc::clone(&target.project));
        let timers = Rc::clone(&scene) as Rc<dyn Timers>;
        let saver = if case.argument(1) {
            WorkspaceSaver::new(SavesAtOnce(target), timers)
        } else {
            WorkspaceSaver::new(target, timers)
        };
        let saver = RefCell::new(Some(saver));
        let with = |act: fn(&WorkspaceSaver)| act(saver.borrow().as_ref().expect("a saver"));
        let left = scene.play(&case.argument::<Vec<Step>>(0), |name, values| match name {
            "project" => drop(project.replace(read(values, 0))),
            "change" => with(WorkspaceSaver::on_change),
            "flush" => with(WorkspaceSaver::flush),
            "flush pending" => with(WorkspaceSaver::flush_pending),
            "dispose" => drop(saver.take()),
            other => panic!("no step {other}"),
        });
        case.assert_returns(&left);
    }
}

/// What is around an element of the page, whose layer it is in, and its cursor.
#[derive(Deserialize)]
struct FakeElement {
    #[serde(default, rename = "in")]
    around: Vec<String>,
    /// The board's when nothing is said, and `null` is nobody's.
    #[serde(default = "board_layer")]
    layer: Option<String>,
    cursor: Option<String>,
}

fn board_layer() -> Option<String> {
    Some("board".to_owned())
}

impl PressTarget for FakeElement {
    fn is_in(&self, selector: &str) -> bool {
        selector
            .split(", ")
            .any(|one| self.around.iter().any(|around| around == one))
    }

    fn dismiss_layer(&self) -> Option<String> {
        self.layer.clone()
    }

    fn cursor(&self) -> String {
        self.cursor.clone().unwrap_or_else(|| "auto".to_owned())
    }
}

#[test]
fn a_click_outside_the_windows() {
    let scopes = [
        DismissScope::Board,
        DismissScope::Monitor,
        DismissScope::KnowledgeGraph,
        DismissScope::Workflows,
    ];
    for case in cases("click-outside") {
        let named: String = case.argument(0);
        let scope = scopes.into_iter().find(|scope| scope.name() == named);
        let scope = scope.expect("a layer");
        let (scene, clicks) = (Rc::new(Scene::default()), DeadSpaceClicks::default());
        let (menu, overlay) = (Cell::new(false), Cell::new(false));
        let policy = Cell::new(WindowLightDismiss::Single);
        let layers = WindowManagers::default();
        layers.board.open_window(OpenWindow {
            anchor: "a".to_owned(),
            ..OpenWindow::default()
        });
        let closes = Rc::clone(&scene);
        layers
            .closers
            .register("board-window-1", move || closes.note(json!(["close"])));
        let left = scene.play(&case.argument::<Vec<Step>>(1), |name, values| {
            let pointer = || {
                let more = values.get(3).cloned().unwrap_or_default();
                let field = |name: &str| more[name].as_i64();
                Pointer {
                    id: field("pointerId")
                        .unwrap_or(1)
                        .try_into()
                        .expect("a pointer"),
                    button: field("button").unwrap_or(0).try_into().expect("a button"),
                    x: read(values, 0),
                    y: read(values, 1),
                }
            };
            // A target that is not named is empty space, and `null` is none.
            let target = || match values.get(2) {
                None => Some(read::<FakeElement>(&[json!({})], 0)),
                Some(_) => read(values, 2),
            };
            match name {
                "down" => clicks.down(pointer(), target().as_ref(), scope, || {
                    menu.get() || overlay.get()
                }),
                "move" => clicks.moved(pointer()),
                "up" => {
                    if clicks.up(pointer(), target().as_ref(), scope) {
                        close_by_click(policy.get(), &layers.board, &layers.closers);
                    }
                }
                "cancel" => clicks.cancel(),
                "menu" => menu.set(read(values, 0)),
                "overlay" => overlay.set(read(values, 0)),
                // The component takes one it does not know for `off`.
                "policy" => {
                    let known = serde_json::from_value(values[0].clone());
                    policy.set(known.unwrap_or(WindowLightDismiss::Off));
                }
                other => panic!("no step {other}"),
            }
        });
        case.assert_returns(&left);
    }
}

#[test]
fn the_window_in_front_after_one_closed() {
    for case in cases("window-focus-reconcile") {
        let reconcile = WindowFocusReconcile::default();
        let active: Option<String> = case.argument(1);
        let is_lost = is_focus_lost(active.as_ref(), Some(&"body".to_owned()));
        let left: Vec<Vec<Value>> = case
            .argument::<Vec<Vec<ManagedWindow>>>(0)
            .into_iter()
            .map(|windows| {
                let windows = windows
                    .into_iter()
                    .map(|window| (window.id.clone(), Shared::new(window)))
                    .collect();
                let front = reconcile.front_after_close(&Shared::new(windows));
                let front = front.filter(|_| is_lost);
                front
                    .map(|id| json!([terminal_selector(&id)]))
                    .into_iter()
                    .collect()
            })
            .collect();
        case.assert_returns(&left);
    }
}

#[test]
fn what_an_open_pane_needs() {
    for case in cases("pane-open-action") {
        let facts: PaneOpenFacts = case.argument(0);
        case.assert_returns(&resolve_pane_open_action(&facts));
    }
}

#[test]
fn a_closed_window_that_is_hidden() {
    for case in cases("should-park-on-close") {
        let stores = Stores::default();
        let status: Option<String> = case.argument(1);
        stores.set_sessions(
            status
                .map(|status| FakeSession {
                    id: "s".to_owned(),
                    task: "one".to_owned(),
                    status: Some(status),
                })
                .into_iter()
                .collect(),
        );
        let ids = |index| Ids::new(case.argument::<Vec<String>>(index).into_iter().collect());
        stores.sessions.set(|state| {
            state.browser_open_tasks = ids(2);
            state.browser_held_tasks = ids(3);
            let guests = case
                .argument::<Vec<String>>(4)
                .into_iter()
                .map(|id| (id, 1));
            state.browser_guest_tasks = Shared::new(guests.collect());
        });
        let window: ManagedWindow = case.argument(0);
        case.assert_returns(&should_park_task_detail_window_on_close(
            &stores.sessions.get(),
            &window,
        ));
    }
}
