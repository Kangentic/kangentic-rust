//! Compares the commands with recordings of the original.

mod arguments;
mod attachment_paths;
mod boards_named;
mod branches;
mod edit_notes;
mod links;
mod profile_names;
mod queries;
mod rules;
mod saved_guide;
mod served_builds;
mod small_commands;
mod spoken;
mod transcript_reads;
mod workflow_app;
mod workflow_calls;
mod workflow_replies;
mod world;

use serde_json::json;

use crate::{COMMANDS, MOVE_MESSAGE_MAX_CHARS};

#[test]
fn every_command_of_the_original_is_there() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "command-names") {
        case.assert_returns(
            &json!({ "names": COMMANDS, "longestMessage": MOVE_MESSAGE_MAX_CHARS }),
        );
    }
    // Each one runs: a name that nothing answers to stops the test.
    let without_params: Vec<_> = COMMANDS.iter().map(|name| (*name, json!({}))).collect();
    assert_eq!(world::answers(&without_params).len(), COMMANDS.len());
}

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
fn a_read_says_which_board_it_means() {
    world::replay("newer/boards-read");
}

#[test]
fn a_write_goes_to_the_board_that_is_meant() {
    world::replay("newer/boards-tasks");
    world::replay("newer/boards-columns");
    world::replay("newer/boards-to-project");
}

#[test]
fn columns_are_changed_added_and_deleted() {
    world::replay("columns-update");
    world::replay("columns-create");
    world::replay("columns-delete");
}

#[test]
fn a_columns_automations_are_listed_set_and_run() {
    world::replay("automations");
    world::replay("automation-runs");
    world::replay("run-automation");
}

#[test]
fn the_numbers_of_tasks_are_told() {
    world::replay("task-stats");
    world::replay("task-report");
}

#[test]
fn the_usage_statistics_are_told() {
    world::replay("usage-stats");
}

#[test]
fn a_board_and_its_columns_are_described() {
    world::replay("board-summary");
    world::replay("column-detail");
}

#[test]
fn the_sessions_of_a_task_are_listed_and_read() {
    world::replay("sessions-list");
    world::replay("session-history");
}

#[test]
fn conversations_are_laid_out() {
    world::replay("transcripts");
}

#[test]
fn the_files_of_a_session_are_named_and_read() {
    world::replay("session-files");
    world::replay("session-events");
}

#[test]
fn workflows_are_listed_and_shown() {
    world::replay("newer/workflows-read");
}

#[test]
fn the_plan_of_a_workflow_is_saved() {
    world::replay("newer/workflows-save");
}

#[test]
fn a_planned_task_names_its_board_in_a_project_with_several() {
    world::replay("newer/workflows-on-boards");
}

#[test]
fn workflows_are_started_paused_and_deleted() {
    world::replay("newer/workflows-run");
}

#[test]
fn the_tasks_of_a_workflow_are_changed() {
    world::replay("newer/workflows-tasks");
}

#[test]
fn a_query_is_answered_as_a_table() {
    world::replay("query-db");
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
fn tasks_are_created() {
    world::replay("tasks-create");
}

#[test]
fn tasks_are_updated() {
    world::replay("tasks-update");
}

#[test]
fn pull_requests_and_issues_are_linked() {
    world::replay("tasks-link-pr");
    world::replay("tasks-link-issue");
}

#[test]
fn tasks_are_moved_and_reordered() {
    world::replay("tasks-move");
    world::replay("tasks-reorder");
}

#[test]
fn tasks_and_attachments_are_deleted() {
    world::replay("tasks-delete");
}

#[test]
fn a_task_moves_to_another_project() {
    world::replay("newer/describe-project-move");
    world::replay("newer/tasks-to-project");
}

#[test]
fn backlog_items_are_listed_and_changed() {
    world::replay("backlog-list");
    world::replay("backlog-create");
    world::replay("backlog-update");
    world::replay("backlog-delete");
}

#[test]
fn backlog_items_go_to_the_board() {
    world::replay("backlog-promote");
}

#[test]
fn artifacts_are_saved() {
    world::replay("artifacts-save");
    world::replay("artifacts-original");
}

#[test]
fn a_page_of_the_app_becomes_a_kit() {
    world::replay("artifacts-kit");
}

/// Two tasks share a project's kit. One that copies it while the other writes would draw with half of it.
#[test]
fn a_kit_is_taken_and_copied_by_one_task_at_a_time() {
    assert_eq!(world::kits_taken_in_turn(), [true, false]);
}

#[test]
fn artifacts_are_read_and_changed() {
    world::replay("artifacts-read");
    world::replay("artifacts-change");
}

#[test]
fn notes_go_to_the_design_agent() {
    world::replay("artifacts-notes");
}

#[test]
fn boards_are_pictured() {
    world::replay("newer/artifacts-picture");
}

#[test]
fn artifacts_on_a_host_are_reached() {
    world::replay("artifacts-remote");
}

#[test]
fn the_design_guide_is_changed() {
    world::replay("newer/design-guide");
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
