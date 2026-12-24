//! Compares the commands with recordings of the original.

mod links;
mod rules;
mod world;

#[test]
fn the_columns_and_the_tasks_are_listed() {
    world::replay("inventory");
}

#[test]
fn tasks_and_backlog_items_are_found() {
    world::replay("search");
    world::replay("search-windows");
}

#[test]
fn board_profiles_are_listed_and_changed() {
    world::replay("profiles");
}

#[test]
fn prompts_are_listed_and_changed() {
    world::replay("prompts");
}

#[test]
fn an_account_switch_is_asked_for() {
    world::replay("accounts");
}

#[test]
fn activity_intervals_are_added_up() {
    world::replay("activity-intervals");
}

#[test]
fn the_last_handoff_is_told() {
    world::replay("handoffs");
}

#[test]
fn dev_ports_are_reserved_and_checked() {
    world::replay("dev-ports");
}
