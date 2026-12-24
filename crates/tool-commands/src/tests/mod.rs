//! Compares the commands with recordings of the original.

mod rules;
mod world;

#[test]
fn the_columns_and_the_tasks_are_listed() {
    world::replay("inventory");
}
