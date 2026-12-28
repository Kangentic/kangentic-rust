//! The windows of one layer, and everything that can be done to them.
//!
//! The app has five layers, each a [`WindowManager`] of its own: [`window_managers`]. An action has the name it
//! has in the original, and none of them needs a component to run in.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::prelude::{GlobalSignal, ReadableExt, Signal};
use kangentic_shared_types::{ConversationTabRequest, SerializedWorkspace};
use kangentic_ui_stores_board::{Shared, Store, Subscription};

use super::geometry::{
    ContainerSize, PixelRect, clamp_geometry, default_window_geometry, max, min,
};
use super::layer_mount_registry::LayerMounts;
use super::monitor_anchor::monitor_anchor_to_task_id;
use super::tree_invariants::find_window_tree_violations;
use super::types::{
    FractionalRect, ManagedWindow, SplitDirection, TileNode, TileTree, WindowContentKind,
    WindowMap, WindowSessionStatus, WindowState,
};
use super::window_close_registry::WindowClosers;
use crate::bridge::retained_task_snapshots::RetainedTasks;
use crate::persistence::restore_workspace::WorkspaceRestores;
use crate::persistence::workspace::{RestoreContext, deserialize_workspace, serialize_workspace};
use crate::tiling::host_arrangement::{TileIdKind, host_arrangement_tree};
use crate::tiling::resolve_layout::{LayoutOptions, TileLayout, resolve_tile_layout};
use crate::tiling::tree_ops::{
    self, TileInsertSide, collect_window_ids, insert_window_into_tree, remove_window_from_tree,
    swap_windows_in_tree, tree_contains_window, wrap_tree_with_root,
};

/// How near a window has to be to the edges for another one to dock beside it.
const PARTNER_EDGE_TOLERANCE: f64 = 0.06;

kangentic_ui_stores_board::state! {
    /// The windows of a layer.
    WindowStoreState,
    /// A field of [`WindowStoreState`].
    WindowStoreField {
        windows: Shared<WindowMap> = Windows "windows",
        /// The windows somebody can see, from the back to the front.
        order: Shared<Vec<String>> = Order "order",
        focused_window_id: Option<String> = FocusedWindowId "focusedWindowId",
        z_counter: i32 = ZCounter "zCounter",
        tile_tree: Option<TileTree> = TileTree "tileTree",
        /// The part of the overlay the tiled windows fill.
        tile_tree_rect: FractionalRect = TileTreeRect "tileTreeRect" or FractionalRect::FULL,
        /// The one that covers the others of a layer that arranges its windows itself.
        expanded_window_id: Option<String> = ExpandedWindowId "expandedWindowId",
    }
}

impl WindowStoreState {
    /// The windows somebody can see or could.
    pub fn live_windows(&self) -> impl Iterator<Item = &Shared<ManagedWindow>> {
        self.windows.values().filter(|window| !window.is_dormant())
    }

    #[must_use]
    pub fn window(&self, id: &str) -> Option<&Shared<ManagedWindow>> {
        self.windows.get(id)
    }

    /// Takes a window out of the tiles, if it is in them.
    fn evict(&mut self, id: &str) {
        let is_tiled = self
            .tile_tree
            .as_ref()
            .is_some_and(|tree| tree_contains_window(tree, id));
        if is_tiled {
            let (tree, rect) = (&mut self.tile_tree, &mut self.tile_tree_rect);
            self.windows
                .change(|windows| evict_window_from_tiling(windows, tree, rect, id));
        }
    }

    fn change_window(&mut self, id: &str, change: impl FnOnce(&mut ManagedWindow)) {
        self.windows
            .change(|windows| change_in(windows, id, change));
    }

    /// Takes a window out of the order, and gives the focus it had to the one now in front.
    fn step_back(&mut self, id: &str) {
        self.order.change(|order| order.retain(|other| other != id));
        if self.focused_window_id.as_deref() == Some(id) {
            self.focused_window_id = self.order.last().cloned();
        }
    }

    /// Puts a window in front of the others, with the focus.
    fn step_forward(&mut self, id: &str) {
        self.z_counter += 1;
        let z_index = self.z_counter;
        self.change_window(id, |window| window.z_index = z_index);
        self.order.change(|order| {
            order.retain(|other| other != id);
            order.push(id.to_owned());
        });
        self.focused_window_id = Some(id.to_owned());
    }

    fn clear_tiles(&mut self) {
        self.tile_tree = None;
        self.tile_tree_rect = FractionalRect::FULL;
    }
}

fn change_in(windows: &mut WindowMap, id: &str, change: impl FnOnce(&mut ManagedWindow)) {
    if let Some(window) = windows.get_mut(id) {
        window.change(change);
    }
}

fn mark_window_tiled(window: &mut ManagedWindow, leaf_id: String) {
    window.state = WindowState::Tiled;
    window.leaf_id = Some(leaf_id);
    window.restore_geometry.get_or_insert(window.geometry);
}

fn float_at(window: &mut ManagedWindow, geometry: FractionalRect) {
    window.state = WindowState::Floating;
    window.leaf_id = None;
    window.geometry = geometry;
    window.restore_geometry = None;
}

/// The tiles as fractions of the overlay.
fn fractional_layout(tree: &TileTree, rect: FractionalRect) -> TileLayout {
    let size = ContainerSize {
        width: rect.w,
        height: rect.h,
    };
    let options = LayoutOptions {
        left: rect.x,
        top: rect.y,
        ..LayoutOptions::default()
    };
    resolve_tile_layout(tree, size, options)
}

fn as_fractions(rect: PixelRect) -> FractionalRect {
    FractionalRect::new(rect.left, rect.top, rect.width, rect.height)
}

/// The smallest place that holds all of them.
fn bounds_of(rects: &[PixelRect]) -> FractionalRect {
    let least = |of: fn(&PixelRect) -> f64| rects.iter().map(of).fold(f64::INFINITY, min);
    let most = |of: fn(&PixelRect) -> f64| rects.iter().map(of).fold(f64::NEG_INFINITY, max);
    let (left, top) = (least(|rect| rect.left), least(|rect| rect.top));
    let right = most(|rect| rect.left + rect.width);
    let bottom = most(|rect| rect.top + rect.height);
    FractionalRect::new(left, top, right - left, bottom - top)
}

fn rects_of(layout: &TileLayout, ids: &[String]) -> Vec<PixelRect> {
    ids.iter()
        .filter_map(|id| layout.rects.get(id).copied())
        .collect()
}

/// The side of the tiles a window lies on.
fn root_side_for_window(geometry: FractionalRect, footprint: FractionalRect) -> TileInsertSide {
    let delta_x = geometry.x + geometry.w / 2.0 - (footprint.x + footprint.w / 2.0);
    let delta_y = geometry.y + geometry.h / 2.0 - (footprint.y + footprint.h / 2.0);
    if delta_x.abs() >= delta_y.abs() {
        if delta_x < 0.0 {
            TileInsertSide::Left
        } else {
            TileInsertSide::Right
        }
    } else if delta_y < 0.0 {
        TileInsertSide::Top
    } else {
        TileInsertSide::Bottom
    }
}

/// Floats a tiled window where it was before. Two or more that stay keep their tiles, and a last one is snapped
/// to where it is.
fn evict_window_from_tiling(
    windows: &mut WindowMap,
    tile_tree: &mut Option<TileTree>,
    tile_tree_rect: &mut FractionalRect,
    window_id: &str,
) {
    let Some(tree) = tile_tree
        .clone()
        .filter(|tree| tree_contains_window(tree, window_id))
    else {
        return;
    };
    let layout = fractional_layout(&tree, *tile_tree_rect);
    change_in(windows, window_id, |window| {
        let held = layout
            .rects
            .get(window_id)
            .map(|rect| clamp_geometry(as_fractions(*rect)));
        let geometry = window.restore_geometry.or(held).unwrap_or(window.geometry);
        float_at(window, geometry);
    });
    let pruned = remove_window_from_tree(Some(&tree), window_id);
    let remaining = collect_window_ids(pruned.as_ref());
    if let (Some(pruned), 2..) = (&pruned, remaining.len()) {
        // When the root itself went, what is left fills only its own part.
        if let (TileNode::Split(before), TileNode::Split(after)) = (&*tree, &**pruned)
            && before.id != after.id
        {
            let rects = rects_of(&layout, &remaining);
            if !rects.is_empty() {
                *tile_tree_rect = bounds_of(&rects);
            }
        }
        *tile_tree = Some(pruned.clone());
        return;
    }
    if let [lone_id] = remaining.as_slice()
        && let Some(rect) = layout.rects.get(lone_id)
    {
        let geometry = if *tile_tree_rect == FractionalRect::FULL {
            clamp_geometry(as_fractions(*rect))
        } else {
            clamp_geometry(*tile_tree_rect)
        };
        change_in(windows, lone_id, |lone| {
            lone.state = WindowState::Snapped;
            lone.geometry = geometry;
            lone.leaf_id = None;
            lone.restore_geometry.get_or_insert(geometry);
        });
    }
    *tile_tree = None;
    *tile_tree_rect = FractionalRect::FULL;
}

fn remap_window_ids(node: &TileTree, new_ids: &HashMap<String, String>) -> TileTree {
    match &**node {
        TileNode::Leaf(leaf) => new_ids.get(&leaf.window_id).map_or_else(
            || node.clone(),
            |window_id| TileNode::leaf(leaf.id.clone(), window_id.clone()),
        ),
        TileNode::Split(split) => TileNode::split(
            split.id.clone(),
            split.direction,
            split
                .children
                .iter()
                .map(|child| remap_window_ids(child, new_ids))
                .collect(),
            split.sizes.clone(),
        ),
    }
}

/// A side edge of the overlay a window docks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockEdge {
    Left,
    Right,
}

impl DockEdge {
    fn half(self) -> FractionalRect {
        match self {
            Self::Left => FractionalRect::new(0.0, 0.0, 0.5, 1.0),
            Self::Right => FractionalRect::new(0.5, 0.0, 0.5, 1.0),
        }
    }

    fn side(self) -> TileInsertSide {
        match self {
            Self::Left => TileInsertSide::Left,
            Self::Right => TileInsertSide::Right,
        }
    }

    /// Whether a window fills the height beside this edge's half, up to the edge across.
    fn has_partner(self, candidate: &ManagedWindow) -> bool {
        let place = candidate.geometry;
        let far = 1.0 - PARTNER_EDGE_TOLERANCE;
        let is_full_height = place.y < PARTNER_EDGE_TOLERANCE && place.y + place.h > far;
        let is_across = match self {
            Self::Left => place.x + place.w > far,
            Self::Right => place.x < PARTNER_EDGE_TOLERANCE,
        };
        !candidate.is_dormant()
            && matches!(
                candidate.state,
                WindowState::Snapped | WindowState::Floating
            )
            && is_full_height
            && is_across
            && place.w < 0.9
    }
}

/// What a new window is opened with.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OpenWindow {
    /// The layer's own kind when there is none.
    pub kind: Option<WindowContentKind>,
    pub anchor: String,
    pub session_id: Option<String>,
    pub title: String,
    pub initial_edit: bool,
    pub opened_done: bool,
    pub skip_enter_animation: bool,
    /// Opens it unseen, for a page an agent works in.
    pub parked: bool,
    pub guest_pending_until: Option<i64>,
    pub scroll_to_turn_uuid: Option<String>,
    pub conversation_tab: Option<ConversationTabRequest>,
    pub project_id: Option<String>,
}

/// What differs from one layer to another.
#[derive(Debug, Clone, Copy)]
pub struct WindowManagerOptions {
    /// Starts the ids of its windows.
    pub id_prefix: &'static str,
    pub kind: WindowContentKind,
    /// The task an anchor of the layer names. Without it, the anchor is the task.
    pub anchor_to_task_id: Option<fn(&str) -> &str>,
}

struct Inner {
    store: Store<WindowStoreState>,
    options: WindowManagerOptions,
    windows_made: Cell<u32>,
    tiles_made: Cell<u32>,
    /// Looks after the tiles in a development build.
    _watch: Option<Subscription>,
}

/// One layer of windows. A clone is the same layer.
#[derive(Clone)]
pub struct WindowManager(Rc<Inner>);

impl PartialEq for WindowManager {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl WindowManager {
    /// `createWindowManagerStore`
    #[must_use]
    pub fn new(options: WindowManagerOptions) -> Self {
        let store = Store::<WindowStoreState>::default();
        let watch = cfg!(debug_assertions).then(|| {
            store.subscribe(move |state, _| {
                let violations =
                    find_window_tree_violations(&state.windows, state.tile_tree.as_ref());
                if !violations.is_empty() {
                    tracing::error!(
                        layer = options.id_prefix,
                        ?violations,
                        "tiling invariant violated"
                    );
                }
            })
        });
        Self(Rc::new(Inner {
            store,
            options,
            windows_made: Cell::new(0),
            tiles_made: Cell::new(0),
            _watch: watch,
        }))
    }

    /// For who listens. A change goes through the actions.
    #[must_use]
    pub fn store(&self) -> &Store<WindowStoreState> {
        &self.0.store
    }

    #[must_use]
    pub fn get(&self) -> Rc<WindowStoreState> {
        self.0.store.get()
    }

    #[must_use]
    pub fn options(&self) -> &WindowManagerOptions {
        &self.0.options
    }

    /// The task an anchor of this layer names.
    #[must_use]
    pub fn task_id_of<'a>(&self, anchor: &'a str) -> &'a str {
        match self.0.options.anchor_to_task_id {
            Some(task_id_of) => task_id_of(anchor),
            None => anchor,
        }
    }

    fn set(&self, change: impl FnOnce(&mut WindowStoreState)) {
        self.0.store.set(change);
    }

    fn next_window_id(&self) -> String {
        let made = self.0.windows_made.get() + 1;
        self.0.windows_made.set(made);
        format!("{}-window-{made}", self.0.options.id_prefix)
    }

    fn next_tile_id(&self, kind: TileIdKind) -> String {
        let made = self.0.tiles_made.get() + 1;
        self.0.tiles_made.set(made);
        format!("{}-{}-{made}", self.0.options.id_prefix, kind.as_str())
    }

    /// Opens a window and gives back its id. One that is open for the same thing comes to the front instead,
    /// and goes to the turn or the tab that is asked for.
    pub fn open_window(&self, input: OpenWindow) -> String {
        let current = self.get();
        let kind = input.kind.unwrap_or(self.0.options.kind);
        let scroll_to_turn_uuid = input.scroll_to_turn_uuid.filter(|turn| !turn.is_empty());
        let existing = current
            .windows
            .values()
            .find(|window| window.kind == kind && window.anchor == input.anchor);
        if let Some(existing) = existing {
            let id = existing.id.clone();
            if input.parked {
                return id;
            }
            self.focus_window(&id);
            if scroll_to_turn_uuid.is_some() || input.conversation_tab.is_some() {
                self.set(|state| {
                    state.change_window(&id, |window| {
                        if scroll_to_turn_uuid.is_some() {
                            window.scroll_to_turn_uuid = scroll_to_turn_uuid;
                        }
                        if input.conversation_tab.is_some() {
                            window.conversation_tab = input.conversation_tab;
                        }
                    });
                });
            }
            return id;
        }
        let id = self.next_window_id();
        let z_index = current.z_counter + i32::from(!input.parked);
        let has_session = input
            .session_id
            .as_ref()
            .is_some_and(|session_id| !session_id.is_empty());
        let window = ManagedWindow {
            id: id.clone(),
            kind,
            anchor: input.anchor,
            session_id: input.session_id,
            geometry: default_window_geometry(current.order.len()),
            state: WindowState::Floating,
            z_index,
            leaf_id: None,
            session_status: if has_session {
                WindowSessionStatus::Live
            } else {
                WindowSessionStatus::Closed
            },
            restore_geometry: None,
            title: input.title,
            initial_edit: input.initial_edit,
            opened_done: input.opened_done,
            skip_enter_animation: input.skip_enter_animation,
            retained_project_id: None,
            parked: input.parked,
            guest_pending_until: input.guest_pending_until,
            scroll_to_turn_uuid,
            conversation_tab: input.conversation_tab,
            project_id: input.project_id.filter(|project_id| !project_id.is_empty()),
        };
        self.set(|state| {
            let is_parked = window.parked;
            state.windows.change(|windows| {
                windows.insert(id.clone(), Shared::new(window));
            });
            if is_parked {
                return;
            }
            state.order.change(|order| order.push(id.clone()));
            state.focused_window_id = Some(id.clone());
            state.z_counter = z_index;
            if state.expanded_window_id.is_some() {
                state.expanded_window_id = Some(id.clone());
            }
        });
        id
    }

    /// The window went to the turn it was opened at.
    pub fn clear_window_scroll_target(&self, id: &str) {
        self.set(|state| {
            if state
                .window(id)
                .is_some_and(|window| window.scroll_to_turn_uuid.is_some())
            {
                state.change_window(id, |window| window.scroll_to_turn_uuid = None);
            }
        });
    }

    /// The window shows the tab it was opened at.
    pub fn clear_conversation_tab(&self, id: &str) {
        self.set(|state| {
            if state
                .window(id)
                .is_some_and(|window| window.conversation_tab.is_some())
            {
                state.change_window(id, |window| window.conversation_tab = None);
            }
        });
    }

    pub fn close_window(&self, id: &str) {
        self.set(|state| {
            if state.window(id).is_none() {
                return;
            }
            state.evict(id);
            state.windows.change(|windows| {
                windows.shift_remove(id);
            });
            state.step_back(id);
            if state.expanded_window_id.as_deref() == Some(id) {
                state.expanded_window_id = None;
            }
        });
    }

    /// Brings a window to the front. A parked one stays where it is.
    pub fn focus_window(&self, id: &str) {
        self.set(|state| {
            let is_parked = state.window(id).is_none_or(|window| window.parked);
            if !is_parked && state.focused_window_id.as_deref() != Some(id) {
                state.step_forward(id);
            }
        });
    }

    /// Hides a window and leaves it there.
    ///
    /// The original leaves `expandedWindowId` alone here, which [`Self::close_window`] does not.
    pub fn park_window(&self, id: &str) {
        self.set(|state| {
            if state.window(id).is_none_or(|window| window.parked) {
                return;
            }
            state.evict(id);
            state.change_window(id, |window| window.parked = true);
            state.step_back(id);
        });
    }

    pub fn unpark_window(&self, id: &str) {
        self.set(|state| {
            if !state.window(id).is_some_and(|window| window.parked) {
                return;
            }
            state.change_window(id, |window| {
                window.parked = false;
                window.guest_pending_until = None;
            });
            state.step_forward(id);
        });
    }

    /// Lets a parked window wait longer for its page.
    pub fn extend_guest_grace(&self, id: &str, until: i64) {
        self.set(|state| {
            let waits_shorter = state.window(id).is_some_and(|window| {
                window.parked
                    && window
                        .guest_pending_until
                        .is_some_and(|known| known < until)
            });
            if waits_shorter {
                state.change_window(id, |window| window.guest_pending_until = Some(until));
            }
        });
    }

    /// Lets go of the windows that were kept for a project.
    pub fn release_retained_windows(&self, project_id: &str) {
        self.set(|state| {
            let is_kept =
                |window: &ManagedWindow| window.retained_project_id.as_deref() == Some(project_id);
            if !state.windows.values().any(|window| is_kept(window)) {
                return;
            }
            state.windows.change(|windows| {
                for window in windows.values_mut().filter(|window| is_kept(window)) {
                    window.change(|window| window.retained_project_id = None);
                }
            });
        });
    }

    /// Floats a window at a place.
    pub fn set_geometry(&self, id: &str, geometry: FractionalRect) {
        self.set(|state| {
            if state.window(id).is_some() {
                state.evict(id);
                state.change_window(id, |window| float_at(window, clamp_geometry(geometry)));
            }
        });
    }

    pub fn maximize_window(&self, id: &str) {
        self.set(|state| {
            if state
                .window(id)
                .is_some_and(|window| window.state != WindowState::Maximized)
            {
                state.change_window(id, |window| {
                    window.state = WindowState::Maximized;
                    window.restore_geometry = Some(window.geometry);
                });
            }
        });
    }

    /// Puts a window on a part of the overlay, and remembers where it was.
    pub fn snap_window(&self, id: &str, geometry: FractionalRect) {
        self.set(|state| {
            if state.window(id).is_some() {
                state.evict(id);
                state.change_window(id, |window| {
                    window.restore_geometry.get_or_insert(window.geometry);
                    window.geometry = clamp_geometry(geometry);
                    window.state = WindowState::Snapped;
                });
            }
        });
    }

    /// Puts a window on the left or right half: as a new pane of the tiles, tiled with the window on the other
    /// half, or alone.
    pub fn dock_window(&self, id: &str, edge: DockEdge) {
        let current = self.get();
        if current.window(id).is_none() {
            return;
        }
        if let Some(tree) = &current.tile_tree
            && !tree_contains_window(tree, id)
        {
            let leaf_id = self.next_tile_id(TileIdKind::Leaf);
            let leaf = TileNode::leaf(leaf_id.clone(), id);
            let split_id = self.next_tile_id(TileIdKind::Split);
            let next = wrap_tree_with_root(tree, leaf, edge.side(), split_id);
            self.set(|state| {
                state.tile_tree = Some(next);
                state.tile_tree_rect = FractionalRect::FULL;
                state.change_window(id, |window| mark_window_tiled(window, leaf_id));
            });
            return;
        }
        let partner = current
            .windows
            .values()
            .filter(|_| current.tile_tree.is_none())
            .find(|window| window.id != id && edge.has_partner(window));
        let Some(partner) = partner else {
            self.snap_window(id, edge.half());
            return;
        };
        let (left, right) = match edge {
            DockEdge::Left => (id, partner.id.as_str()),
            DockEdge::Right => (partner.id.as_str(), id),
        };
        let (tree, leaf_ids) = self.pair(SplitDirection::Horizontal, left, right);
        self.set(|state| {
            state.tile_tree = Some(tree);
            state.tile_tree_rect = FractionalRect::FULL;
            mark_pair(state, [left, right], leaf_ids);
        });
    }

    /// A split of two windows, and the id of each one's leaf.
    fn pair(
        &self,
        direction: SplitDirection,
        first: &str,
        second: &str,
    ) -> (TileTree, [String; 2]) {
        let leaf_ids = [
            self.next_tile_id(TileIdKind::Leaf),
            self.next_tile_id(TileIdKind::Leaf),
        ];
        let children = vec![
            TileNode::leaf(leaf_ids[0].clone(), first),
            TileNode::leaf(leaf_ids[1].clone(), second),
        ];
        let split_id = self.next_tile_id(TileIdKind::Split);
        (
            TileNode::split(split_id, direction, children, vec![0.5, 0.5]),
            leaf_ids,
        )
    }

    /// Tiles a window beside another one.
    pub fn dock_into_window(&self, dragged_id: &str, target_id: &str, side: TileInsertSide) {
        let current = self.get();
        let (Some(dragged), Some(target)) = (current.window(dragged_id), current.window(target_id))
        else {
            return;
        };
        if dragged_id == target_id || dragged.is_dormant() || target.is_dormant() {
            return;
        }
        let tree = remove_window_from_tree(current.tile_tree.as_ref(), dragged_id);
        if let Some(tree) = &tree
            && tree_contains_window(tree, target_id)
        {
            let leaf_id = self.next_tile_id(TileIdKind::Leaf);
            let split_id = self.next_tile_id(TileIdKind::Split);
            let next = insert_window_into_tree(
                tree,
                target_id,
                dragged_id,
                leaf_id.clone(),
                split_id,
                side,
            );
            self.set(|state| {
                state.tile_tree = Some(next);
                state.change_window(dragged_id, |window| mark_window_tiled(window, leaf_id));
            });
            return;
        }
        // The leaf of the dragged window gets its id first, on whichever side it goes.
        let leaf_ids = [
            self.next_tile_id(TileIdKind::Leaf),
            self.next_tile_id(TileIdKind::Leaf),
        ];
        let mut children = vec![
            TileNode::leaf(leaf_ids[0].clone(), dragged_id),
            TileNode::leaf(leaf_ids[1].clone(), target_id),
        ];
        if !side.is_first() {
            children.reverse();
        }
        let split_id = self.next_tile_id(TileIdKind::Split);
        let pair = TileNode::split(split_id, side.direction(), children, vec![0.5, 0.5]);
        let (next, footprint) = if let Some(tree) = &tree {
            let root_side = root_side_for_window(target.geometry, current.tile_tree_rect);
            let split_id = self.next_tile_id(TileIdKind::Split);
            (
                wrap_tree_with_root(tree, pair, root_side, split_id),
                FractionalRect::FULL,
            )
        } else if target.state == WindowState::Maximized {
            (pair, FractionalRect::FULL)
        } else {
            (pair, clamp_geometry(target.geometry))
        };
        self.set(|state| {
            state.tile_tree = Some(next);
            state.tile_tree_rect = footprint;
            mark_pair(state, [dragged_id, target_id], leaf_ids);
        });
    }

    /// Moves a seam between two panes.
    pub fn set_seam_ratio(&self, split_id: &str, index: usize, pair_ratio: f64) {
        self.set(|state| {
            if let Some(tree) = &state.tile_tree {
                state.tile_tree = Some(tree_ops::set_seam_ratio(tree, split_id, index, pair_ratio));
            }
        });
    }

    pub fn set_split_sizes(&self, split_id: &str, sizes: &[f64]) {
        self.set(|state| {
            if let Some(tree) = &state.tile_tree {
                state.tile_tree = Some(tree_ops::set_split_sizes(tree, split_id, sizes));
            }
        });
    }

    pub fn set_tile_tree_rect(&self, rect: FractionalRect) {
        self.set(|state| {
            if state.tile_tree.is_some() {
                state.tile_tree_rect = clamp_geometry(rect);
            }
        });
    }

    /// Makes the tiles larger until every pane has at least this size, all in pixels.
    pub fn enforce_min_pane_size(&self, least: ContainerSize, overlay: ContainerSize) {
        self.set(|state| {
            let Some(tree) = &state.tile_tree else {
                return;
            };
            if overlay.width <= 0.0 || overlay.height <= 0.0 {
                return;
            }
            let rect = state.tile_tree_rect;
            let layout = fractional_layout(
                tree,
                FractionalRect::new(
                    rect.x * overlay.width,
                    rect.y * overlay.height,
                    rect.w * overlay.width,
                    rect.h * overlay.height,
                ),
            );
            let rects = layout.rects.values();
            let narrowest = rects
                .clone()
                .map(|rect| rect.width)
                .fold(f64::INFINITY, min);
            let shortest = rects.map(|rect| rect.height).fold(f64::INFINITY, min);
            if !narrowest.is_finite() {
                return;
            }
            let wider = grow(least.width, narrowest, rect.x, rect.w);
            let taller = grow(least.height, shortest, rect.y, rect.h);
            if wider.is_none() && taller.is_none() {
                return;
            }
            let (x, w) = wider.unwrap_or((rect.x, rect.w));
            let (y, h) = taller.unwrap_or((rect.y, rect.h));
            state.tile_tree_rect = clamp_geometry(FractionalRect::new(x, y, w, h));
        });
    }

    /// Floats a pane where it is. The others keep their size, and the last one floats too.
    pub fn untile_window(&self, id: &str) {
        self.set(|state| {
            let Some(tree) = state
                .tile_tree
                .clone()
                .filter(|tree| tree_contains_window(tree, id))
            else {
                return;
            };
            let layout = fractional_layout(&tree, state.tile_tree_rect);
            let float = |state: &mut WindowStoreState, id: &str| {
                if let Some(rect) = layout.rects.get(id) {
                    let geometry = clamp_geometry(as_fractions(*rect));
                    state.change_window(id, |window| float_at(window, geometry));
                }
            };
            float(state, id);
            let pruned = remove_window_from_tree(Some(&tree), id);
            let survivors = collect_window_ids(pruned.as_ref());
            if survivors.len() <= 1 {
                if let Some(last) = survivors.first() {
                    float(state, last);
                }
                state.clear_tiles();
                return;
            }
            let rects = rects_of(&layout, &survivors);
            let mut footprint = bounds_of(&rects);
            // A plain row or column closes the gap, and keeps the size of each pane.
            if let Some(TileNode::Split(split)) = pruned.as_deref()
                && split
                    .children
                    .iter()
                    .all(|child| matches!(&**child, TileNode::Leaf(_)))
            {
                match split.direction {
                    SplitDirection::Horizontal => {
                        footprint.w = tree_ops::sum(rects.iter().map(|rect| rect.width));
                    }
                    SplitDirection::Vertical => {
                        footprint.h = tree_ops::sum(rects.iter().map(|rect| rect.height));
                    }
                }
            }
            state.tile_tree = pruned;
            state.tile_tree_rect = clamp_geometry(footprint);
        });
    }

    /// Puts the windows in the grid for their number. One alone fills the overlay, and so does each past the
    /// fourth.
    pub fn arrange_tiles<Id: AsRef<str>>(&self, window_ids: &[Id]) {
        self.set(|state| {
            let ids: Vec<&str> = window_ids
                .iter()
                .map(AsRef::as_ref)
                .filter(|id| state.window(id).is_some_and(|window| !window.is_dormant()))
                .collect();
            let fill = |window: &mut ManagedWindow| float_at(window, FractionalRect::FULL);
            match ids.as_slice() {
                [] => {
                    // `expandedWindowId` counts as none when it is empty.
                    let is_expanded = state
                        .expanded_window_id
                        .as_ref()
                        .is_some_and(|id| !id.is_empty());
                    if state.tile_tree.is_some() || is_expanded {
                        state.clear_tiles();
                        state.expanded_window_id = None;
                    }
                }
                [only] => {
                    state.change_window(only, fill);
                    state.clear_tiles();
                    state.expanded_window_id = None;
                }
                ids => {
                    let Some(tree) =
                        host_arrangement_tree(ids, &mut |kind| self.next_tile_id(kind))
                    else {
                        return;
                    };
                    state.windows.change(|windows| {
                        mark_tiled_as(windows, &tree);
                        for id in ids.iter().skip(4) {
                            change_in(windows, id, fill);
                        }
                    });
                    state.tile_tree = Some(tree);
                    state.tile_tree_rect = FractionalRect::FULL;
                    if !state
                        .expanded_window_id
                        .as_deref()
                        .is_some_and(|id| ids.contains(&id))
                    {
                        state.expanded_window_id = None;
                    }
                }
            }
        });
    }

    /// Shows one window over the others of the grid, or the grid again.
    pub fn set_expanded_window(&self, id: Option<&str>) {
        if id.is_some_and(|id| self.get().window(id).is_none()) {
            return;
        }
        self.set(|state| state.expanded_window_id = id.map(str::to_owned));
        if let Some(id) = id {
            self.focus_window(id);
        }
    }

    /// Two panes change places.
    pub fn swap_windows(&self, first_id: &str, second_id: &str) {
        self.set(|state| {
            let leaf_of = |id: &str| state.window(id).and_then(|window| window.leaf_id.clone());
            let (Some(tree), Some(first_leaf), Some(second_leaf)) =
                (&state.tile_tree, leaf_of(first_id), leaf_of(second_id))
            else {
                return;
            };
            let swapped = swap_windows_in_tree(tree, first_id, second_id);
            if swapped == *tree {
                return;
            }
            state.tile_tree = Some(swapped);
            state.change_window(first_id, |window| window.leaf_id = Some(second_leaf));
            state.change_window(second_id, |window| window.leaf_id = Some(first_leaf));
        });
    }

    pub fn toggle_maximize_window(&self, id: &str) {
        match self.get().window(id).map(|window| window.state) {
            None => {}
            Some(WindowState::Maximized) => self.restore_window(id),
            Some(_) => self.maximize_window(id),
        }
    }

    /// Brings a maximized window back to its pane, or to where it was.
    pub fn restore_window(&self, id: &str) {
        self.set(|state| {
            let Some(window) = state.window(id) else {
                return;
            };
            if window.state != WindowState::Maximized {
                return;
            }
            let has_leaf = window.leaf_id.as_ref().is_some_and(|leaf| !leaf.is_empty());
            let is_pane = has_leaf
                && state
                    .tile_tree
                    .as_ref()
                    .is_some_and(|tree| tree_contains_window(tree, id));
            state.change_window(id, |window| {
                if is_pane {
                    window.state = WindowState::Tiled;
                    window.restore_geometry = None;
                } else {
                    float_at(window, window.restore_geometry.unwrap_or(window.geometry));
                }
            });
        });
    }

    /// The layout to save. A window nobody sees is not in it.
    #[must_use]
    pub fn serialize_workspace(&self) -> SerializedWorkspace {
        let current = self.get();
        let windows: Vec<&ManagedWindow> = current.live_windows().map(|window| &**window).collect();
        serialize_workspace(
            &windows,
            current.tile_tree.as_ref(),
            current.tile_tree_rect,
            current.focused_window_id.as_deref(),
        )
    }

    /// Keeps the windows with these anchors for a project that is about to go, and lets go of its others.
    pub fn retain_windows(&self, project_id: &str, anchors: &[String]) {
        self.set(|state| {
            let is_named = |window: &ManagedWindow| anchors.contains(&window.anchor);
            let tiled: Vec<String> = state
                .windows
                .values()
                .filter(|window| is_named(window) && window.state == WindowState::Tiled)
                .map(|window| window.id.clone())
                .collect();
            for id in &tiled {
                state.evict(id);
            }
            state.windows.change(|windows| {
                for window in windows.values_mut() {
                    let retain = is_named(window);
                    let is_retained = window.retained_project_id.as_deref() == Some(project_id);
                    if retain != is_retained {
                        window.change(|window| {
                            window.retained_project_id = retain.then(|| project_id.to_owned());
                        });
                    }
                }
            });
            let focused = state
                .focused_window_id
                .as_deref()
                .and_then(|id| state.window(id));
            if focused.is_some_and(|window| window.retained_project_id.is_some()) {
                state.focused_window_id = None;
            }
        });
    }

    /// Shows a saved layout. A window that was kept takes the place saved for it, and one that is parked stays
    /// parked: its saved copy is dropped.
    ///
    /// The original forgets `expandedWindowId` only when no window is kept or parked. It also starts counting
    /// again from the number of windows, so a kept one can lie above that count.
    pub fn apply_workspace(
        &self,
        workspace: &SerializedWorkspace,
        resolve_session_id: &dyn Fn(&str, WindowContentKind) -> Option<String>,
        is_known_anchor: &dyn Fn(&str, WindowContentKind) -> bool,
    ) {
        let restored = deserialize_workspace(
            workspace,
            RestoreContext {
                kind: self.0.options.kind,
                resolve_session_id,
                is_known_anchor,
                make_window_id: &mut || self.next_window_id(),
                make_tile_id: &mut |kind| self.next_tile_id(kind),
            },
        );
        let Some(mut restored) = restored else {
            return;
        };
        self.set(|state| {
            let dormant: Vec<Shared<ManagedWindow>> = state
                .windows
                .values()
                .filter(|window| window.is_dormant())
                .cloned()
                .collect();
            if dormant.is_empty() {
                state.expanded_window_id = None;
            }
            let (parked, kept): (Vec<_>, Vec<_>) = dormant.iter().partition(|window| window.parked);
            let is_same = |window: &ManagedWindow, other: &ManagedWindow| {
                window.kind == other.kind && window.anchor == other.anchor
            };

            let copies_of_parked: HashSet<String> = restored
                .windows
                .values()
                .filter(|window| parked.iter().any(|parked| is_same(parked, window)))
                .map(|window| window.id.clone())
                .collect();
            let ids: Vec<String> = restored.windows.keys().cloned().collect();
            for id in ids.iter().filter(|id| copies_of_parked.contains(*id)) {
                let (tree, rect) = (&mut restored.tile_tree, &mut restored.tile_tree_rect);
                evict_window_from_tiling(&mut restored.windows, tree, rect, id);
                restored.windows.shift_remove(id);
            }

            // By the id of the saved copy, the id of the window that takes its place.
            let mut adopted: HashMap<String, String> = HashMap::new();
            let mut windows = WindowMap::new();
            for (id, window) in &restored.windows {
                // Of two with the same anchor, the last one counts.
                let Some(kept) = kept.iter().rev().find(|kept| is_same(kept, window)) else {
                    windows.insert(id.clone(), window.clone());
                    continue;
                };
                adopted.insert(id.clone(), kept.id.clone());
                let back = kept.with(|kept| {
                    kept.retained_project_id = None;
                    kept.geometry = window.geometry;
                    kept.state = window.state;
                    kept.restore_geometry = window.restore_geometry;
                    kept.leaf_id.clone_from(&window.leaf_id);
                    kept.session_id.clone_from(&window.session_id);
                    kept.session_status = window.session_status;
                    kept.title.clone_from(&window.title);
                    kept.skip_enter_animation = true;
                });
                windows.insert(kept.id.clone(), back);
            }
            let is_adopted = |window: &ManagedWindow| adopted.values().any(|id| *id == window.id);
            for window in dormant.iter().filter(|window| !is_adopted(window)) {
                windows.insert(window.id.clone(), window.clone());
            }

            let new_id = |id: String| adopted.get(&id).cloned().unwrap_or(id);
            let is_there = |id: &String| !copies_of_parked.contains(id);
            let mut order: Vec<String> = restored
                .order
                .into_iter()
                .filter(is_there)
                .map(new_id)
                .collect();
            order.extend(
                kept.iter()
                    .filter(|window| !is_adopted(window))
                    .map(|window| window.id.clone()),
            );
            state.z_counter = i32::try_from(windows.len()).unwrap_or(i32::MAX);
            state.windows = Shared::new(windows);
            state.order = Shared::new(order);
            state.focused_window_id = restored.focused_window_id.filter(is_there).map(new_id);
            state.tile_tree = restored
                .tile_tree
                .map(|tree| remap_window_ids(&tree, &adopted));
            state.tile_tree_rect = restored.tile_tree_rect;
        });
    }
}

/// The start and the extent of the tiles along one axis once their smallest pane has its least size.
fn grow(least_px: f64, smallest_px: f64, start: f64, extent: f64) -> Option<(f64, f64)> {
    if smallest_px <= 0.0 || smallest_px >= least_px {
        return None;
    }
    let target = min(1.0, extent * (least_px / smallest_px));
    if target <= extent {
        return None;
    }
    let center = start + extent / 2.0;
    Some((min(max(0.0, center - target / 2.0), 1.0 - target), target))
}

fn mark_pair(state: &mut WindowStoreState, ids: [&str; 2], leaf_ids: [String; 2]) {
    for (id, leaf_id) in ids.into_iter().zip(leaf_ids) {
        state.change_window(id, |window| mark_window_tiled(window, leaf_id));
    }
}

/// Gives each window of a new grid its leaf, with no way back to where it was.
fn mark_tiled_as(windows: &mut WindowMap, node: &TileTree) {
    match &**node {
        TileNode::Split(split) => split
            .children
            .iter()
            .for_each(|child| mark_tiled_as(windows, child)),
        TileNode::Leaf(leaf) => change_in(windows, &leaf.window_id, |window| {
            window.state = WindowState::Tiled;
            window.leaf_id = Some(leaf.id.clone());
            window.restore_geometry = None;
        }),
    }
}

/// The five layers of the app.
#[derive(Clone)]
pub struct WindowManagers {
    /// The tasks opened from the board (`useWindowStore`).
    pub board: WindowManager,
    /// The terminals of the Command Terminal.
    pub command: WindowManager,
    /// The tasks opened from the Agent Monitor, or the task of a task's own window.
    pub monitor: WindowManager,
    /// The conversations opened from the Knowledge Graph.
    pub knowledge_graph: WindowManager,
    /// The tasks opened from the Workflows page.
    pub workflows: WindowManager,
    /// The layers that are on the page.
    pub mounts: LayerMounts,
    /// How each window closes.
    pub closers: WindowClosers,
    /// The tasks of windows kept for another project.
    pub retained_tasks: RetainedTasks,
    /// Who waits for the windows of a project to be back.
    pub restores: WorkspaceRestores,
}

impl PartialEq for WindowManagers {
    /// Whether they are the same layers. What is noted about them goes with them.
    fn eq(&self, other: &Self) -> bool {
        self.all() == other.all()
    }
}

impl Default for WindowManagers {
    fn default() -> Self {
        let layer = |id_prefix, kind, anchor_to_task_id| {
            WindowManager::new(WindowManagerOptions {
                id_prefix,
                kind,
                anchor_to_task_id,
            })
        };
        let by_project: Option<fn(&str) -> &str> = Some(monitor_anchor_to_task_id);
        Self {
            board: layer("board", WindowContentKind::TaskDetail, None),
            command: layer("cmd", WindowContentKind::CommandTerminal, None),
            monitor: layer("mon", WindowContentKind::TaskDetail, by_project),
            knowledge_graph: layer("mem", WindowContentKind::Conversation, None),
            workflows: layer("wf", WindowContentKind::TaskDetail, by_project),
            mounts: LayerMounts::default(),
            closers: WindowClosers::default(),
            retained_tasks: RetainedTasks::default(),
            restores: WorkspaceRestores::default(),
        }
    }
}

impl WindowManagers {
    /// `allWindowManagers`
    #[must_use]
    pub fn all(&self) -> [&WindowManager; 5] {
        [
            &self.board,
            &self.command,
            &self.monitor,
            &self.knowledge_graph,
            &self.workflows,
        ]
    }
}

/// A live update leaves only a global signal as it was, so the layers and their windows are in one.
static WINDOW_MANAGERS: GlobalSignal<WindowManagers> = Signal::global(WindowManagers::default);

/// The layers of this page. They are the same ones for as long as it is there, so a component keeps them.
///
/// Call it where the screens run.
#[must_use]
pub fn window_managers() -> WindowManagers {
    WINDOW_MANAGERS.peek().clone()
}
