//! The terminals of the open project: which of them have a window, and the panel or the window of its own that they
//! show in.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_artifact_viewer::bridge::messages::git::{
    OnDiffChanged, SubscribeDiff, UnsubscribeDiff,
};
use kangentic_artifact_viewer::bridge::messages::pop_out::Open;
use kangentic_artifact_viewer::bridge::messages::sessions::OnRemoved;
use kangentic_i18n::{language, t};
use kangentic_shared_domain::command_terminal::{
    COMMAND_RAIL_COLLAPSED_WIDTH_PX, COMMAND_RAIL_MIN_WIDTH_PX, MAX_COMMAND_TERMINALS,
    command_terminal_slot_id, command_terminal_slot_number, command_terminal_title,
};
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_domain::sessions::is_live_session_status;
use kangentic_shared_types::{
    COMMAND_RAIL_DEFAULT_WIDTH_PX, CommandTerminalHistoryEntry, PopOutDescriptor,
    PopOutProjectParams, SerializedWorkspace,
};
use kangentic_ui_common::page::{self, ElementRef, Listener, WebEvent, use_element_ref};
use kangentic_ui_hooks::reactive::{use_effect_with, use_store};
use kangentic_ui_hooks::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::screen::{Screens, use_effect_after_children, use_effect_on};
use kangentic_ui_stores_board::sessions::{select_live_command_terminal_slots, transient_key};
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{SessionState, Shared, Subscription};
use kangentic_ui_utils_text::terminal_layout_transition::terminal_layout_scope_of;
use kangentic_ui_window_manager::components::{WindowManagerLayer, portal_host};
use kangentic_ui_window_manager::context::WindowManagerLayerOptions;
use kangentic_ui_window_manager::persistence::workspace_saver::{WorkspaceSaver, WorkspaceTarget};
use kangentic_ui_window_manager::store::geometry::ContainerSize;
use kangentic_ui_window_manager::store::window_store::{
    OpenWindow, WindowManager, WindowStoreState,
};
use kangentic_ui_window_manager::terminal::browser::PageElement;
use kangentic_ui_window_manager::tiling::host_arrangement::{
    is_host_arranged, window_ids_in_reading_order,
};
use kangentic_ui_window_manager::tiling::resolve_layout::{TILE_GAP_PX, held_split_sizes};
use kangentic_ui_window_manager::{ManagedWindow, WindowContentKind};
use web_sys::Element as WebElement;

use crate::command_terminal_context::{
    CommandTerminalLayerContext, NextSlotOutcome, RefusedCommandTerminalStart,
};
use crate::command_terminal_grid_fit::{
    COMMAND_TERMINAL_FLOOR, command_terminal_area_min_width, command_terminal_grid_minimum,
};
use crate::command_terminal_page::{CommandTerminalPage, use_command_terminal_page};
use crate::command_terminal_panel::{COMMAND_PANEL_HEADER_HEIGHT_PX, CommandTerminalPanel};
use crate::command_terminal_rail::CommandTerminalRail;
use crate::command_window_reconcile::{CommandWindowSlotRef, plan_command_window_reconciliation};
use crate::panel_edge_push::PanelWidthRef;
use crate::placed_in::PlacedIn;
use crate::reopen_panel::{clear_panel_enter_skip, is_panel_enter_skipped};
use crate::start_conversation_target::StartConversationTarget;
use crate::stop_command_terminal::kill_command_terminal_in_slot;
use crate::use_rail_terminal_menu_actions::RailCommandTerminal;

const COMMAND_WORKSPACE_KEY: &str = "command-terminal";
const COMMAND_LAYER_ROOT_ID: &str = "command-terminal-layer-root";
const COMMAND_TERMINAL_AREA: &str = "[data-testid=\"command-terminal-area\"]";

fn command_layer_options() -> WindowManagerLayerOptions {
    WindowManagerLayerOptions {
        min_size: COMMAND_TERMINAL_FLOOR,
        host_arranged: true,
        ..WindowManagerLayerOptions::default()
    }
}

/// `commandWindowManager`
pub(crate) fn windows_of(page: &CommandTerminalPage) -> &WindowManager {
    &page.windows.layers.command
}

/// Changes the layout around an element, and has the terminals there keep their picture over it.
pub(crate) fn change_layout_around(
    page: &CommandTerminalPage,
    element: Option<WebElement>,
    change: impl FnOnce(),
) {
    let scope = terminal_layout_scope_of(element.map(PageElement).as_ref());
    page.windows
        .layouts
        .run_layout_change(scope.as_ref(), change);
}

pub(crate) fn find(selector: &str) -> Option<WebElement> {
    page::document()?.query_selector(selector).ok()?
}

fn slots_of(state: &WindowStoreState) -> IndexSet<String> {
    state
        .windows
        .values()
        .map(|window| window.anchor.clone())
        .collect()
}

/// The slots with a window, and those a session runs in.
fn occupied_command_terminal_slots(page: &CommandTerminalPage) -> IndexSet<String> {
    let mut slots = slots_of(&windows_of(page).get());
    let project_id = page.project_id();
    slots.extend(select_live_command_terminal_slots(
        &page.sessions.get().sessions,
        project_id.as_deref(),
    ));
    slots
}

fn next_free_slot(used_slots: &IndexSet<String>) -> Option<String> {
    (1..=MAX_COMMAND_TERMINALS)
        .map(command_terminal_slot_id)
        .find(|slot| !used_slots.contains(slot))
}

/// Closes the window of a slot of the open project, if there is one.
pub fn close_command_terminal_window_in_slot(page: &CommandTerminalPage, slot: &str) {
    let manager = windows_of(page);
    let state = manager.get();
    let Some(window) = state.windows.values().find(|window| window.anchor == slot) else {
        return;
    };
    change_layout_around(page, find(COMMAND_TERMINAL_AREA), || {
        manager.close_window(&window.id);
        arrange_command_terminals(page);
    });
}

/// Hears of each session that ends for good. A terminal's window goes with its session, and stays for one that
/// starts again.
#[must_use]
pub fn follow_removed_command_terminals(page: &CommandTerminalPage) -> Subscription {
    let heard = page.clone();
    page.hear(move |removed: OnRemoved| {
        let page = &heard;
        if removed.session.transient != Some(true) {
            return;
        }
        let state = page.sessions.get();
        let mut entries = state.transient_sessions.values();
        let Some(entry) = entries.find(|entry| entry.session_id == removed.session_id) else {
            return;
        };
        page.sessions
            .set(|state| state.clear_transient_session_by_id(&removed.session_id));
        if removed.session.command_terminal_respawn == Some(true) {
            return;
        }
        if page.project_id().as_deref() == Some(entry.project_id.as_str()) {
            close_command_terminal_window_in_slot(page, &entry.slot);
        }
    })
}

/// See [`follow_removed_command_terminals`]. The app has it once, whether the panel shows or not.
pub fn use_close_command_window_on_removal(page: &CommandTerminalPage) {
    let page = page.clone();
    use_effect_with((), move |()| Some(follow_removed_command_terminals(&page)));
}

/// Tiles the terminals over the whole panel, in the order they are in. A new one comes last.
pub fn arrange_command_terminals(page: &CommandTerminalPage) {
    let manager = windows_of(page);
    let state = manager.get();
    if is_host_arranged(
        &state.windows,
        state.tile_tree.as_ref(),
        state.tile_tree_rect,
    ) {
        return;
    }
    let live_ids: Vec<&String> = state.live_windows().map(|window| &window.id).collect();
    let placed = window_ids_in_reading_order(state.tile_tree.as_ref());
    let mut ids: Vec<&String> = placed.iter().filter(|id| live_ids.contains(id)).collect();
    let rest: Vec<&String> = live_ids
        .into_iter()
        .filter(|id| !ids.contains(id))
        .collect();
    ids.extend(rest);
    manager.arrange_tiles(&ids);
}

/// Opens a window for a slot, or brings the one it has to the front. Gives the window.
pub fn open_command_terminal_window_in_slot(page: &CommandTerminalPage, slot: &str) -> String {
    let window_id = windows_of(page).open_window(OpenWindow {
        kind: Some(WindowContentKind::CommandTerminal),
        anchor: slot.to_owned(),
        title: command_terminal_title(Some(slot)).in_language(language()),
        skip_enter_animation: true,
        ..OpenWindow::default()
    });
    arrange_command_terminals(page);
    window_id
}

pub fn spawn_additional_command_terminal(page: &CommandTerminalPage) {
    if let Some(slot) = next_free_slot(&occupied_command_terminal_slots(page)) {
        open_command_terminal_window_in_slot(page, &slot);
    }
}

/// The slot that an ended conversation can continue in without a new window.
fn in_place_candidate_slot(state: &WindowStoreState) -> Option<String> {
    let focused = state.focused_window_id.as_deref();
    if let Some(window) = state
        .live_windows()
        .find(|window| Some(window.id.as_str()) == focused)
    {
        return Some(window.anchor.clone());
    }
    let mut live = state.live_windows();
    let only = live.next().filter(|_| live.next().is_none());
    only.map(|window| window.anchor.clone())
}

/// Whether nobody typed into the terminal of a slot yet.
fn is_slot_unused(state: &SessionState, project_id: &str, slot: &str) -> bool {
    let Some(entry) = state
        .transient_sessions
        .get(&transient_key(project_id, slot))
    else {
        return true;
    };
    let session = state
        .sessions
        .iter()
        .find(|session| session.id == entry.session_id);
    session.and_then(|session| session.has_user_input) != Some(true)
}

/// Continues an ended conversation in the terminal in front when that one was not used, or else in a new window.
pub fn resume_command_terminal_conversation(page: &CommandTerminalPage, agent_session_id: &str) {
    let Some(project_id) = page.project_id() else {
        return;
    };
    let candidate = in_place_candidate_slot(&windows_of(page).get());
    let unused = candidate.filter(|slot| is_slot_unused(&page.sessions.get(), &project_id, slot));
    if let Some(slot) = unused {
        page.sessions.set(|state| {
            state.request_command_terminal_resume(&project_id, &slot, agent_session_id);
        });
    } else {
        resume_command_terminal_beside(page, agent_session_id);
    }
}

/// Continues an ended conversation in a new window, when there is room for one.
pub fn resume_command_terminal_beside(page: &CommandTerminalPage, agent_session_id: &str) {
    let Some(project_id) = page.project_id() else {
        return;
    };
    let Some(slot) = next_free_slot(&occupied_command_terminal_slots(page)) else {
        return;
    };
    page.sessions.set(|state| {
        state.request_command_terminal_resume(&project_id, &slot, agent_session_id);
    });
    open_command_terminal_window_in_slot(page, &slot);
}

/// The next free slot above the one the main process refused, so that each try goes on and ends.
fn next_slot_after_refusal(page: &CommandTerminalPage, refused_slot: &str) -> Option<String> {
    let refused = command_terminal_slot_number(Some(refused_slot)).map(|number| number.get());
    let mut used_slots = occupied_command_terminal_slots(page);
    let below = (1..=MAX_COMMAND_TERMINALS)
        .filter(|number| refused.is_none_or(|refused| f64::from(*number) <= refused))
        .map(command_terminal_slot_id);
    used_slots.extend(below);
    next_free_slot(&used_slots)
}

/// Gives every running terminal of the open project a window, and closes the windows with none. With
/// `skip_when_empty` nothing happens while no window is there.
pub fn reconcile_command_terminal_windows(page: &CommandTerminalPage, skip_when_empty: bool) {
    let Some(project_id) = page.project_id() else {
        return;
    };
    let manager = windows_of(page);
    let state = manager.get();
    if skip_when_empty && state.windows.is_empty() {
        return;
    }
    let windows: Vec<CommandWindowSlotRef> = state
        .windows
        .values()
        .map(|window| CommandWindowSlotRef {
            window_id: window.id.clone(),
            slot: window.anchor.clone(),
        })
        .collect();
    let sessions = page.sessions.get();
    let plan = plan_command_window_reconciliation(
        &windows,
        &sessions.transient_sessions,
        &sessions.sessions,
        &project_id,
        MAX_COMMAND_TERMINALS as usize,
    );
    for window_id in &plan.close_window_ids {
        manager.close_window(window_id);
    }
    for slot in &plan.open_slots {
        open_command_terminal_window_in_slot(page, slot);
    }
    arrange_command_terminals(page);
}

/// Puts the windows back as they were saved, when there is none and a terminal runs.
pub fn restore_command_windows(page: &CommandTerminalPage) {
    let manager = windows_of(page);
    if !manager.get().windows.is_empty() {
        return;
    }
    let project_id = page.project_id();
    if select_live_command_terminal_slots(&page.sessions.get().sessions, project_id.as_deref())
        .is_empty()
    {
        return;
    }
    let configs = page.configs.get();
    if let Some(saved) = &configs.global_config.command_terminal_workspace {
        manager.apply_workspace(saved, &|_, _| None, &|_, _| true);
    }
    reconcile_command_terminal_windows(page, false);
}

/// Shows a terminal whose start ended after its window was gone. The window in front stays in front.
pub fn show_landed_start(page: &CommandTerminalPage, project_id: &str, slot: &str) {
    if page.project_id().as_deref() != Some(project_id) {
        return;
    }
    let Some(terminal_area) = find(COMMAND_TERMINAL_AREA) else {
        return;
    };
    let manager = windows_of(page);
    let before = manager.get();
    // The last window that goes takes the panel with it.
    if before.windows.is_empty() || slots_of(&before).contains(slot) {
        return;
    }
    let sessions = page.sessions.get();
    let is_paired = sessions
        .transient_sessions
        .contains_key(&transient_key(project_id, slot));
    let is_live =
        || select_live_command_terminal_slots(&sessions.sessions, Some(project_id)).contains(slot);
    if !is_paired || !is_live() {
        return;
    }
    change_layout_around(page, Some(terminal_area), || {
        open_command_terminal_window_in_slot(page, slot);
        if let Some(expanded) = &before.expanded_window_id {
            manager.set_expanded_window(Some(expanded));
        } else if let Some(focused) = &before.focused_window_id {
            manager.focus_window(focused);
        }
    });
}

/// A terminal that comes back late, after a restart, gets its window.
fn use_adopt_late_terminals(page: &CommandTerminalPage) {
    let project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });
    let live_slots = use_store(page.sessions.store(), move |state| {
        let slots = select_live_command_terminal_slots(&state.sessions, project_id.as_deref());
        let mut slots: Vec<String> = slots.into_iter().collect();
        slots.sort();
        slots
    });
    let page = page.clone();
    use_effect_on(live_slots, move |live_slots| {
        if !live_slots.is_empty() {
            restore_command_windows(&page);
        }
    });
}

/// Keeps the windows tiled, and forgets what was asked for a slot that has no window any more.
fn arrange_on_population_change(page: &CommandTerminalPage) -> Subscription {
    let page = page.clone();
    windows_of(&page.clone())
        .store()
        .subscribe(move |state, _| {
            arrange_command_terminals(&page);
            let Some(project_id) = page.project_id() else {
                return;
            };
            let window_slots = slots_of(state);
            page.sessions.set(|sessions| {
                sessions.drop_command_terminal_resumes_except(&project_id, &window_slots);
                sessions.drop_command_terminal_prompts_except(&project_id, &window_slots);
            });
        })
}

/// The windows in the order the rail lists them, and the one in front.
fn use_rail_terminals(page: &CommandTerminalPage) -> (Vec<RailCommandTerminal>, Option<String>) {
    let store = windows_of(page).store();
    let terminals = use_store(store, |state| {
        let placed = window_ids_in_reading_order(state.tile_tree.as_ref());
        let rest = state.windows.keys().filter(|id| !placed.contains(id));
        let ids = placed.iter().chain(rest);
        ids.filter_map(|id| state.windows.get(id))
            .map(|window| RailCommandTerminal {
                window_id: window.id.clone(),
                slot: window.anchor.clone(),
            })
            .collect::<Vec<_>>()
    });
    let front_window_id = use_store(store, |state| {
        let front = state
            .expanded_window_id
            .as_ref()
            .or(state.focused_window_id.as_ref())?;
        state.windows.contains_key(front).then(|| front.clone())
    });
    (terminals, front_window_id)
}

struct CommandWorkspace(CommandTerminalPage);

impl WorkspaceTarget for CommandWorkspace {
    /// One layout for every project.
    fn project_id(&self) -> Option<String> {
        Some(COMMAND_WORKSPACE_KEY.to_owned())
    }

    fn workspace(&self) -> SerializedWorkspace {
        windows_of(&self.0).serialize_workspace()
    }

    fn save(&self, _: &str, workspace: SerializedWorkspace) {
        self.0.configs.save_command_terminal_workspace(&workspace);
    }

    fn save_now(&self, _: &str, workspace: SerializedWorkspace) {
        self.0.configs.flush_command_terminal_workspace(&workspace);
    }
}

fn persist_command_workspace(page: &CommandTerminalPage) -> Subscription {
    let saver = WorkspaceSaver::new(
        CommandWorkspace(page.clone()),
        Rc::clone(&page.windows.timers),
    );
    let follows = windows_of(page).store().subscribe({
        let saver = saver.clone();
        move |_, _| saver.on_change()
    });
    let before_unload = page::window().map(|window| {
        let saver = saver.clone();
        Listener::bubble(&window, "beforeunload", move |_| saver.flush())
    });
    Subscription::new(move || {
        drop((before_unload, follows));
        saver.flush();
    })
}

/// Tells when the last window goes.
fn follow_emptied(
    page: &CommandTerminalPage,
    screens: Screens,
    onemptied: Callback<()>,
) -> Subscription {
    let count = Cell::new(windows_of(page).get().windows.len());
    windows_of(page).store().subscribe(move |state, _| {
        let before = count.replace(state.windows.len());
        if before > 0 && state.windows.is_empty() {
            let _screens = screens.enter();
            onemptied.call(());
        }
    })
}

/// Reads the branch of the project again whenever its files change.
fn track_head_branch(
    page: &CommandTerminalPage,
    project_id: String,
    project_path: &str,
) -> Subscription {
    let project_root = resolve_project_root(project_path).to_owned();
    let refresh = {
        let (page, project_root) = (page.clone(), project_root.clone());
        move || {
            drop(
                page.sessions
                    .refresh_transient_branches_from_head(&project_id, &project_root),
            );
        }
    };
    refresh();
    drop(page.ask(SubscribeDiff {
        worktree_path: project_root.clone(),
    }));
    let changes = page.hear(move |_: OnDiffChanged| refresh());
    let page = page.clone();
    Subscription::new(move || {
        drop(changes);
        drop(page.ask(UnsubscribeDiff {
            worktree_path: project_root,
        }));
    })
}

/// What keeps the windows and the app's stores together while the panel shows.
#[component]
fn CommandBridges(onhide: Callback<()>, onready: Callback<()>, onemptied: Callback<()>) -> Element {
    use_command_bridges(&use_command_terminal_page(), onhide, onready, onemptied);
    VNode::empty()
}

/// What [`CommandTerminalLayer`] does for as long as its windows show, without drawing anything.
pub fn use_command_bridges(
    page: &CommandTerminalPage,
    onhide: Callback<()>,
    onready: Callback<()>,
    onemptied: Callback<()>,
) {
    use_effect_on((), {
        let page = page.clone();
        move |()| {
            restore_command_windows(&page);
            onready.call(());
        }
    });
    use_adopt_late_terminals(page);
    let project = use_store(page.projects.store(), |state| {
        let project = state.current_project.as_ref()?;
        Some((project.id.clone(), project.path.clone()))
    });
    use_effect_on(project, {
        let page = page.clone();
        move |project| {
            let project = project.clone().filter(|(_, path)| !path.is_empty());
            project.map(|(id, path)| track_head_branch(&page, id, &path))
        }
    });
    // A component ends its last effect first, and the layout is saved before the branch is let go.
    use_effect_on((), {
        let page = page.clone();
        move |()| {
            let arranges = arrange_on_population_change(&page);
            let persists = persist_command_workspace(&page);
            let empties = follow_emptied(&page, Screens::here(), onemptied);
            Subscription::new(move || drop((arranges, persists, empties)))
        }
    });
    let screens = use_hook(Screens::here);
    use_keybinding(
        "panel.close",
        move |_| {
            let _screens = screens.enter();
            onhide.call(());
        },
        KeybindingOptions {
            capture: true,
            ..KeybindingOptions::default()
        },
    );
}

/// What covers the board behind the panel. A click that starts and ends on it hides the panel.
#[component]
fn CommandBackdrop(onhide: Callback<()>) -> Element {
    let page = use_command_terminal_page();
    let animate_in = use_hook(|| !is_panel_enter_skipped(&page));
    use_effect_on((), move |()| clear_panel_enter_skip(&page));
    let backdrop = use_element_ref();
    let pressed_on_self = use_hook(|| Rc::new(Cell::new(false)));
    let is_on_self = use_callback({
        let backdrop = backdrop.clone();
        move |event: MouseEvent| {
            let target = event.web().and_then(|event| page::target_node(&event));
            let own = backdrop.get().map(web_sys::Node::from);
            target.is_some() && target == own
        }
    });
    let press = Rc::clone(&pressed_on_self);
    rsx! {
        div {
            onmounted: move |event| backdrop.keep(&event),
            class: if animate_in { "absolute inset-0 bg-black/60 pointer-events-auto overlay-backdrop-in" } else { "absolute inset-0 bg-black/60 pointer-events-auto " },
            "data-testid": "command-window-backdrop",
            onmousedown: move |event| press.set(is_on_self.call(event)),
            onmouseup: move |event| {
                let pressed = pressed_on_self.replace(false);
                if is_on_self.call(event) && pressed {
                    onhide.call(());
                }
            },
        }
    }
}

/// What the panel has around its terminals, borders included.
const PANEL_CHROME: ContainerSize = ContainerSize {
    width: COMMAND_RAIL_DEFAULT_WIDTH_PX.get() + 2.0,
    height: COMMAND_PANEL_HEADER_HEIGHT_PX + 2.0,
};

fn panel_min_size_for(grid_minimum: ContainerSize, rail_minimum_width: f64) -> ContainerSize {
    ContainerSize {
        width: rail_minimum_width + grid_minimum.width + 2.0,
        height: COMMAND_PANEL_HEADER_HEIGHT_PX + grid_minimum.height + 2.0,
    }
}

/// Where the terminals show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommandTerminalHost {
    /// Over the board.
    #[default]
    Panel,
    /// In a window of their own, which they fill.
    Window,
}

/// What the layer does for its rail, its panel and its windows.
#[derive(Clone)]
pub(crate) struct LayerActions {
    page: CommandTerminalPage,
    project_id: Option<String>,
    terminal_area: Option<ElementRef>,
}

impl LayerActions {
    pub(crate) fn without_panel(page: &CommandTerminalPage) -> Self {
        Self {
            page: page.clone(),
            project_id: page.project_id(),
            terminal_area: None,
        }
    }

    fn change_layout(&self, change: impl FnOnce()) {
        let area = self.terminal_area.as_ref().and_then(ElementRef::get);
        change_layout_around(&self.page, area, change);
    }

    /// Saves the tiles at the sizes they show at, before a resize changes what holds them at their least size.
    fn adopt_held_layout(&self) {
        let manager = windows_of(&self.page);
        let state = manager.get();
        let area = self.terminal_area.as_ref().and_then(ElementRef::get);
        let (Some(area), Some(tree)) = (area, &state.tile_tree) else {
            return;
        };
        if state.expanded_window_id.is_some() {
            return;
        }
        let size = ContainerSize {
            width: f64::from(area.client_width()) * state.tile_tree_rect.w,
            height: f64::from(area.client_height()) * state.tile_tree_rect.h,
        };
        for split in held_split_sizes(tree, size, TILE_GAP_PX, COMMAND_TERMINAL_FLOOR) {
            manager.set_split_sizes(&split.split_id, &split.sizes);
        }
    }

    pub(crate) fn start_in_next_slot(
        &self,
        refused: &RefusedCommandTerminalStart,
    ) -> NextSlotOutcome {
        let page = &self.page;
        let area = self.terminal_area.as_ref().and_then(ElementRef::get);
        let is_shown = area.is_some_and(|area| area.is_connected());
        let Some(project_id) = self.project_id.as_deref().filter(|_| is_shown) else {
            return NextSlotOutcome::PanelGone;
        };
        if page.project_id().as_deref() != Some(project_id) {
            return NextSlotOutcome::PanelGone;
        }
        let Some(next_slot) = next_slot_after_refusal(page, &refused.slot) else {
            return NextSlotOutcome::NoSlot;
        };
        let to_resume = page
            .sessions
            .take_command_terminal_resume(project_id, &refused.slot)
            .or_else(|| refused.resume_agent_session_id.clone());
        page.sessions.set(|state| {
            if let Some(agent_session_id) = to_resume.filter(|id| !id.is_empty()) {
                state.request_command_terminal_resume(project_id, &next_slot, &agent_session_id);
            }
            if let Some(prompt_id) = refused.board_prompt_id.as_ref().filter(|id| !id.is_empty()) {
                state.request_command_terminal_prompt(project_id, &next_slot, prompt_id);
            }
        });
        self.change_layout(|| {
            open_command_terminal_window_in_slot(page, &next_slot);
            windows_of(page).close_window(&refused.window_id);
        });
        NextSlotOutcome::Moved
    }

    /// Continues an ended conversation in a window of its own.
    pub(crate) fn resume_beside(&self, agent_session_id: &str) {
        self.change_layout(|| resume_command_terminal_beside(&self.page, agent_session_id));
    }

    /// Shows a terminal over the others when one is expanded, and gives it the keyboard.
    fn bring_to_front(&self, window_id: &str) {
        let manager = windows_of(&self.page);
        if manager.get().expanded_window_id.is_some() {
            manager.set_expanded_window(Some(window_id));
        } else {
            manager.focus_window(window_id);
        }
        let (page, project_id) = (self.page.clone(), self.project_id.clone());
        let selector = format!("[data-testid=\"window-frame-{window_id}\"] .xterm-helper-textarea");
        page::next_frame(move || {
            if page.project_id() != project_id {
                return;
            }
            if let Some(field) = find(&selector) {
                page::focus(&field);
            }
        });
    }

    /// Shows the terminal that a prompt or another window asked for.
    fn reveal(&self, session_id: &str) {
        let page = &self.page;
        page.sessions
            .set(|state| state.clear_command_terminal_reveal(session_id));
        let state = page.sessions.get();
        let session = state
            .sessions
            .iter()
            .find(|session| session.id == session_id);
        let live = session.filter(|session| is_live_session_status(session.status));
        let slot = live.and_then(|session| session.command_terminal_slot.as_ref()?.as_deref());
        let Some(slot) = slot.filter(|slot| !slot.is_empty()) else {
            return;
        };
        self.change_layout(|| {
            self.bring_to_front(&open_command_terminal_window_in_slot(page, slot))
        });
        page.window.claim_arrival_focus(session_id);
    }

    /// Gives each prompt that waits for a terminal a slot of its own.
    fn place_waiting_prompts(&self, project_id: &str) {
        let page = &self.page;
        self.change_layout(|| {
            let take = || {
                page.sessions
                    .take_command_terminal_prompt_launch(Some(project_id))
            };
            let mut has_unplaced_prompt = false;
            while let Some(launch) = take() {
                let Some(slot) = next_free_slot(&occupied_command_terminal_slots(page)) else {
                    has_unplaced_prompt = true;
                    continue;
                };
                page.sessions.set(|state| {
                    state.request_command_terminal_prompt(project_id, &slot, &launch.prompt_id);
                });
                self.bring_to_front(&open_command_terminal_window_in_slot(page, &slot));
            }
            if has_unplaced_prompt {
                // `toastNoTerminalForBoardPrompt`
                page.toasts.add_toast(NewToast::timed(
                    ToastVariant::Warning,
                    t!("Couldn't run the prompt"),
                    t!("Stop a terminal first."),
                ));
            }
        });
    }

    fn stop(&self, terminal: RailCommandTerminal) {
        let killed = kill_command_terminal_in_slot(&self.page, &terminal.slot);
        let actions = self.clone();
        drop(self.page.start(async move {
            killed.await;
            actions.change_layout(|| windows_of(&actions.page).close_window(&terminal.window_id));
        }));
    }

    /// Opens the window that shows the terminals in place of the panel.
    fn open_in_new_window(&self, project_id: String, project_name: String) {
        let opened = self.page.ask(Open {
            descriptor: PopOutDescriptor::CommandTerminal(PopOutProjectParams {
                project_id,
                project_name,
                focus_session_id: None,
            }),
            seed: None,
        });
        let page = self.page.clone();
        drop(self.page.start(async move {
            if opened.await.unwrap_or(false) {
                return;
            }
            page.toasts.add_toast(NewToast::timed(
                ToastVariant::Error,
                t!("Couldn't open the window"),
                t!("The terminals are back in the panel."),
            ));
            page.sessions
                .set(|state| state.pending_open_command_terminal = true);
        }));
    }
}

/// How many slots of the project are taken.
fn use_command_terminal_at_cap(page: &CommandTerminalPage, project_id: Option<&str>) -> bool {
    let window_slots = use_store(windows_of(page).store(), slots_of);
    let project_id = project_id.map(str::to_owned);
    let live_slots = use_store(page.sessions.store(), move |state| {
        let slots = select_live_command_terminal_slots(&state.sessions, project_id.as_deref());
        slots.into_iter().collect::<IndexSet<String>>()
    });
    window_slots.union(&live_slots).count() >= MAX_COMMAND_TERMINALS as usize
}

/// Whether a window has no session yet. The window of its own could not take that one over.
fn use_terminals_starting(page: &CommandTerminalPage, project_id: Option<&str>) -> bool {
    let window_slots = use_store(windows_of(page).store(), slots_of);
    let project_id = project_id.map(str::to_owned);
    use_store(page.sessions.store(), move |state| {
        let Some(project_id) = project_id.as_deref() else {
            return false;
        };
        let has_session = |slot: &String| {
            state
                .transient_sessions
                .contains_key(&transient_key(project_id, slot))
        };
        !window_slots.iter().all(has_session)
    })
}

/// The windows of the Command Terminal, with their rail. It needs a [`CommandTerminalPage`] and the windows' app
/// around it.
#[component]
pub fn CommandTerminalLayer(
    onhide: Callback<()>,
    #[props(default)] host: CommandTerminalHost,
) -> Element {
    let page = use_command_terminal_page();
    let manager = windows_of(&page).clone();
    let layer_root = use_hook(|| {
        let root = ElementRef::default();
        if host == CommandTerminalHost::Panel {
            root.set(portal_host(COMMAND_LAYER_ROOT_ID));
        }
        root
    });
    let mut terminal_area = use_signal(|| None::<ElementRef>);
    let mut population_ready = use_signal(|| false);
    let project = use_store(page.projects.store(), |state| {
        let project = state.current_project.as_ref()?;
        Some((project.id.clone(), project.name.clone()))
    });
    let (project_id, project_name) = project.unzip();
    let terminal_count = use_store(manager.store(), |state| state.windows.len());
    let expanded = use_store(manager.store(), |state| state.expanded_window_id.is_some());
    let rail_folded = use_store(page.configs.store(), |state| {
        state.config.command_terminal_rail.collapsed
    });
    let ready = use_callback(move |()| population_ready.set(true));
    let emptied = use_callback(move |()| {
        population_ready.set(false);
        onhide.call(());
    });

    let grid_minimum =
        command_terminal_grid_minimum(terminal_count, expanded, COMMAND_TERMINAL_FLOOR);
    let place_grid_minimum =
        command_terminal_grid_minimum(terminal_count, false, COMMAND_TERMINAL_FLOOR);
    let rail_minimum_width = if rail_folded {
        COMMAND_RAIL_COLLAPSED_WIDTH_PX.get()
    } else {
        COMMAND_RAIL_MIN_WIDTH_PX.get()
    };
    let area_min_width = command_terminal_area_min_width(grid_minimum.width, rail_minimum_width);
    let at_cap = use_command_terminal_at_cap(&page, project_id.as_deref());
    let terminals_starting = use_terminals_starting(&page, project_id.as_deref());
    let (rail_terminals, front_window_id) = use_rail_terminals(&page);

    let actions = {
        let (page, project_id) = (page.clone(), project_id.clone());
        move || LayerActions {
            page: page.clone(),
            project_id: project_id.clone(),
            terminal_area: terminal_area.peek().clone(),
        }
    };
    let panel_width = use_hook(PanelWidthRef::default);
    use_context_provider(|| panel_width.clone());
    let new_terminal = use_callback({
        let actions = actions.clone();
        move |()| {
            let actions = actions();
            actions.change_layout(|| spawn_additional_command_terminal(&actions.page));
        }
    });
    let approach = use_callback({
        let page = page.clone();
        move |()| page.ready_next_terminal()
    });
    let resume = use_callback({
        let actions = actions.clone();
        move |entry: Shared<CommandTerminalHistoryEntry>| {
            let actions = actions();
            actions.change_layout(|| {
                resume_command_terminal_conversation(&actions.page, &entry.agent_session_id);
            });
        }
    });
    let bring_to_front = use_callback({
        let actions = actions.clone();
        move |window_id: String| actions().bring_to_front(&window_id)
    });
    let stop = use_callback({
        let actions = actions.clone();
        move |terminal| actions().stop(terminal)
    });
    let change_layout = use_callback({
        let actions = actions.clone();
        move |change: Box<dyn FnOnce()>| actions().change_layout(change)
    });
    let adopt_held_layout = use_callback({
        let actions = actions.clone();
        move |()| actions().adopt_held_layout()
    });
    let open_in_new_window = use_callback({
        let (actions, project) = (actions.clone(), project_id.clone().zip(project_name));
        move |()| {
            if let Some((id, name)) = project.clone() {
                let actions = actions();
                onhide.call(());
                actions.open_in_new_window(id, name);
            }
        }
    });
    let context = use_context_provider(|| CommandTerminalLayerContext::new(onhide, actions()));
    context.set_actions(actions());

    let reveal = use_store(page.sessions.store(), |state| {
        state.command_terminal_reveal.clone()
    });
    use_effect_on((reveal, project_id.clone()), {
        let actions = actions.clone();
        move |(reveal, project_id)| {
            let actions = actions();
            let is_here = project_id.is_some() && actions.page.project_id() == *project_id;
            let reveal = reveal.as_ref().filter(|_| is_here);
            if let Some(reveal) =
                reveal.filter(|reveal| Some(&reveal.project_id) == project_id.as_ref())
            {
                actions.reveal(&reveal.session_id);
            }
        }
    });
    let is_prompt_waiting = use_store(page.sessions.store(), {
        let project_id = project_id.clone();
        move |state| {
            let mut launches = state.command_terminal_prompt_launches.iter();
            launches.any(|launch| Some(&launch.project_id) == project_id.as_ref())
        }
    });
    let is_ready = population_ready();
    use_effect_after_children(
        (is_prompt_waiting && is_ready, project_id.clone()),
        move |(is_due, project_id)| {
            let actions = actions();
            let project_id = project_id.as_deref().filter(|_| *is_due);
            if let Some(project_id) = project_id
                && actions.page.project_id().as_deref() == Some(project_id)
            {
                actions.place_waiting_prompts(project_id);
            }
        },
    );

    let rail = rsx! {
        CommandTerminalRail {
            project_id,
            at_cap,
            terminals: rail_terminals,
            front_window_id,
            terminals_min_width: grid_minimum.width,
            onnewterminal: new_terminal,
            onresume: resume,
            onbringtofront: bring_to_front,
            onstop: stop,
            onlayoutchange: change_layout,
        }
    };
    let area_ready = use_callback(move |area: ElementRef| terminal_area.set(Some(area)));
    let shown_area = terminal_area();
    let own_area = use_element_ref();
    let starting_reason = terminals_starting.then(|| t!("Wait for the terminals to start."));
    let is_empty = is_ready && terminal_count == 0 && !is_prompt_waiting;
    rsx! {
        // Before the panel they show in. Dioxus takes these away in this order, and the panel leaves the page as
        // soon as it is dropped. A name field with the focus would lose it there and save what was typed so far.
        if let Some(area) = shown_area {
            WindowManagerLayer {
                manager,
                layer: command_layer_options(),
                portal_host_id: COMMAND_LAYER_ROOT_ID,
                portal_host: area.clone(),
                overlay_test_id: "command-window-overlay",
                overlay_class_name: "absolute inset-0 pointer-events-none",
                bridges: rsx! {
                    CommandBridges { onhide, onready: ready, onemptied: emptied }
                },
            }
            if is_empty {
                PlacedIn {
                    host: area,
                    draw: move |placed: Vec<Attribute>| rsx! {
                        StartConversationTarget { onstart: new_terminal, onapproach: approach, placed }
                    },
                }
            }
        }
        if host == CommandTerminalHost::Window {
            div {
                class: "flex flex-1 min-h-0",
                "data-testid": "command-terminal-detached",
                {rail}
                div {
                    onmounted: move |event| {
                        own_area.keep(&event);
                        area_ready.call(own_area.clone());
                    },
                    class: "relative flex-1",
                    min_width: area_min_width,
                    "data-testid": "command-terminal-area",
                }
            }
        } else {
            PlacedIn {
                host: layer_root,
                draw: move |placed: Vec<Attribute>| rsx! {
                    // The second class is `BESIDE_RAIL_CLASS`: the app's own rail is never covered.
                    div {
                        class: "fixed left-16 right-0 top-10 bottom-9 z-[45] pointer-events-none",
                        "data-testid": "command-terminal-layer",
                        ..placed,
                        CommandBackdrop { onhide }
                        CommandTerminalPanel {
                            onhide,
                            min_size: panel_min_size_for(grid_minimum, rail_minimum_width),
                            terminal_count,
                            place_min_size: panel_min_size_for(place_grid_minimum, rail_minimum_width),
                            terminal_area_min_width: area_min_width.clone(),
                            onresizestart: adopt_held_layout,
                            width_change: panel_width.clone(),
                            chrome: PANEL_CHROME,
                            onterminalareaready: area_ready,
                            onopeninnewwindow: open_in_new_window,
                            open_in_new_window_disabled_reason: starting_reason.clone(),
                            rail: rail.clone(),
                        }
                    }
                },
            }
        }
    }
}

/// The slots of the windows that show, in the order of the store (`TaskWindows::command_terminal_slots`).
#[must_use]
pub fn command_terminal_window_slots(manager: &WindowManager) -> Vec<String> {
    let state = manager.get();
    let windows = state.windows.values();
    windows
        .map(|window: &Shared<ManagedWindow>| window.anchor.clone())
        .collect()
}
