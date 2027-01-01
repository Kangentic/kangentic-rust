//! Where a dragged project lands: for the empty row that shows the place, and for the drop itself.
//!
//! dnd-kit measures the rows once, when the drag starts. The empty row that opens between them later moves
//! everything below it on screen, but not in those measurements. A height on screen is therefore turned back to
//! where the rows were measured ([`to_static_y`]) before it is compared with one.

use std::collections::HashMap;
use std::ops::Deref;

use indexmap::IndexMap;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_kit::drag::Rect;
use kangentic_ui_kit::drag::sorting::array_move;
use serde::{Deserialize, Serialize};

use super::sidebar_project_order::{SidebarProjectGrouping, sidebar_visual_order};

/// The key of the rows that are in no group.
pub const UNGROUPED_CONTAINER: &str = "ungrouped";
/// What the drop target of a group's header starts with.
pub const GROUP_HEADER_PREFIX: &str = "group:";

#[must_use]
pub fn group_header_id(group_id: &str) -> String {
    format!("{GROUP_HEADER_PREFIX}{group_id}")
}

/// The place above the first group while no row without a group shows. As the anchor of a drop it stands for the top of
/// those rows.
pub const UNGROUPED_SPOT_ID: &str = "ungrouped-spot";

/// What the id of a whole group starts with, which a drag of the group moves. It is another one than its header's,
/// because a project can still be dropped on that.
const GROUP_BLOCK_PREFIX: &str = "group-block:";

#[must_use]
pub fn group_block_id(group_id: &str) -> String {
    format!("{GROUP_BLOCK_PREFIX}{group_id}")
}

/// The group that is dragged or dropped on, or `None` for the id of anything else.
#[must_use]
pub fn group_id_of_block(item_id: &str) -> Option<&str> {
    item_id.strip_prefix(GROUP_BLOCK_PREFIX)
}

/// The block whose place a dragged group takes: one further down for each other group whose middle its header has passed.
///
/// The nearest middle would be wrong. That of a tall open group is far below its header, so a small group above it
/// would give way as soon as the header is picked up.
#[must_use]
pub fn group_block_at<Id: AsRef<str>>(
    header_center_y: f64,
    active_id: &str,
    mut blocks: Vec<(Id, VerticalSpan)>,
) -> Option<Id> {
    blocks.sort_by(|(_, one), (_, other)| one.top.total_cmp(&other.top));
    let has_passed = |(id, span): &&(Id, VerticalSpan)| {
        id.as_ref() != active_id && span.center() < header_center_y
    };
    let passed = blocks.iter().filter(has_passed).count();
    blocks.into_iter().nth(passed).map(|(id, _)| id)
}

/// The groups in the order a drop leaves them, or `None` when it moves nothing.
#[must_use]
pub fn group_order_after_drop(
    group_ids: &[String],
    active_id: &str,
    over_id: &str,
) -> Option<Vec<String>> {
    let place = |block_id: &str| {
        let dropped = group_id_of_block(block_id)?;
        group_ids.iter().position(|id| id == dropped)
    };
    let (from, to) = (place(active_id)?, place(over_id)?);
    (from != to).then(|| array_move(group_ids, from, to))
}

/// The groups, and the rows with no group, as lists of project ids.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SidebarContainers {
    /// By group id, from the top of the sidebar to its end. [`UNGROUPED_CONTAINER`] is the first.
    pub ids_by_container: IndexMap<String, Vec<String>>,
    pub container_by_project_id: HashMap<String, String>,
}

impl SidebarContainers {
    #[must_use]
    pub fn of(&self, project_id: &str) -> Option<&str> {
        self.container_by_project_id
            .get(project_id)
            .map(String::as_str)
    }
}

#[must_use]
pub fn sidebar_containers<P, G>(grouping: &SidebarProjectGrouping<P, G>) -> SidebarContainers
where
    P: Deref<Target = Project>,
    G: Deref<Target = ProjectGroup>,
{
    let ids = |projects: &[P]| projects.iter().map(|project| project.id.clone()).collect();
    let mut containers = SidebarContainers::default();
    let mut add = |key: &str, project_ids: Vec<String>| {
        for project_id in &project_ids {
            containers
                .container_by_project_id
                .insert(project_id.clone(), key.to_owned());
        }
        containers
            .ids_by_container
            .insert(key.to_owned(), project_ids);
    };
    add(UNGROUPED_CONTAINER, ids(&grouping.ungrouped_projects));
    for group in &grouping.sorted_groups {
        let projects = grouping.grouped_projects.get(&group.id);
        add(
            &group.id,
            projects.map_or_else(Vec::new, |projects| ids(projects)),
        );
    }
    containers
}

/// The group behind a container, or `None` for the rows with no group.
#[must_use]
pub fn container_group_id(container: &str) -> Option<&str> {
    (container != UNGROUPED_CONTAINER).then_some(container)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DropSide {
    Before,
    After,
}

/// Where a drop would put the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarDropTarget {
    pub container: String,
    /// The row it goes beside, or [`UNGROUPED_SPOT_ID`]. `None` is the top of a group, for a drop on its header.
    pub anchor_id: Option<String>,
    pub side: DropSide,
}

/// Whether the target is a row of another group or the spot above the first one, which is where an empty row opens. Within its own group
/// the rows make room by themselves.
#[must_use]
pub fn is_cross_container_target(
    target: Option<&SidebarDropTarget>,
    active_id: &str,
    containers: &SidebarContainers,
) -> bool {
    target.is_some_and(|target| {
        target.anchor_id.is_some() && containers.of(active_id) != Some(target.container.as_str())
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VerticalSpan {
    pub top: f64,
    pub height: f64,
}

impl VerticalSpan {
    #[must_use]
    pub fn center(self) -> f64 {
        self.top + self.height / 2.0
    }
}

impl From<Rect> for VerticalSpan {
    fn from(rect: Rect) -> Self {
        Self {
            top: rect.top,
            height: rect.height,
        }
    }
}

/// What a project over `over_id` would do when it is dropped now. `ghost_center_y` is where the rows were
/// measured, not where it is on screen.
#[must_use]
pub fn resolve_sidebar_drop(
    active_id: &str,
    over_id: &str,
    ghost_center_y: Option<f64>,
    over_rect: Option<VerticalSpan>,
    containers: &SidebarContainers,
) -> Option<SidebarDropTarget> {
    if let Some(container) = over_id.strip_prefix(GROUP_HEADER_PREFIX) {
        let is_known = containers.ids_by_container.contains_key(container);
        return is_known.then(|| SidebarDropTarget {
            container: container.to_owned(),
            anchor_id: None,
            side: DropSide::Before,
        });
    }
    if over_id == UNGROUPED_SPOT_ID {
        return Some(SidebarDropTarget {
            container: UNGROUPED_CONTAINER.to_owned(),
            anchor_id: Some(over_id.to_owned()),
            side: DropSide::After,
        });
    }
    if over_id == active_id {
        return None;
    }
    let (over_container, active_container) = (containers.of(over_id)?, containers.of(active_id)?);
    let is_after = if over_container == active_container {
        // As dnd-kit moves the rows: after the row when it is dragged down, before it when dragged up.
        let order = containers.ids_by_container.get(over_container)?;
        let place = |id: &str| order.iter().position(|known| known == id);
        place(active_id) < place(over_id)
    } else {
        ghost_center_y
            .zip(over_rect)
            .is_some_and(|(center, over)| center > over.center())
    };
    Some(SidebarDropTarget {
        container: over_container.to_owned(),
        anchor_id: Some(over_id.to_owned()),
        side: if is_after {
            DropSide::After
        } else {
            DropSide::Before
        },
    })
}

/// What a point is in, or what has the nearest edge when it is between two.
///
/// The nearest middle would be wrong here too. A point just inside a tall row can be nearer the middle of the header above.
/// The empty row that opens there moves the point to that header, which closes it, and so on without end.
#[must_use]
pub fn span_at<Id>(
    center_y: f64,
    spans: impl IntoIterator<Item = (Id, VerticalSpan)>,
) -> Option<Id> {
    let mut nearest: Option<(Id, f64)> = None;
    for (id, span) in spans {
        let distance = if center_y < span.top {
            span.top - center_y
        } else {
            (center_y - (span.top + span.height)).max(0.0)
        };
        let is_nearer = nearest.as_ref().is_none_or(|(_, least)| distance < *least);
        // An edge that two of them share belongs to the lower one, as in [`to_static_y`].
        #[expect(clippy::float_cmp, reason = "the original compares them this way")]
        let is_on_top_edge = center_y == span.top;
        if is_nearer || is_on_top_edge {
            nearest = Some((id, distance));
        }
    }
    nearest.map(|(id, _)| id)
}

/// Where the empty row starts, beside the row it belongs to.
#[must_use]
pub fn open_slot_for(side: DropSide, anchor: VerticalSpan, height: f64) -> VerticalSpan {
    let top = match side {
        DropSide::After => anchor.top + anchor.height,
        DropSide::Before => anchor.top,
    };
    VerticalSpan { top, height }
}

/// The empty row that is open, and the row it opened beside.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenSlotAnchor {
    pub anchor_id: String,
    pub side: DropSide,
    pub height_px: f64,
    /// Where that row was when this opened.
    pub anchor_rect: VerticalSpan,
}

/// Where the empty row is now. `rect_now` gives a row's place after the list was scrolled.
#[must_use]
pub fn current_open_slot(
    anchor: Option<&OpenSlotAnchor>,
    rect_now: impl FnOnce(&str) -> Option<VerticalSpan>,
) -> Option<VerticalSpan> {
    let anchor = anchor?;
    let anchor_rect = rect_now(&anchor.anchor_id).unwrap_or(anchor.anchor_rect);
    Some(open_slot_for(anchor.side, anchor_rect, anchor.height_px))
}

/// Keeps a drop on a header after the empty row above it closed. That moved the header up, away from under the
/// pointer, and without this the row would open again at once.
#[derive(Debug, Clone, PartialEq)]
pub struct HeaderHold {
    pub header_id: String,
    pub extend_px: f64,
}

#[must_use]
pub fn is_in_header_hold(center_y: f64, header: VerticalSpan, extend_px: f64) -> bool {
    center_y >= header.top && center_y < header.top + header.height + extend_px
}

/// A height on screen, back to where the rows were measured. `None` is on the empty row itself.
#[must_use]
pub fn to_static_y(visual_y: f64, slot: Option<VerticalSpan>) -> Option<f64> {
    let Some(slot) = slot.filter(|slot| visual_y >= slot.top) else {
        return Some(visual_y);
    };
    (visual_y >= slot.top + slot.height).then_some(visual_y - slot.height)
}

/// Every project in its new order, or `None` for a target that is not in the sidebar.
#[must_use]
pub fn apply_sidebar_drop<P, G>(
    grouping: &SidebarProjectGrouping<P, G>,
    containers: &SidebarContainers,
    active_id: &str,
    target: &SidebarDropTarget,
) -> Option<Vec<String>>
where
    P: Deref<Target = Project> + Clone,
    G: Deref<Target = ProjectGroup>,
{
    let order = sidebar_visual_order(grouping);
    let mut remaining: Vec<String> = order
        .iter()
        .map(|project| project.id.clone())
        .filter(|project_id| project_id != active_id)
        .collect();
    let place = |id: &str| remaining.iter().position(|known| known == id);
    let row = target.anchor_id.as_deref();
    let insert_at = if let Some(anchor_id) = row.filter(|id| *id != UNGROUPED_SPOT_ID) {
        place(anchor_id)? + usize::from(target.side == DropSide::After)
    } else {
        let in_target = containers.ids_by_container.get(&target.container);
        let first = in_target.and_then(|ids| ids.iter().find(|id| *id != active_id));
        if let Some(first) = first {
            place(first)?
        } else {
            // An empty group: after every project above it.
            let container_place =
                |container: &str| containers.ids_by_container.get_index_of(container);
            let target_place = container_place(&target.container)?;
            let is_above = |project_id: &&String| {
                let place = containers.of(project_id).and_then(container_place);
                place.is_some_and(|place| place < target_place)
            };
            remaining.iter().filter(is_above).count()
        }
    };
    remaining.insert(insert_at, active_id.to_owned());
    Some(remaining)
}

/// What a drop has to save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarDropWrites {
    pub group_change: Option<GroupChange>,
    pub order: Vec<String>,
}

impl SidebarDropWrites {
    /// Saves the new group before the order.
    pub fn save(
        self,
        project_id: &str,
        set_group: impl FnOnce(&str, Option<&str>),
        reorder: impl FnOnce(Vec<String>),
    ) {
        if let Some(change) = &self.group_change {
            set_group(project_id, change.group_id.as_deref());
        }
        reorder(self.order);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupChange {
    /// `None` takes the project out of its group.
    pub group_id: Option<String>,
}

/// `None` when the drop changes neither the group nor the order.
#[must_use]
pub fn sidebar_drop_writes<P, G>(
    grouping: &SidebarProjectGrouping<P, G>,
    containers: &SidebarContainers,
    active_id: &str,
    target: &SidebarDropTarget,
) -> Option<SidebarDropWrites>
where
    P: Deref<Target = Project> + Clone,
    G: Deref<Target = ProjectGroup>,
{
    let order = apply_sidebar_drop(grouping, containers, active_id, target)?;
    let is_group_new = containers.of(active_id) != Some(target.container.as_str());
    let before = sidebar_visual_order(grouping);
    let is_order_new = order
        .iter()
        .enumerate()
        .any(|(index, id)| before.get(index).is_none_or(|project| project.id != *id));
    (is_group_new || is_order_new).then(|| SidebarDropWrites {
        group_change: is_group_new.then(|| GroupChange {
            group_id: container_group_id(&target.container).map(str::to_owned),
        }),
        order,
    })
}
