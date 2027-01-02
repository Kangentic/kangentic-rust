//! What a tool can do in one project, against what the original asked of the app around it and answered.

// The row of a task has more members than `json!` takes by default.

mod bench;
mod boards;
mod calls;
mod command_agents;
mod deletes;
mod ends;
mod files;
mod forwards;
mod links;
mod messages;
mod resolver;
mod rows;
mod shared;
mod threads;
mod world;

use bench::replay;

#[test]
fn reads_the_settings_of_the_project() {
    replay("context-settings");
}

#[test]
fn tells_the_app_of_changes_to_the_board() {
    replay("context-board");
}

#[test]
fn tells_the_app_and_the_agents_of_changes_to_tasks() {
    replay("context-tasks");
}

#[test]
fn moves_a_task_and_hands_its_message_on() {
    replay("context-moves");
}

#[test]
fn reads_what_the_index_and_git_know() {
    replay("context-reads");
}

#[test]
fn cleans_up_after_a_deleted_task() {
    replay("context-deletes");
}

#[test]
fn starts_and_reads_what_the_app_does_for_a_task() {
    replay("context-services");
}
