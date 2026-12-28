//! A layer's windows as `config.json` keeps them, and back.

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_shared_types::{
    Number, OrUnknown, SerializedTileNode, SerializedWorkspace, SerializedWorkspaceTileTreeRect,
    SerializedWorkspaceWindow, SerializedWorkspaceWindowGeometry,
    SerializedWorkspaceWindowRestoreGeometry, WORKSPACE_SCHEMA_VERSION,
};
use kangentic_ui_stores_board::Shared;

use crate::store::geometry::clamp_to_overlay;
use crate::store::types::{
    FractionalRect, ManagedWindow, SplitDirection, TileNode, TileTree, WindowContentKind,
    WindowMap, WindowSessionStatus, WindowState,
};
use crate::tiling::host_arrangement::{NextTileId, TileIdKind};

const MIN_WINDOW_FRACTION: f64 = 0.05;

macro_rules! saved_rect {
    ($($saved:ident),+) => {
        $(impl From<FractionalRect> for $saved {
            fn from(rect: FractionalRect) -> Self {
                Self {
                    x: Number::new(rect.x),
                    y: Number::new(rect.y),
                    w: Number::new(rect.w),
                    h: Number::new(rect.h),
                }
            }
        }

        impl From<$saved> for FractionalRect {
            fn from(saved: $saved) -> Self {
                Self::new(saved.x.get(), saved.y.get(), saved.w.get(), saved.h.get())
            }
        })+
    };
}
saved_rect!(
    SerializedWorkspaceWindowGeometry,
    SerializedWorkspaceWindowRestoreGeometry,
    SerializedWorkspaceTileTreeRect
);

fn sanitize_rect(rect: impl Into<FractionalRect>) -> Option<FractionalRect> {
    let rect = rect.into();
    let is_finite = [rect.x, rect.y, rect.w, rect.h]
        .into_iter()
        .all(f64::is_finite);
    is_finite.then(|| clamp_to_overlay(rect, MIN_WINDOW_FRACTION))
}

/// The layout to save. Every place is by its anchor, because the id of a window does not outlive the page.
#[must_use]
pub fn serialize_workspace(
    windows: &[&ManagedWindow],
    tile_tree: Option<&TileTree>,
    tile_tree_rect: FractionalRect,
    focused_window_id: Option<&str>,
) -> SerializedWorkspace {
    let by_id: HashMap<&str, &ManagedWindow> = windows
        .iter()
        .map(|window| (window.id.as_str(), *window))
        .collect();
    SerializedWorkspace {
        version: WORKSPACE_SCHEMA_VERSION,
        windows: windows
            .iter()
            .map(|window| SerializedWorkspaceWindow {
                task_id: window.anchor.clone(),
                kind: Some(OrUnknown::Known(window.kind)),
                title: window.title.clone(),
                geometry: window.geometry.into(),
                restore_geometry: window.restore_geometry.map(Into::into),
                state: OrUnknown::Known(window.state),
            })
            .collect(),
        tile_tree: tile_tree.map(|tree| serialize_node(tree, &by_id)),
        tile_tree_rect: tile_tree_rect.into(),
        focused_task_id: focused_window_id
            .and_then(|id| by_id.get(id))
            .map(|window| window.anchor.clone()),
    }
}

fn serialize_node(node: &TileTree, by_id: &HashMap<&str, &ManagedWindow>) -> SerializedTileNode {
    match &**node {
        TileNode::Leaf(leaf) => SerializedTileNode::Leaf {
            task_id: by_id
                .get(leaf.window_id.as_str())
                .map_or_else(|| leaf.window_id.clone(), |window| window.anchor.clone()),
        },
        TileNode::Split(split) => SerializedTileNode::Split {
            direction: OrUnknown::Known(split.direction),
            children: split
                .children
                .iter()
                .map(|child| serialize_node(child, by_id))
                .collect(),
            sizes: split.sizes.iter().copied().map(Number::new).collect(),
        },
    }
}

/// What a layer knows that the saved layout does not.
pub struct RestoreContext<'a> {
    /// For a window saved before each had a kind of its own.
    pub kind: WindowContentKind,
    pub resolve_session_id: &'a dyn Fn(&str, WindowContentKind) -> Option<String>,
    pub is_known_anchor: &'a dyn Fn(&str, WindowContentKind) -> bool,
    pub make_window_id: &'a mut dyn FnMut() -> String,
    pub make_tile_id: NextTileId<'a>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoredWorkspace {
    pub windows: WindowMap,
    pub order: Vec<String>,
    pub tile_tree: Option<TileTree>,
    pub tile_tree_rect: FractionalRect,
    pub focused_window_id: Option<String>,
}

/// The windows of a saved layout whose anchors are still known. `None` when there is none, or when the layout
/// is of another version.
#[must_use]
pub fn deserialize_workspace(
    saved: &SerializedWorkspace,
    context: RestoreContext<'_>,
) -> Option<RestoredWorkspace> {
    if saved.version != WORKSPACE_SCHEMA_VERSION {
        return None;
    }
    let mut windows = WindowMap::new();
    let mut id_by_task = HashMap::new();
    for window in &saved.windows {
        let kind = window
            .kind
            .as_ref()
            .and_then(OrUnknown::known)
            .unwrap_or(context.kind);
        if !(context.is_known_anchor)(&window.task_id, kind) {
            continue;
        }
        let (Some(geometry), Some(state)) = (sanitize_rect(window.geometry), window.state.known())
        else {
            continue;
        };
        let id = (context.make_window_id)();
        id_by_task.insert(window.task_id.clone(), id.clone());
        let z_index = i32::try_from(windows.len() + 1).unwrap_or(i32::MAX);
        let restored = ManagedWindow {
            id: id.clone(),
            kind,
            anchor: window.task_id.clone(),
            session_id: (context.resolve_session_id)(&window.task_id, kind),
            geometry,
            state,
            z_index,
            leaf_id: None,
            session_status: WindowSessionStatus::Live,
            restore_geometry: window.restore_geometry.and_then(sanitize_rect),
            title: window.title.clone(),
            initial_edit: false,
            opened_done: false,
            skip_enter_animation: true,
            retained_project_id: None,
            parked: false,
            guest_pending_until: None,
            scroll_to_turn_uuid: None,
            conversation_tab: None,
            project_id: None,
        };
        windows.insert(id, Shared::new(restored));
    }
    if windows.is_empty() {
        return None;
    }
    let mut leaf_by_window = IndexMap::new();
    let tile_tree = saved.tile_tree.as_ref().and_then(|node| {
        rebuild_node(node, &id_by_task, context.make_tile_id, &mut leaf_by_window)
    });
    if tile_tree.is_some() {
        for (window_id, leaf_id) in leaf_by_window {
            if let Some(window) = windows.get_mut(&window_id) {
                window.change(|window| {
                    window.state = WindowState::Tiled;
                    window.leaf_id = Some(leaf_id);
                });
            }
        }
    }
    // One whose tree could not be built again floats where it was before.
    for window in windows.values_mut() {
        if window.state == WindowState::Tiled && window.leaf_id.is_none() {
            window.change(|window| {
                window.state = WindowState::Floating;
                window.geometry = window.restore_geometry.take().unwrap_or(window.geometry);
            });
        }
    }
    Some(RestoredWorkspace {
        order: windows.keys().cloned().collect(),
        windows,
        tile_tree,
        tile_tree_rect: sanitize_rect(saved.tile_tree_rect).unwrap_or(FractionalRect::FULL),
        focused_window_id: saved
            .focused_task_id
            .as_ref()
            .and_then(|task_id| id_by_task.get(task_id).cloned()),
    })
}

/// `None` when a window of the tree is gone, or when a node is none the app ever saved.
fn rebuild_node(
    node: &SerializedTileNode,
    id_by_task: &HashMap<String, String>,
    make_tile_id: NextTileId<'_>,
    leaf_by_window: &mut IndexMap<String, String>,
) -> Option<TileTree> {
    match node {
        SerializedTileNode::Leaf { task_id } => {
            let window_id = id_by_task.get(task_id)?;
            let leaf_id = make_tile_id(TileIdKind::Leaf);
            leaf_by_window.insert(window_id.clone(), leaf_id.clone());
            Some(TileNode::leaf(leaf_id, window_id.clone()))
        }
        SerializedTileNode::Split {
            direction,
            children,
            sizes,
        } => {
            let children = children
                .iter()
                .map(|child| rebuild_node(child, id_by_task, make_tile_id, leaf_by_window))
                .collect::<Option<Vec<_>>>()?;
            Some(TileNode::split(
                make_tile_id(TileIdKind::Split),
                // Whatever is not horizontal is laid out as vertical.
                direction.known().unwrap_or(SplitDirection::Vertical),
                children,
                sizes.iter().map(|size| size.get()).collect(),
            ))
        }
        SerializedTileNode::Unknown(_) => None,
    }
}
