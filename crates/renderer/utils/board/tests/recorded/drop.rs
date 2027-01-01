//! Where a dragged card lands, and what the page shows before the drop.

use kangentic_shared_domain::sessions::{RunGroup, RunOrderAnchor};
use kangentic_shared_types::Task;
use kangentic_ui_utils_board::board::board_drop_preview::*;
use serde_json::{Value, json};

use crate::fake_page::FakePage;
use crate::{cases, check};

#[test]
fn places() {
    let ids =
        |tasks: Vec<&Task>| -> Vec<String> { tasks.iter().map(|task| task.id.clone()).collect() };
    check("card-gap", |_| CARD_GAP_PX);
    check("lane-tasks-for-drop", |case| {
        let tasks: Vec<Task> = case.argument(0);
        let (lane, active): (String, String) = (case.argument(1), case.argument(2));
        let group_of = |id: &str| match id {
            "c" => RunGroup::Holding,
            "b" => RunGroup::InLine,
            _ => RunGroup::Parked,
        };
        let by_group = case
            .argument::<bool>(3)
            .then_some(&group_of as &dyn Fn(&str) -> RunGroup);
        ids(lane_tasks_for_drop(&tasks, &lane, &active, by_group))
    });
    check("slot-index-at", |case| {
        slot_index_at(
            case.argument(0),
            &case.argument::<Vec<CardSpan>>(1),
            case.argument(2),
            case.argument(3),
        )
    });
    check("insertion-index", |case| {
        let tasks: Vec<Task> = case.argument(1);
        get_insertion_index(&case.argument(0), &tasks.iter().collect::<Vec<_>>())
    });
    check("raw-drop-position", |case| {
        let tasks: Vec<Task> = case.argument(0);
        raw_drop_position(&tasks.iter().collect::<Vec<_>>(), case.argument(1))
    });
    check("restore-position", |case| {
        let tasks: Vec<Task> = case.argument(0);
        let anchor: Option<RunOrderAnchor> = case.argument(3);
        restore_position(
            &tasks.iter().collect::<Vec<_>>(),
            &case.argument::<String>(1),
            case.argument(2),
            anchor.as_ref(),
        )
    });
    check("drop-gap-target", |case| {
        drop_gap_target(&case.argument(0)).map(str::to_owned)
    });
}

#[test]
fn the_gap_on_the_page() {
    let template: Task = cases("raw-drop-position")
        .pop()
        .unwrap()
        .argument::<Vec<Task>>(0)
        .remove(0);
    check("drop-gap-steps", |case| {
        let page = FakePage::new(case.argument(0));
        let steps: Vec<Vec<Value>> = case.argument(1);
        let mut seen = Vec::new();
        for step in &steps {
            let lane = step.get(1).and_then(Value::as_str);
            let list = lane.and_then(|lane| lane_task_list(&page, lane));
            let cards = match lane {
                Some("l1") => vec!["a", "b", "c"],
                Some("l\"2\\") => vec!["x", "y", "z"],
                Some("l3") => vec!["q"],
                _ => vec![],
            };
            let tasks = cards.into_iter().map(|id| Task {
                id: id.into(),
                ..template.clone()
            });
            let tasks: Vec<Task> = tasks.collect();
            let tasks: Vec<&Task> = tasks.iter().collect();
            let slot = || usize::try_from(step[2].as_u64().unwrap()).unwrap();
            let size = || step[3].as_f64().unwrap();
            match (step[0].as_str().unwrap(), &list) {
                ("gap", Some(list)) => apply_drop_gap(list, &tasks, slot(), size()),
                ("place", Some(list)) => {
                    place_drop_slot(list, &tasks, slot(), size(), || page.find(step[4].as_str()));
                }
                ("close", Some(list)) => close_drop_gap(list),
                ("settle", _) => settle_drop_gap(&page),
                ("release", _) => release_drop_settle(&page),
                ("clear", _) => clear_drop_gap_dom(&page),
                _ => {}
            }
            seen.push(json!([list.is_some(), page.take_log()]));
        }
        seen.push(page.dump());
        seen
    });
}
