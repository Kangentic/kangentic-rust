//! A project on its way through the sidebar.

use std::collections::HashMap;

use dioxus::prelude::*;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::{Collision, CollisionInput, DragEvent, DragId, Point};
use kangentic_ui_stores_board::{Rows, Shared};
use serde::Serialize;

use super::sidebar_drop::{
    DropSide, HeaderHold, OpenSlotAnchor, SidebarContainers, SidebarDropTarget, SidebarDropWrites,
    UNGROUPED_CONTAINER, VerticalSpan, current_open_slot, group_header_id, is_cross_container_target,
    is_in_header_hold, resolve_sidebar_drop, sidebar_containers, sidebar_drop_writes, to_static_y,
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

/// Where the held project is, as far as this file asks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DragSpot {
    pub active_id: String,
    pub picked_up: Option<VerticalSpan>,
    pub now: Option<VerticalSpan>,
    pub over: Option<(String, VerticalSpan)>,
}

impl From<&DragEvent> for DragSpot {
    fn from(event: &DragEvent) -> Self {
        let over = event.over.as_ref();
        Self {
            active_id: event.active.id.to_string(),
            picked_up: Some(event.active.picked_up.into()),
            now: Some(event.active.now.into()),
            over: over.map(|over| (over.id.to_string(), over.rect.into())),
        }
    }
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

    /// Which target the held project is over, the nearest first.
    pub fn collide(&mut self, input: &CollisionInput, containers: &SidebarContainers) -> Vec<Collision> {
        self.rects = input
            .targets
            .iter()
            .map(|target| (target.id.clone(), target.rect.into()))
            .collect();
        let center_y = VerticalSpan::from(input.dragged).center();
        let mut dragged = input.dragged;
        let slot = self.slot_now();
        if let Some(anchor) = self.open_slot.as_ref().filter(|_| slot.is_some()) {
            match to_static_y(center_y, slot) {
                Some(static_y) => dragged = dragged.moved(Point::new(0.0, static_y - center_y)),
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
        let mut found = closest_center(&CollisionInput {
            dragged,
            ..input.clone()
        });
        // Over the header of its own group it stays with the row next to it, while there is one.
        let own = self.active_id().and_then(|id| containers.of(id));
        let own_header = own
            .filter(|container| *container != UNGROUPED_CONTAINER)
            .map(group_header_id);
        if let Some(own_header) = own_header
            && found.len() > 1
            && *found[0].id == *own_header
        {
            found.retain(|collision| *collision.id != *own_header);
        }
        found
    }

    /// Works out where a drop would land, and opens or closes the empty row for it.
    pub fn move_to(&mut self, spot: &DragSpot, containers: &SidebarContainers) -> Option<SidebarDropTarget> {
        let mut target = None;
        if let Some((over_id, over_rect)) = &spot.over {
            let mut ghost_center_y = None;
            if let Some(ghost) = spot.now {
                let static_y = to_static_y(ghost.center(), self.slot_now());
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
            let height_px = spot.picked_up.or(spot.now).map_or(0.0, |span| span.height);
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
    ) -> Option<SidebarDropWrites> {
        let target = self.move_to(spot, containers);
        self.cancel();
        sidebar_drop_writes(grouping, containers, &spot.active_id, &target?)
    }
}

/// What the sidebar puts on its `DragArea`, and what it shows while a project is held.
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

/// `reorder` takes every project in its new order, and `set_group` a project and its new group.
pub fn use_sidebar_drag_drop(
    projects: &Rows<Project>,
    groups: &Rows<ProjectGroup>,
    reorder: impl Fn(Vec<String>) + 'static,
    set_group: impl Fn(&str, Option<&str>) + 'static,
) -> SidebarDragDrop {
    let lists = use_memo(use_reactive((projects, groups), |(projects, groups)| {
        let grouping = group_sidebar_projects(&projects, &groups);
        let containers = sidebar_containers(&grouping);
        (Shared::new(grouping), Shared::new(containers))
    }));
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
    let collision = use_callback(move |input: CollisionInput| drag.write().collide(&input, &lists.peek().1));
    let on_start = use_callback(move |event: DragEvent| {
        drag.write().start(&event.active.id);
        show();
    });
    let on_move = use_callback(move |event: DragEvent| {
        drag.write().move_to(&DragSpot::from(&event), &lists.peek().1);
        show();
    });
    let on_end = use_callback(move |event: DragEvent| {
        let spot = DragSpot::from(&event);
        let (grouping, containers) = lists.peek().clone();
        let writes = drag.write().end(&spot, &grouping, &containers);
        show();
        let Some(writes) = writes else {
            return;
        };
        if let Some(change) = &writes.group_change {
            set_group(&spot.active_id, change.group_id.as_deref());
        }
        reorder(writes.order);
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
