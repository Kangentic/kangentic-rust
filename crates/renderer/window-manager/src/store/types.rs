//! What a window is, and the tree that tiles them.

use indexmap::IndexMap;
use kangentic_shared_types::ConversationTabRequest;
pub use kangentic_shared_types::{
    SerializedTileNodeSplitDirection as SplitDirection,
    SerializedWorkspaceWindowKind as WindowContentKind,
    SerializedWorkspaceWindowState as WindowState,
};
use kangentic_ui_stores_board::Shared;
use serde::{Deserialize, Serialize};

/// A place in the overlay, each side a fraction of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct FractionalRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl FractionalRect {
    /// The whole overlay.
    pub const FULL: Self = Self::new(0.0, 0.0, 1.0, 1.0);

    #[must_use]
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowSessionStatus {
    Live,
    Suspended,
    Closed,
}

/// One window of a layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedWindow {
    pub id: String,
    pub kind: WindowContentKind,
    /// What the window shows, as its layer names it: a task, `project:task`, a terminal slot or a conversation.
    pub anchor: String,
    pub session_id: Option<String>,
    pub geometry: FractionalRect,
    pub state: WindowState,
    pub z_index: i32,
    /// Its leaf in the tile tree.
    pub leaf_id: Option<String>,
    pub session_status: WindowSessionStatus,
    /// Where it was before it was maximized, snapped or tiled.
    pub restore_geometry: Option<FractionalRect>,
    pub title: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub initial_edit: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub opened_done: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip_enter_animation: bool,
    /// The project whose Browser pane this window keeps alive while another project shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retained_project_id: Option<String>,
    /// Closed for the user, and still there because its Browser pane is.
    #[serde(default, skip_serializing_if = "is_false")]
    pub parked: bool,
    /// Until when a parked window waits for its page to appear, in milliseconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest_pending_until: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll_to_turn_uuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_tab: Option<ConversationTabRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde calls it with a reference"
)]
fn is_false(value: &bool) -> bool {
    !value
}

impl ManagedWindow {
    /// `isWindowDormant`: it is there, and nobody sees it.
    #[must_use]
    pub fn is_dormant(&self) -> bool {
        self.parked || self.retained_project_id.is_some()
    }
}

/// The windows of a layer by their id, in the order they were opened.
pub type WindowMap = IndexMap<String, Shared<ManagedWindow>>;

/// A node of the tile tree. An operation that changes nothing gives back the same node.
pub type TileTree = Shared<TileNode>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum TileNode {
    Leaf(TileLeaf),
    Split(TileSplit),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TileLeaf {
    pub id: String,
    pub window_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TileSplit {
    pub id: String,
    pub direction: SplitDirection,
    pub children: Vec<TileTree>,
    /// The share of each child.
    pub sizes: Vec<f64>,
}

impl TileNode {
    #[must_use]
    pub fn leaf(id: String, window_id: impl Into<String>) -> TileTree {
        Shared::new(Self::Leaf(TileLeaf {
            id,
            window_id: window_id.into(),
        }))
    }

    #[must_use]
    pub fn split(
        id: String,
        direction: SplitDirection,
        children: Vec<TileTree>,
        sizes: Vec<f64>,
    ) -> TileTree {
        Shared::new(Self::Split(TileSplit {
            id,
            direction,
            children,
            sizes,
        }))
    }
}

/// An edge of the overlay a window can be dragged to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapEdge {
    Left,
    Right,
    Bottom,
    Maximize,
}
