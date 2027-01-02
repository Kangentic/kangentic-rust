//! A project or a group on its way through the sidebar.

use std::collections::HashMap;

use dioxus::prelude::*;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::{Collision, CollisionInput, DragEvent, DragId, Rect, Target};
use kangentic_ui_stores_board::{Rows, Shared};
use serde::Serialize;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use super::sidebar_drop::{
    DropSide, HeaderHold, OpenSlotAnchor, SidebarContainers, SidebarDropTarget, SidebarDropWrites,
    UNGROUPED_CONTAINER, UNGROUPED_SPOT_ID, VerticalSpan, current_open_slot, group_block_at,
    group_header_id, group_id_of_block, group_order_after_drop, is_cross_container_target,
    is_in_header_hold, resolve_sidebar_drop, sidebar_containers, sidebar_drop_writes, span_at,
    to_static_y,
};
use super::sidebar_project_order::{SidebarProjectGrouping, group_sidebar_projects};

pub type SidebarGrouping = SidebarProjectGrouping<Shared<Project>, Shared<ProjectGroup>>;

/// The empty row that shows where a project from another group would land.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarDropPreview {
    pub container: String,
    pub anchor_id: String,
    pub side: DropSide,
    pub project_id: String,
    pub height_px: f64,
}

/// The rows on the page, by project. A drag is where its own row is, and the block around that can be higher.
#[derive(Clone, Copy, PartialEq)]
pub struct RowElements(CopyValue<HashMap<String, ElementRef>>);

impl RowElements {
    pub fn add(mut self, project_id: &str, row: &ElementRef) {
        self.0.write().insert(project_id.to_owned(), row.clone());
    }

    /// Forgets the row, unless the project has another one meanwhile.
    pub fn remove(mut self, project_id: &str, row: &ElementRef) {
        let mut rows = self.0.write();
        if rows.get(project_id) == Some(row) {
            rows.remove(project_id);
        }
    }

    fn height_of(self, project_id: &str) -> Option<f64> {
        let row = self.0.peek().get(project_id)?.get()?;
        Some(f64::from(row.dyn_ref::<HtmlElement>()?.offset_height()))
    }
}

/// How high the row of what is dragged is: a project's own row, or a group's header. What lies under it in its block does
/// not count, because one row is what goes with the pointer. `height_of` knows the rows on the page.
fn dragged_row_height(
    active_id: &str,
    picked_up: f64,
    height_of: impl FnOnce(&str) -> Option<f64>,
    targets: &[Target],
) -> f64 {
    let height = match group_id_of_block(active_id) {
        Some(group_id) => {
            let header = group_header_id(group_id);
            let header = targets.iter().find(|target| *target.id == *header);
            header.map(|header| header.rect.height)
        }
        None => height_of(active_id),
    };
    height.unwrap_or(picked_up)
}

/// Where the held project is, as far as this file asks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DragSpot {
    pub active_id: String,
    pub row_height: f64,
    /// The top of it now.
    pub top: Option<f64>,
    pub over: Option<(String, VerticalSpan)>,
}

impl DragSpot {
    fn of(event: &DragEvent, rows: RowElements) -> Self {
        let (active, over) = (&event.active, event.over.as_ref());
        Self {
            active_id: active.id.to_string(),
            row_height: dragged_row_height(
                &active.id,
                active.picked_up.height,
                |id| rows.height_of(id),
                &[],
            ),
            top: Some(active.now.top),
            over: over.map(|over| (over.id.to_string(), over.rect.into())),
        }
    }
}

/// What a drop saves.
#[derive(Debug, Clone, PartialEq)]
pub enum SidebarSave {
    Project(SidebarDropWrites),
    /// Every group in its new order.
    Groups(Vec<String>),
}

/// One drag, from the press to the drop.
#[derive(Debug, Default)]
pub struct SidebarDrag {
    active_id: Option<String>,
    preview: Option<SidebarDropPreview>,
    drop_target: Option<SidebarDropTarget>,
    open_slot: Option<OpenSlotAnchor>,
    /// Where the targets were at the last [`Self::collide`].
    rects: HashMap<DragId, VerticalSpan>,
    header_hold: Option<HeaderHold>,
}

fn pinned(input: &CollisionInput, id: &str) -> Option<Vec<Collision>> {
    let target = input.targets.iter().find(|target| &*target.id == id)?;
    Some(vec![Collision {
        id: target.id.clone(),
        value: 0.0,
        rect: target.rect,
    }])
}

impl SidebarDrag {
    #[must_use]
    pub fn active_id(&self) -> Option<&str> {
        self.active_id.as_deref()
    }

    #[must_use]
    pub fn preview(&self) -> Option<&SidebarDropPreview> {
        self.preview.as_ref()
    }

    fn slot_now(&self) -> Option<VerticalSpan> {
        current_open_slot(self.open_slot.as_ref(), |id| self.rects.get(id).copied())
    }

    pub fn start(&mut self, active_id: &str) {
        *self = Self {
            active_id: Some(active_id.to_owned()),
            ..Self::default()
        };
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    /// Which target the held project or group is over, the nearest first. `row_height` is that of its own row.
    pub fn collide(
        &mut self,
        input: &CollisionInput,
        row_height: f64,
        containers: &SidebarContainers,
    ) -> Vec<Collision> {
        self.rects = input
            .targets
            .iter()
            .map(|target| (target.id.clone(), target.rect.into()))
            .collect();
        let center_y = input.dragged.top + row_height / 2.0;
        let spans = input
            .targets
            .iter()
            .map(|target| (&target.id, VerticalSpan::from(target.rect)));
        if group_id_of_block(&input.active).is_some() {
            let blocks = spans
                .filter(|(id, _)| group_id_of_block(id).is_some())
                .collect();
            let block = group_block_at(center_y, &input.active, blocks);
            return block.and_then(|id| pinned(input, id)).unwrap_or_default();
        }
        let mut row_center_y = center_y;
        let slot = self.slot_now();
        if let Some(anchor) = self.open_slot.as_ref().filter(|_| slot.is_some()) {
            match to_static_y(center_y, slot) {
                Some(static_y) => row_center_y = static_y,
                None => {
                    if let Some(found) = pinned(input, &anchor.anchor_id) {
                        return found;
                    }
                }
            }
        }
        if let Some(hold) = self.header_hold.as_ref().filter(|_| slot.is_none()) {
            let header = self.rects.get(hold.header_id.as_str());
            if header.is_some_and(|header| is_in_header_hold(center_y, *header, hold.extend_px))
                && let Some(found) = pinned(input, &hold.header_id)
            {
                return found;
            }
            self.header_hold = None;
        }
        // The upper half of the first header and all above it take the project out of its group.
        let spot = self.rects.get(UNGROUPED_SPOT_ID);
        if spot.is_some_and(|spot| row_center_y < spot.top + row_height / 2.0)
            && let Some(found) = pinned(input, UNGROUPED_SPOT_ID)
        {
            return found;
        }
        let own = self.active_id().and_then(|id| containers.of(id));
        // Over the header of its own group it stays with the row next to it.
        let own_header = own
            .filter(|container| *container != UNGROUPED_CONTAINER)
            .map(group_header_id);
        let can_take = |id: &str| {
            // A group's block lies under its header and its rows, and would take every drop on them.
            id != UNGROUPED_SPOT_ID
                && Some(id) != own_header.as_deref()
                && group_id_of_block(id).is_none()
        };
        let Some(hit) = span_at(row_center_y, spans.filter(|(id, _)| can_take(id))) else {
            return Vec::new();
        };
        let is_sibling = |id: &str| own.is_some() && containers.of(id) == own;
        if Some(&**hit) == self.active_id() || !is_sibling(hit) {
            return pinned(input, hit).unwrap_or_default();
        }
        // Among the rows of its own group the nearest middle counts, so that a row makes room once it is half passed.
        closest_center(&CollisionInput {
            dragged: Rect {
                top: row_center_y - row_height / 2.0,
                height: row_height,
                ..input.dragged
            },
            targets: input
                .targets
                .iter()
                .filter(|target| is_sibling(&target.id))
                .cloned()
                .collect(),
            ..input.clone()
        })
    }

    /// Works out where a drop would land, and opens or closes the empty row for it. A group opens none.
    pub fn move_to(
        &mut self,
        spot: &DragSpot,
        containers: &SidebarContainers,
    ) -> Option<SidebarDropTarget> {
        if group_id_of_block(&spot.active_id).is_some() {
            return None;
        }
        let mut target = None;
        if let Some((over_id, over_rect)) = &spot.over {
            let mut ghost_center_y = None;
            if let Some(top) = spot.top {
                let static_y = to_static_y(top + spot.row_height / 2.0, self.slot_now());
                if static_y.is_none() {
                    // On the empty row: the drop is still the one the row stands for.
                    return self.drop_target.clone();
                }
                ghost_center_y = static_y;
            }
            target = resolve_sidebar_drop(
                &spot.active_id,
                over_id,
                ghost_center_y,
                Some(*over_rect),
                containers,
            );
        }
        if target == self.drop_target {
            return target;
        }
        self.drop_target.clone_from(&target);
        let closing = self.open_slot.take();
        self.header_hold = target
            .as_ref()
            .filter(|target| target.anchor_id.is_none())
            .zip(closing)
            .map(|(target, closing)| HeaderHold {
                header_id: group_header_id(&target.container),
                extend_px: closing.height_px,
            });
        self.preview = None;
        let opens = is_cross_container_target(target.as_ref(), &spot.active_id, containers);
        if let Some(target) = target.as_ref().filter(|_| opens)
            && let Some(anchor_id) = &target.anchor_id
            && let Some((_, anchor_rect)) = spot.over
        {
            let height_px = spot.row_height;
            self.open_slot = Some(OpenSlotAnchor {
                anchor_id: anchor_id.clone(),
                side: target.side,
                height_px,
                anchor_rect,
            });
            self.preview = Some(SidebarDropPreview {
                container: target.container.clone(),
                anchor_id: anchor_id.clone(),
                side: target.side,
                project_id: spot.active_id.clone(),
                height_px,
            });
        }
        target
    }

    /// Ends the drag, and gives what it has to save.
    pub fn end(
        &mut self,
        spot: &DragSpot,
        grouping: &SidebarGrouping,
        containers: &SidebarContainers,
    ) -> Option<SidebarSave> {
        let target = self.move_to(spot, containers);
        self.cancel();
        if group_id_of_block(&spot.active_id).is_some() {
            // Every group, also the ones that a search hides.
            let groups = grouping.sorted_groups.iter();
            let ids: Vec<String> = groups.map(|group| group.id.clone()).collect();
            let (over_id, _) = spot.over.as_ref()?;
            return group_order_after_drop(&ids, &spot.active_id, over_id).map(SidebarSave::Groups);
        }
        sidebar_drop_writes(grouping, containers, &spot.active_id, &target?)
            .map(SidebarSave::Project)
    }
}

/// What the sidebar puts on its `DragArea`, and what it shows while something is held.
#[derive(Clone, PartialEq)]
pub struct SidebarDragDrop {
    pub grouping: Shared<SidebarGrouping>,
    pub active_id: Option<String>,
    pub drop_preview: Option<SidebarDropPreview>,
    pub collision: Callback<CollisionInput, Vec<Collision>>,
    pub on_start: Callback<DragEvent>,
    pub on_move: Callback<DragEvent>,
    pub on_end: Callback<DragEvent>,
    pub on_cancel: Callback<()>,
}

/// `reorder` takes every project in its new order, `set_group` a project and its new group, and `reorder_groups` every
/// group in its new order.
pub fn use_sidebar_drag_drop(
    projects: &Rows<Project>,
    groups: &Rows<ProjectGroup>,
    reorder: impl Fn(Vec<String>) + 'static,
    set_group: impl Fn(&str, Option<&str>) + 'static,
    reorder_groups: impl Fn(Vec<String>) + 'static,
) -> SidebarDragDrop {
    let lists = use_memo(use_reactive((projects, groups), |(projects, groups)| {
        let grouping = group_sidebar_projects(&projects, &groups);
        let containers = sidebar_containers(&grouping);
        (Shared::new(grouping), Shared::new(containers))
    }));
    let rows = use_context_provider(|| RowElements(CopyValue::new(HashMap::new())));
    // The drag itself draws nothing. What it shows is in the two signals, which are told only of a change.
    let mut drag = use_hook(|| CopyValue::new(SidebarDrag::default()));
    let mut active_id = use_signal(|| None::<String>);
    let mut drop_preview = use_signal(|| None::<SidebarDropPreview>);
    let mut show = move || {
        let (active, preview) = {
            let drag = drag.read();
            (drag.active_id.clone(), drag.preview.clone())
        };
        if *active_id.peek() != active {
            active_id.set(active);
        }
        if *drop_preview.peek() != preview {
            drop_preview.set(preview);
        }
    };
    let collision = use_callback(move |input: CollisionInput| {
        let picked_up = input.dragged.height;
        let own = |id: &str| rows.height_of(id);
        let height = dragged_row_height(&input.active, picked_up, own, &input.targets);
        drag.write().collide(&input, height, &lists.peek().1)
    });
    let on_start = use_callback(move |event: DragEvent| {
        drag.write().start(&event.active.id);
        show();
    });
    let on_move = use_callback(move |event: DragEvent| {
        drag.write()
            .move_to(&DragSpot::of(&event, rows), &lists.peek().1);
        show();
    });
    let on_end = use_callback(move |event: DragEvent| {
        let spot = DragSpot::of(&event, rows);
        let (grouping, containers) = lists.peek().clone();
        let save = drag.write().end(&spot, &grouping, &containers);
        show();
        match save {
            Some(SidebarSave::Project(writes)) => {
                writes.save(&spot.active_id, &set_group, &reorder);
            }
            Some(SidebarSave::Groups(order)) => reorder_groups(order),
            None => {}
        }
    });
    let on_cancel = use_callback(move |()| {
        drag.write().cancel();
        show();
    });
    SidebarDragDrop {
        grouping: lists.read().0.clone(),
        active_id: active_id(),
        drop_preview: drop_preview(),
        collision,
        on_start,
        on_move,
        on_end,
        on_cancel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_row_is_as_high_as_its_own_row_or_its_groups_header() {
        let target = |id: String, height: f64| Target {
            id: id.into(),
            rect: Rect {
                left: 0.0,
                top: 0.0,
                width: 200.0,
                height,
            },
        };
        let block = super::super::sidebar_drop::group_block_id("A");
        let targets = [
            target(block.clone(), 300.0),
            target(group_header_id("B"), 50.0),
            target(group_header_id("A"), 40.0),
        ];
        let height =
            |id: &str, own, targets: &[Target]| dragged_row_height(id, 300.0, |_| own, targets);
        assert_eq!(height(&block, None, &targets), 40.0);
        assert_eq!(height("a1", Some(36.0), &targets), 36.0);
        // Neither is on the page any more.
        assert_eq!(height(&block, None, &[]), 300.0);
        assert_eq!(height("a1", None, &targets), 300.0);
    }
}
