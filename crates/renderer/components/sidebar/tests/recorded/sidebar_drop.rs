//! Where a dragged project lands, and the whole drag.

use std::cell::RefCell;

use indexmap::IndexMap;
use kangentic_shared_types::{Project, ProjectGroup};
use kangentic_ui_kit::drag::collision::Target;
use kangentic_ui_kit::drag::{CollisionInput, Rect};
use kangentic_ui_sidebar::sidebar::project_sidebar::sidebar_drop::{
    DropSide, OpenSlotAnchor, SidebarContainers, SidebarDropTarget, VerticalSpan,
    current_open_slot, is_cross_container_target, is_in_header_hold, open_slot_for,
    resolve_sidebar_drop, sidebar_containers, sidebar_drop_writes, to_static_y,
};
use kangentic_ui_sidebar::sidebar::project_sidebar::sidebar_project_order::{
    MoveStep, group_sidebar_projects, move_project_by_step, sibling_projects, sidebar_visual_order,
};
use kangentic_ui_sidebar::sidebar::project_sidebar::use_sidebar_drag_drop::{
    DragSpot, SidebarDrag, SidebarGrouping,
};
use kangentic_ui_stores_board::Shared;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::load;

#[derive(Deserialize)]
struct List {
    projects: Vec<(String, Option<String>, f64)>,
    groups: Vec<(String, f64)>,
    /// The ids of the collapsed groups.
    #[serde(default)]
    folded: Vec<String>,
}

fn grouped(list: &List) -> (SidebarGrouping, SidebarContainers) {
    let project = |(id, group_id, position): &(String, Option<String>, f64)| {
        let project = json!({
            "id": id, "name": id, "path": format!("/mock/{id}"), "github_url": null, "default_agent": "claude",
            "default_model": null, "default_effort": null, "group_id": group_id, "position": position,
            "last_opened": "2026-12-07T00:00:00.000Z", "created_at": "2026-12-07T00:00:00.000Z",
        });
        Shared::new(serde_json::from_value::<Project>(project).unwrap())
    };
    let group = |(id, position): &(String, f64)| {
        let is_collapsed = list.folded.contains(id);
        let group =
            json!({ "id": id, "name": id, "position": position, "is_collapsed": is_collapsed });
        Shared::new(serde_json::from_value::<ProjectGroup>(group).unwrap())
    };
    let projects: Vec<_> = list.projects.iter().map(project).collect();
    let groups: Vec<_> = list.groups.iter().map(group).collect();
    let grouping = group_sidebar_projects(&projects, &groups);
    let containers = sidebar_containers(&grouping);
    (grouping, containers)
}

/// The list most recordings use, which is the first one of `newer/sidebar-lists`.
fn usual() -> (SidebarGrouping, SidebarContainers) {
    grouped(&load("newer/sidebar-lists")[0].argument(0))
}

fn ids(projects: &[Shared<Project>]) -> Vec<&str> {
    projects.iter().map(|project| project.id.as_str()).collect()
}

#[test]
fn projects_stand_in_their_groups() {
    for case in load("newer/sidebar-lists") {
        let (grouping, containers) = grouped(&case.argument(0));
        let mut container_of: Vec<_> = containers.container_by_project_id.iter().collect();
        container_of.sort();
        let groups: Vec<&str> = grouping
            .sorted_groups
            .iter()
            .map(|group| group.id.as_str())
            .collect();
        let in_groups: Vec<_> = grouping
            .grouped_projects
            .iter()
            .map(|(id, projects)| (id, ids(projects)))
            .collect();
        case.assert_returns(&json!({
            "sortedGroups": groups,
            "ungrouped": ids(&grouping.ungrouped_projects),
            "grouped": in_groups,
            "order": ids(&sidebar_visual_order(&grouping)),
            "containers": containers.ids_by_container.iter().collect::<Vec<_>>(),
            "containerOf": container_of,
        }));
    }
}

#[test]
fn a_menu_moves_a_project_one_step_among_its_siblings() {
    for case in load("newer/sidebar-moves") {
        let (grouping, _) = grouped(&case.argument(0));
        let id: String = case.argument(1);
        case.assert_returns(&json!({
            "siblings": ids(sibling_projects(&grouping, &id)),
            "up": move_project_by_step(&grouping, &id, MoveStep::Up),
            "down": move_project_by_step(&grouping, &id, MoveStep::Down),
        }));
    }
}

#[test]
fn a_drop_goes_where_the_original_puts_it() {
    let (_, containers) = usual();
    for case in load("sidebar-drop-target") {
        let (active_id, over_id): (String, String) = (case.argument(0), case.argument(1));
        let target = resolve_sidebar_drop(
            &active_id,
            &over_id,
            case.argument(2),
            case.argument(3),
            &containers,
        );
        let opens_slot = is_cross_container_target(target.as_ref(), &active_id, &containers);
        case.assert_returns(&json!({ "target": target, "opensSlot": opens_slot }));
    }
}

#[test]
fn a_drop_saves_what_it_changed() {
    let (grouping, containers) = usual();
    for case in load("newer/sidebar-drop-writes") {
        let (active_id, target): (String, SidebarDropTarget) = (case.argument(0), case.argument(1));
        case.assert_returns(&sidebar_drop_writes(
            &grouping,
            &containers,
            &active_id,
            &target,
        ));
    }
}

#[test]
fn the_empty_row_follows_its_neighbor() {
    let point = |y: Option<f64>| y.map_or(json!("in-slot"), |y| json!(y));
    for case in load("sidebar-open-slot") {
        let side: DropSide = case.argument(0);
        let now: Option<VerticalSpan> = case.argument(1);
        let points: Vec<f64> = case.argument(2);
        let anchor = OpenSlotAnchor {
            anchor_id: "a2".to_owned(),
            side,
            height_px: 30.0,
            anchor_rect: VerticalSpan {
                top: 80.0,
                height: 40.0,
            },
        };
        let slot = current_open_slot(Some(&anchor), |id| now.filter(|_| id == "a2"));
        let points: Vec<Value> = points
            .iter()
            .map(|y| point(to_static_y(*y, slot)))
            .collect();
        case.assert_returns(&json!({
            "slot": slot,
            "opened": open_slot_for(side, anchor.anchor_rect, 30.0),
            "points": points,
            "closed": point(to_static_y(0.0, current_open_slot(None, |_| None))),
        }));
    }
}

#[test]
fn a_header_keeps_the_drop_where_the_empty_row_was() {
    let header = VerticalSpan {
        top: 120.0,
        height: 40.0,
    };
    for case in load("sidebar-header-hold") {
        let held: Vec<bool> = case
            .argument::<Vec<f64>>(0)
            .into_iter()
            .map(|y| is_in_header_hold(y, header, 40.0))
            .collect();
        case.assert_returns(&held);
    }
}

fn rect(top: f64) -> Rect {
    Rect {
        left: 0.0,
        top,
        width: 200.0,
        height: 40.0,
    }
}

type Moved = (
    String,
    String,
    Option<f64>,
    Option<f64>,
    Option<String>,
    f64,
);

/// Plays one step, and gives what the original wrote down in it.
fn play(
    drag: &mut SidebarDrag,
    step: &Value,
    lists: &(SidebarGrouping, SidebarContainers),
) -> Vec<Value> {
    let (grouping, containers) = lists;
    let mut lines = Vec::new();
    match step[0].as_str().unwrap() {
        "start" => drag.start(step[1].as_str().unwrap()),
        "cancel" => drag.cancel(),
        "collide" => {
            let tops: IndexMap<String, f64> = serde_json::from_value(step[2].clone()).unwrap();
            let target = |(id, top): (String, f64)| Target {
                id: id.into(),
                rect: rect(top),
            };
            let input = CollisionInput {
                active: "".into(),
                dragged: rect(step[1].as_f64().unwrap()),
                targets: tops.into_iter().map(target).collect(),
                pointer: None,
            };
            let found = drag.collide(&input, containers);
            let found: Vec<&str> = found.iter().map(|collision| &*collision.id).collect();
            lines.push(json!(["found", found]));
        }
        name => {
            let (_, active_id, picked_up, now, over, over_top): Moved =
                serde_json::from_value(step.clone()).unwrap();
            let spot = DragSpot {
                active_id,
                picked_up: picked_up.map(|top| rect(top).into()),
                now: now.map(|top| rect(top).into()),
                over: over.map(|id| (id, rect(over_top).into())),
            };
            if name == "move" {
                drag.move_to(&spot, containers);
            } else if let Some(writes) = drag.end(&spot, grouping, containers) {
                let saved = RefCell::new(Vec::new());
                writes.save(
                    &spot.active_id,
                    |id, group_id| saved.borrow_mut().push(json!(["group", id, group_id])),
                    |order| saved.borrow_mut().push(json!(["order", order])),
                );
                lines.append(&mut saved.into_inner());
            }
        }
    }
    lines.push(json!(["shows", drag.active_id(), drag.preview()]));
    lines
}

#[test]
fn a_drag_shows_and_saves_the_same_at_every_step() {
    // These save an order, and the projects in no group stand first in it since 0.74.0.
    let with_old_order = [0, 1, 3, 4, 9, 10, 11, 12, 13];
    for (index, case) in load("sidebar-drag").iter().enumerate() {
        if with_old_order.contains(&index) {
            continue;
        }
        let lists = grouped(&case.argument(0));
        let mut drag = SidebarDrag::default();
        let steps: Vec<Value> = case.argument(1);
        let played: Vec<_> = steps
            .iter()
            .map(|step| play(&mut drag, step, &lists))
            .collect();
        case.assert_returns(&played);
    }
}
