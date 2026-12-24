//! The task windows over the monitor.
//!
//! They are not those of the board: a task of any project can be in one, and they go and come with the monitor.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::sessions::SetFocused;
use kangentic_shared_types::{SerializedWorkspace, SessionStatus, Task};
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::{find_session_for_task, mounted_shell_pane_ids};
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_windows::bridge::use_click_outside_to_close::{DismissScope, use_click_outside_to_close};
use kangentic_ui_windows::dnd::use_window_resize::{DEFAULT_MIN_HEIGHT_PX, DEFAULT_MIN_WIDTH_PX};
use kangentic_ui_windows::persistence::workspace_saver::{WorkspaceSaver, WorkspaceTarget};
use kangentic_ui_windows::store::geometry::ContainerSize;
use kangentic_ui_windows::store::monitor_anchor::parse_monitor_anchor;
use kangentic_ui_windows::{
    BoardTaskDetail, TaskDetailRenderInput, WindowContentKind, WindowManager, WindowManagerLayer,
    WindowManagerLayerOptions, WindowsApp, use_windows_app,
};

use crate::monitor_task_detail_host::MonitorTaskDetailHost;
use crate::monitor_workspace_restore::{
    MonitorWorkspaceRestoreInput, plan_monitor_workspace_restore, should_persist_monitor_workspace,
};
use crate::terminals_page::{TerminalsPage, use_terminals_page};

/// When a window that opened has its size for good.
const ENTRANCE_SETTLE_MS: f64 = 260.0;
/// The layout of the monitor is not of a project, and a saver asks for the name of one.
const MONITOR_WORKSPACE_KEY: &str = "monitor";

/// A task window whose anchor names a project and a task. The other pages that have such windows draw this too.
#[component]
pub fn MonitorDetailContent(input: TaskDetailRenderInput) -> Element {
    let request_close = input.request_close;
    let onunavailable = use_callback(move |()| request_close.call(()));
    let anchor = parse_monitor_anchor(&input.anchor)
        .map(|anchor| (anchor.project_id.to_owned(), anchor.task_id.to_owned()));
    let Some((project_id, task_id)) = anchor else {
        return VNode::empty();
    };
    rsx! {
        DetailInHost { input, project_id, task_id, onunavailable }
    }
}

#[component]
fn DetailInHost(
    input: TaskDetailRenderInput,
    project_id: String,
    task_id: String,
    onunavailable: Callback<()>,
) -> Element {
    let draw = use_callback(move |task: Shared<Task>| {
        rsx! {
            MonitorDetailBody { task, input: input.clone() }
        }
    });
    rsx! {
        MonitorTaskDetailHost { project_id, task_id, draw, onunavailable }
    }
}

#[component]
fn MonitorDetailBody(task: Shared<Task>, input: TaskDetailRenderInput) -> Element {
    let app = use_windows_app();
    use_effect_on((input.window_id.clone(), task.id.clone()), {
        let app = app.clone();
        move |_| {
            let resizes = app.resizes.clone();
            let timer = app
                .timers
                .set_timeout(ENTRANCE_SETTLE_MS, Box::new(move || resizes.schedule()));
            app.resizes.schedule();
            let timers = Rc::clone(&app.timers);
            Subscription::new(move || timers.clear_timeout(timer))
        }
    });
    app.views.task_detail(BoardTaskDetail {
        task,
        window_id: input.window_id,
        is_focused: input.is_focused,
        is_maximized: input.is_maximized,
        initial_edit: input.initial_edit,
        title_bar_pointer_down: input.title_bar_pointer_down,
        request_close: input.request_close,
        retained_project_id: None,
        parked: false,
    })
}

struct MonitorWorkspace {
    manager: WindowManager,
    configs: Configs,
    /// Whether the monitor had a window since the layer is on the page.
    has_held_windows: Rc<Cell<bool>>,
}

impl MonitorWorkspace {
    fn may_persist(&self, workspace: &SerializedWorkspace) -> bool {
        should_persist_monitor_workspace(workspace.windows.len(), self.has_held_windows.get())
    }
}

impl WorkspaceTarget for MonitorWorkspace {
    fn project_id(&self) -> Option<String> {
        Some(MONITOR_WORKSPACE_KEY.to_owned())
    }

    fn workspace(&self) -> SerializedWorkspace {
        self.manager.serialize_workspace()
    }

    fn save(&self, _: &str, workspace: SerializedWorkspace) {
        if self.may_persist(&workspace) {
            self.configs.save_monitor_workspace(&workspace);
        }
    }

    fn save_now(&self, _: &str, workspace: SerializedWorkspace) {
        if self.may_persist(&workspace) {
            self.configs.flush_monitor_workspace(&workspace);
        }
    }
}

/// Saves the windows after each change until what comes back is dropped, and then what still waits.
fn persist_workspace(page: &TerminalsPage, app: &WindowsApp) -> Subscription {
    let manager = app.layers.monitor.clone();
    let has_windows = !manager.get().windows.is_empty();
    let has_held_windows = Rc::new(Cell::new(has_windows));
    let target = MonitorWorkspace {
        manager: manager.clone(),
        configs: page.configs.clone(),
        has_held_windows: Rc::clone(&has_held_windows),
    };
    let saver = WorkspaceSaver::new(target, Rc::clone(&app.timers));
    let follows = manager.store().subscribe({
        let saver = saver.clone();
        move |state, _| {
            if !state.windows.is_empty() {
                has_held_windows.set(true);
            }
            saver.on_change();
        }
    });
    // What closed the monitor's other window may have saved a layout older than these windows.
    if has_windows {
        saver.on_change();
    }
    let before_unload = page::window().map(|window| {
        let saver = saver.clone();
        Listener::bubble(&window, "beforeunload", move |_| saver.flush())
    });
    Subscription::new(move || {
        drop(before_unload);
        drop(follows);
        saver.flush_pending();
    })
}

/// Opens the windows of the saved layout again. The answer is whether that is done.
fn restore_workspace(page: &TerminalsPage, app: &WindowsApp, saved: Option<&SerializedWorkspace>) -> bool {
    let manager = &app.layers.monitor;
    let Some(saved) = saved.filter(|_| manager.get().windows.is_empty()) else {
        return false;
    };
    let sessions = page.sessions.get();
    let board = app.layers.board.get();
    let board_task_ids: Vec<String> = board
        .windows
        .values()
        .filter(|window| window.kind == WindowContentKind::TaskDetail)
        .map(|window| window.anchor.clone())
        .collect();
    let live_task_ids: Vec<String> = sessions
        .sessions
        .iter()
        .filter(|session| session.status == SessionStatus::Running)
        .map(|session| session.task_id.clone())
        .collect();
    let plan = plan_monitor_workspace_restore(MonitorWorkspaceRestoreInput {
        workspace: Some(saved),
        owned_elsewhere: &sessions.remote_detail_task_ids,
        board_task_ids: &board_task_ids,
        live_task_ids: &live_task_ids,
    });
    if plan.restorable.is_empty() {
        return false;
    }
    if !plan.skipped.is_empty() {
        tracing::info!(
            anchors = ?plan.skipped,
            "[monitor] skipped restoring details that are finished or open elsewhere"
        );
    }
    manager.apply_workspace(
        saved,
        &|anchor, _| {
            let task = parse_monitor_anchor(anchor)?;
            let sessions = page.sessions.get();
            find_session_for_task(&sessions.sessions, task.task_id).map(|session| session.id.clone())
        },
        &|anchor, _| plan.restorable.contains(anchor),
    );
    true
}

/// Opens the windows of the saved layout once, as soon as one of their agents is known to run.
fn use_restore_monitor_workspace(page: &TerminalsPage, app: &WindowsApp) {
    let saved = use_store(page.configs.store(), |state| {
        state.global_config.monitor_workspace.clone()
    });
    let sessions = use_shown(&SESSIONS, (), |state, ()| state.sessions.clone());
    let is_restored = use_hook(|| Rc::new(Cell::new(false)));
    let (page, app) = (page.clone(), app.clone());
    use_effect_on((saved, sessions), move |(saved, _)| {
        if !is_restored.get() {
            is_restored.set(restore_workspace(&page, &app, saved.as_ref()));
        }
    });
}

/// Tells the main process which terminals the monitor's own window shows. In the main window the board does that.
fn use_focused_sessions(page: &TerminalsPage, app: &WindowsApp) {
    let windows = use_store(app.layers.monitor.store(), |state| state.windows.clone());
    let (sessions, shell_ids) = use_shown(&SESSIONS, (), |state, ()| {
        (state.sessions.clone(), mounted_shell_pane_ids(state))
    });
    let is_own_window = page.others.is_pop_out_window();
    let page = page.clone();
    let of = (windows, sessions, shell_ids, is_own_window);
    use_effect_on(of, move |(windows, sessions, shell_ids, is_own_window)| {
        if !is_own_window {
            return;
        }
        let of_windows = windows.values().filter_map(|window| {
            let task = parse_monitor_anchor(&window.anchor)?;
            find_session_for_task(sessions, task.task_id).map(|session| session.id.clone())
        });
        let mut session_ids: Vec<String> = Vec::new();
        for session_id in of_windows.chain(shell_ids.iter().cloned()) {
            if !session_ids.contains(&session_id) {
                session_ids.push(session_id);
            }
        }
        drop(page.ask(SetFocused { session_ids }));
    });
}

#[component]
fn MonitorDetailBridge() -> Element {
    let (page, app) = (use_terminals_page(), use_windows_app());
    use_restore_monitor_workspace(&page, &app);
    use_effect_on((), {
        let (page, app) = (page.clone(), app.clone());
        move |()| persist_workspace(&page, &app)
    });
    use_click_outside_to_close(DismissScope::Monitor);
    use_focused_sessions(&page, &app);
    VNode::empty()
}

/// `left_inset_class` keeps the windows beside the rail. The monitor's own window has none.
#[component]
pub fn MonitorDetailLayer(left_inset_class: &'static str) -> Element {
    let app = use_windows_app();
    let render_task_detail = use_callback(|input: TaskDetailRenderInput| {
        rsx! {
            for input in [input] {
                MonitorDetailContent { key: "{input.window_id}", input }
            }
        }
    });
    rsx! {
        WindowManagerLayer {
            manager: app.layers.monitor.clone(),
            layer: WindowManagerLayerOptions {
                min_size: ContainerSize {
                    width: DEFAULT_MIN_WIDTH_PX,
                    height: DEFAULT_MIN_HEIGHT_PX,
                },
                should_park_on_close: None,
                render_task_detail: Some(render_task_detail),
                reveal_task_detail: None,
                host_arranged: false,
                owns_os_window: false,
            },
            portal_host_id: "monitor-detail-layer-root",
            overlay_test_id: "monitor-detail-overlay",
            overlay_class_name: "fixed right-0 top-10 bottom-9 z-[43] pointer-events-none {left_inset_class}",
            bridges: rsx! {
                MonitorDetailBridge {}
            },
        }
    }
}
