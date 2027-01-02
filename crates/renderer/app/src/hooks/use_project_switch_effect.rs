//! What happens when another project opens: the one before it is kept as it was, and the new one is shown from what
//! was kept, or read from the main process.

use std::cell::RefCell;

use crate::app::conversation_expired_toast::show_conversation_expired_notices;
use futures_util::FutureExt as _;
use futures_util::future::try_join3;
use indexmap::IndexMap;
use kangentic_shared_types::{
    Number, OrUnknown, Project, SerializedWorkspaceWindowKind, SessionStatus,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::project_cache::{BoardSnapshot, ProjectSnapshot};
use kangentic_ui_stores::sessions::DetailOptions;
use kangentic_ui_stores_board::board::BoardState;
use kangentic_ui_stores_board::screen::use_effect_after_children;
use kangentic_ui_stores_board::window::Window as _;
use kangentic_ui_stores_board::{SessionState, Shared, start};
use kangentic_ui_window_manager::bridge::retained_task_snapshots::plan_window_retention;
use kangentic_ui_window_manager::persistence::restore_workspace::{
    restore_workspace_for_project, resume_restored_tasks,
};
use kangentic_ui_window_manager::store::types::WindowContentKind;

use crate::main_window::MainWindow;

/// The project that was shown last. It outlives a live update of the code, after which the same project counts as
/// no switch.
#[derive(Debug, Default)]
pub struct ShownProject(RefCell<Option<String>>);

impl ShownProject {
    fn get(&self) -> Option<String> {
        self.0.borrow().clone()
    }

    fn is(&self, project_id: &str) -> bool {
        self.0.borrow().as_deref() == Some(project_id)
    }
}

/// An empty id is none, as in the original.
fn is_set(id: &impl AsRef<str>) -> bool {
    !id.as_ref().is_empty()
}

/// Keeps what the project shows, and takes its windows off the screen.
fn leave(app: &MainWindow, project_id: &str) {
    let stores = &app.stores;
    let layers = &app.windows.layers;
    // First, because a window that was just closed may not be saved yet.
    let workspace = layers.board.serialize_workspace();
    stores
        .configs
        .save_workspace_for_project(project_id, workspace);

    // Nothing else closes the window of a conversation. The ones of the next project come back below.
    let windows = layers.board.get();
    for window in windows.windows.values() {
        if window.kind == WindowContentKind::Conversation {
            layers.board.close_window(&window.id);
        }
    }

    // A page in a window ends when the window goes, so one that shows a page stays, unseen.
    let sessions = stores.replica.get();
    let has_page = |task_id: &str| {
        sessions.browser_open_tasks.contains(task_id)
            || sessions.browser_held_tasks.contains(task_id)
    };
    let windows = layers.board.get();
    let plan = plan_window_retention(windows.windows.values().map(|window| &**window), has_page);
    let board = stores.board.get();
    let kept = board.tasks.iter();
    let kept = kept.filter(|task| plan.snapshot_task_ids.contains(&task.id));
    layers.retained_tasks.capture(kept.cloned());
    layers.retained_tasks.prune(&plan.snapshot_task_ids);
    layers
        .board
        .retain_windows(project_id, &plan.retain_anchors);

    let snapshot = ProjectSnapshot {
        board: BoardSnapshot {
            tasks: board.tasks.clone(),
            swimlanes: board.swimlanes.clone(),
            archived_tasks: board.archived_tasks.clone(),
            archived_total_count: board.archived_total_count,
            older_label_counts: board.older_label_counts.clone(),
            older_count_by_board: board.older_count_by_board.clone(),
            archived_fully_loaded: board.archived_fully_loaded,
            shortcuts: board.shortcuts.clone(),
            automations: board.automations.clone(),
            board_profiles: board.board_profiles.clone(),
        },
        backlog: stores.backlog.get().items.clone(),
        config: stores.configs.get().config.clone(),
        detail_task_id: sessions.detail_task_id.clone(),
    };
    stores.configs.project_cache().save(project_id, snapshot);

    // Left open, the board manager would save what was typed for this board into the next one.
    if board.board_manager_open {
        stores.board.set(BoardState::close_board_manager);
    }
}

/// Forgets what the board has of a project besides its tasks and columns.
fn clear_board(state: &mut BoardState) {
    state.archived_tasks = Default::default();
    state.archived_total_count = Number::ZERO;
    state.older_label_counts = Shared::default();
    state.older_count_by_board = Shared::default();
    state.archived_fully_loaded = false;
    state.lane_pins = Shared::default();
    state.automations = Shared::default();
    state.automations_loaded = false;
    state.board_profiles = Shared::default();
    state.board_profiles_loaded = false;
    state.shortcuts = Shared::default();
}

/// Forgets what was open, and opens `detail_task_id` in its place.
fn clear_view(state: &mut SessionState, detail_task_id: Option<String>) {
    state.active_session_id = None;
    state.dialog_session_ids = Shared::default();
    state.detail_task_id = detail_task_id;
    state.conversation_session_id = None;
    state.scroll_to_turn_uuid = None;
    state.pending_tui_anchor = None;
}

/// Shows the board as it was left. What loads behind a board may not have been there yet, so it is read again.
fn show_snapshot(app: &MainWindow, project_id: &str, snapshot: &ProjectSnapshot) {
    let stores = &app.stores;
    let board = snapshot.board.clone();
    let saved_boards = stores
        .configs
        .get()
        .global_config
        .open_board_by_project
        .clone();
    let open_board_id = saved_boards.and_then(|boards| boards.get(project_id).cloned());
    stores.board.set(|state| {
        state.tasks = board.tasks;
        state.swimlanes = board.swimlanes;
        state.archived_tasks = board.archived_tasks;
        state.archived_total_count = board.archived_total_count;
        state.older_label_counts = board.older_label_counts;
        state.older_count_by_board = board.older_count_by_board;
        state.open_board_id = open_board_id;
        state.archived_fully_loaded = board.archived_fully_loaded;
        state.shortcuts = board.shortcuts;
        state.automations = board.automations;
        state.board_profiles = board.board_profiles;
        state.board_profiles_loaded = false;
        state.lane_pins = Shared::default();
        state.hydrated = true;
        state.loading = false;
    });
    drop(stores.board.load_board_profiles());
    drop(stores.board.load_automations());
    drop(stores.board.load_shortcuts());
    stores.backlog.set(|state| {
        state.items = snapshot.backlog.clone();
        state.hydrated = true;
        state.loading = false;
    });
    stores.configs.set(|state| {
        state.config = snapshot.config.clone();
        state.loading = false;
    });
    let detail_task_id = snapshot.detail_task_id.clone();
    stores
        .replica
        .set(|state| clear_view(state, detail_task_id.clone()));
}

/// Shows the session the person had chosen in this project, and what a click in another project asked for.
fn open_what_waits(app: &MainWindow, project_id: &str) {
    let replica = &app.stores.replica;
    let config = &app.stores.configs.get().config;
    if let Some(task_id) = config
        .last_active_task_by_project
        .get(project_id)
        .filter(is_set)
    {
        let session = replica.get().session_by_task_id.get(task_id).cloned();
        let shows = session.filter(|session| {
            session.project_id == project_id
                && session.status == SessionStatus::Running
                && session.transient != Some(true)
        });
        if let Some(session) = shows {
            // Not `select_active_session`: that also claims the focus for the session's terminal.
            replica.set(|state| state.active_session_id = Some(session.id.clone()));
        }
    }

    let task_id = replica.get().pending_open_task_id.clone();
    if let Some(task_id) = task_id.filter(is_set) {
        replica.set(|state| state.pending_open_task_id = None);
        replica.set_detail_task_id(Some(&task_id), DetailOptions::default());
    }

    let state = replica.get();
    if let Some(session_id) = state.pending_open_conversation.as_ref().filter(is_set) {
        let turn = state.pending_scroll_to_turn_uuid.clone().filter(is_set);
        // The turn comes before the session, because the conversation takes it when it opens.
        replica.set(|state| {
            state.pending_open_conversation = None;
            state.pending_scroll_to_turn_uuid = None;
            if turn.is_some() {
                state.scroll_to_turn_uuid.clone_from(&turn);
            }
        });
        replica.set_conversation_session_id(Some(session_id), None);
    }
}

/// The bottom panel no longer waits for the windows of the project.
fn end_wait_for_windows(app: &MainWindow) {
    app.stores
        .replica
        .set(|state| state.pending_detail_windows_project_id = None);
}

/// Reads the project from the main process. Its windows come back once its board, settings and sessions are there.
fn load(app: &MainWindow, project_id: &str, is_switch: bool) {
    let stores = &app.stores;
    // A load that ends late may not find the board of another project here.
    stores.board.set(clear_board);
    // The board and the backlog report their own failures. A failure of the settings ends the wait at once.
    let loads = try_join3(
        stores.board.load_board().map(Ok),
        stores.backlog.load_backlog().map(Ok),
        stores.configs.load_config(),
    );

    // The main process has no copy of what a Command Terminal did, so that stays.
    stores.replica.set(|state| {
        let transient = &state.transient_sessions;
        let is_kept = |id: &String| transient.values().any(|entry| entry.session_id == *id);
        let events = state.session_events.iter();
        let kept: IndexMap<_, _> = events
            .filter(|(id, _)| is_kept(id))
            .map(|(id, events)| (id.clone(), events.clone()))
            .collect();
        state.session_events = Shared::new(kept);
        clear_view(state, None);
    });

    let synced = stores.replica.sync_sessions();
    let (app, project_id) = (app.clone(), project_id.to_owned());
    let window = stores.window.clone();
    let work = async move {
        let replica = &app.stores.replica;
        if !synced.await {
            replica.set(|state| state.pending_open_task_id = None);
            app.run_unhandled(loads);
            return;
        }
        open_what_waits(&app, &project_id);

        let loaded = loads.await;
        if let Err(error) = &loaded {
            app.stores
                .window
                .report_failure("projects", "switch_load", error);
        }
        // Another project opened meanwhile.
        if !app.shown_project.is(&project_id) {
            return;
        }
        if loaded.is_ok() {
            // Not before its own board is there: what is kept when the person leaves would be the board of the
            // project before it.
            app.stores.configs.project_cache().mark_seen(&project_id);
            restore_workspace_for_project(&app.windows, &project_id);
            // A start of the app ends no pause.
            if is_switch {
                resume_restored_tasks(&app.windows, &project_id);
            }
            app.outside.reopen_command_terminal_panel(&project_id);
        }
        end_wait_for_windows(&app);
    };
    drop(start(|rest| window.spawn(rest), work));
}

/// Opens a project, or closes the one that is open.
fn switch(app: &MainWindow, project: Option<&Project>) {
    let stores = &app.stores;
    let previous = app.shown_project.get();
    let project_id = project.map(|project| project.id.as_str());
    // The project is another object, but the same project: its row changed.
    if previous.is_some() && previous.as_deref() == project_id {
        return;
    }
    let previous = previous.filter(is_set);
    if let Some(previous) = &previous {
        leave(app, previous);
    }
    app.shown_project.0.replace(project_id.map(str::to_owned));

    let Some(project_id) = project_id else {
        stores.board.set(|state| {
            state.tasks = Default::default();
            state.swimlanes = Default::default();
            clear_board(state);
            state.config_warnings = Shared::default();
        });
        stores.replica.set(|state| {
            clear_view(state, None);
            state.pending_detail_windows_project_id = None;
        });
        // Back to the person's own settings.
        app.run_unhandled(stores.configs.load_config());
        drop(stores.configs.load_agent_list(None));
        return;
    };

    stores.replica.cancel_sync();
    stores
        .board
        .set(|state| state.set_config_warnings(Vec::new()));
    drop(stores.board.fetch_open_config_warnings(project_id));
    drop(show_conversation_expired_notices(
        &app.notices(),
        project_id,
    ));

    // The bottom panel stays small from the first frame when windows of tasks are about to come back.
    let config = &stores.configs.get().config;
    let brings_windows = config
        .workspace_by_project
        .get(project_id)
        .is_some_and(|workspace| {
            workspace.windows.iter().any(|window| {
                let kind = window.kind.as_ref();
                kind.is_none_or(|kind| {
                    *kind == OrUnknown::Known(SerializedWorkspaceWindowKind::TaskDetail)
                })
            })
        });
    let waits_for = brings_windows.then(|| project_id.to_owned());
    stores.replica.set(|state| {
        state
            .pending_detail_windows_project_id
            .clone_from(&waits_for)
    });

    let cache = stores.configs.project_cache();
    let snapshot = cache
        .snapshot(project_id)
        .filter(|_| cache.is_warm(project_id));
    if let Some(snapshot) = snapshot {
        show_snapshot(app, project_id, &snapshot);
        open_what_waits(app, project_id);
        restore_workspace_for_project(&app.windows, project_id);
        if previous.is_some() {
            resume_restored_tasks(&app.windows, project_id);
        }
        end_wait_for_windows(app);
    } else {
        load(app, project_id, previous.is_some());
    }

    stores.usage_dashboard.on_project_switched();
    // A project on another computer has the agents of that computer.
    drop(stores.configs.load_agent_list(None));
}

/// `useProjectSwitchEffect`. The root calls it, after everything inside it.
pub fn use_project_switch_effect(app: &MainWindow) {
    let project = use_store(app.stores.projects.store(), |state| {
        state.current_project.clone()
    });
    let app = app.clone();
    use_effect_after_children(project, move |project| switch(&app, project.as_deref()));
}
