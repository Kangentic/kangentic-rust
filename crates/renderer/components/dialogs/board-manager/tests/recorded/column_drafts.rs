//! The helpers that `BoardManagerDialog.tsx` exports.

use std::collections::BTreeMap;

use indexmap::IndexSet;
use kangentic_shared_types::{BoardProfile, BoardProfileEntry, Swimlane};
use kangentic_ui_board_manager::column::column_drafts::{
    Columns, build_create_input, build_update_input, carry_unmapped_entry_keys,
    diff_strategy_against_base, fold_profile_over_draft, is_dirty, is_new_draft_id,
    is_order_changed, overview_value_changed, plan_exit_choices, profile_sets_field,
    reconcile_lane_order, reordered_column_ids,
};
use serde_json::{Value, json};

use crate::load;

fn by_id(lanes: Vec<Swimlane>) -> Columns {
    lanes
        .into_iter()
        .map(|lane| (lane.id.clone(), lane))
        .collect()
}

#[test]
fn a_new_column_is_known_by_its_id() {
    for case in load("column-new-id") {
        case.assert_returns(&is_new_draft_id(&case.argument::<String>(0)));
    }
}

#[test]
fn a_plan_goes_on_in_these_columns() {
    for case in load("column-plan-exits") {
        let order: Vec<String> = case.argument(0);
        let new_ids: IndexSet<String> = case.argument(3);
        let choices = plan_exit_choices(
            &order,
            &by_id(case.argument(1)),
            &case.argument(2),
            &new_ids,
        );
        let choices = choices.into_iter().map(|choice| {
            json!({
                "value": choice.value,
                "name": choice.name,
                "color": choice.color,
                "icon": choice.icon.icon,
                "role": choice.icon.role,
            })
        });
        case.assert_returns(&choices.collect::<Vec<_>>());
    }
}

#[test]
fn a_profile_lies_over_a_column() {
    for case in load("profile-folded") {
        let (base, profile): (Swimlane, Option<BoardProfile>) =
            (case.argument(0), case.argument(1));
        case.assert_returns(&fold_profile_over_draft(&base, profile.as_ref()));
    }
    for case in load("profile-sets") {
        let (profile, id): (Option<BoardProfile>, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&profile_sets_field(profile.as_ref(), &id, case.argument(2)));
    }
    for case in load("profile-chip") {
        let (profile, id): (Option<BoardProfile>, String) = (case.argument(0), case.argument(1));
        let changed =
            overview_value_changed(profile.as_ref(), &id, case.argument(2), case.argument(3));
        case.assert_returns(&changed);
    }
}

#[test]
fn a_profile_stores_what_differs() {
    for case in load("profile-diff") {
        case.assert_returns(&diff_strategy_against_base(
            &case.argument(0),
            &case.argument(1),
        ));
    }
    for case in load("profile-carried") {
        let entry: Option<BoardProfileEntry> = case.argument(0);
        case.assert_returns(&carry_unmapped_entry_keys(entry.as_ref()));
    }
}

#[test]
fn a_column_is_dirty() {
    for case in load("column-dirty") {
        let (draft, original): (Swimlane, Option<Swimlane>) = (case.argument(0), case.argument(1));
        case.assert_returns(&is_dirty(&draft, original.as_ref()));
    }
}

#[test]
fn the_order_follows_the_store() {
    for case in load("column-order") {
        let (order, lanes): (Vec<String>, Vec<Swimlane>) = (case.argument(0), case.argument(1));
        let lanes: Vec<&Swimlane> = lanes.iter().collect();
        let order = reconcile_lane_order(&order, &lanes, case.argument(2), &case.argument(3));
        case.assert_returns(&order);
    }
}

#[test]
fn the_columns_that_moved_are_named() {
    for case in load("column-reordered") {
        let (order, lanes): (Vec<String>, _) = (case.argument(0), by_id(case.argument(1)));
        let staged: IndexSet<String> = case.argument(2);
        let moved = reordered_column_ids(&order, &lanes, &staged);
        case.assert_returns(&(moved, is_order_changed(&order, &lanes, &staged)));
    }
}

#[test]
fn a_save_sends_the_column() {
    for case in load("column-update") {
        let input = build_update_input(&case.argument(0), &case.argument(1));
        let by_name: BTreeMap<String, Value> =
            serde_json::from_value(json!(input)).expect("an input is an object");
        case.assert_returns(&by_name);
    }
    for case in load("column-create") {
        case.assert_returns(&build_create_input(&case.argument(0)));
    }
}
