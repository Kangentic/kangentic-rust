//! The plain functions beside the dialogs, against what the originals answered.

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{Number, SshDirectoryEntry, WorkflowTaskRunSettings};
use kangentic_ui_dialogs::remote_directory::{
    breadcrumb_of, choose_folder, matching_folders, split_typed_directory,
};
use kangentic_ui_dialogs::workflow_task_form::{
    WorkflowTaskInitial, run_settings_from, shows_planned_task_rows,
};
use serde_json::json;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn a_typed_folder_is_cut_as_the_original_cuts_it() {
    for case in cases("split-typed-directory") {
        let typed = split_typed_directory(&case.argument::<String>(0));
        case.assert_returns(&json!({ "parent": typed.parent, "tail": typed.tail }));
    }
}

#[test]
fn folders_match_by_the_start_of_their_names() {
    for case in cases("matching-folders") {
        let entries: Vec<SshDirectoryEntry> = case.argument(0);
        case.assert_returns(&matching_folders(&entries, &case.argument::<String>(1)));
    }
}

#[test]
fn a_chosen_folder_goes_behind_its_parent() {
    for case in cases("choose-folder") {
        case.assert_returns(&choose_folder(
            &case.argument::<String>(0),
            &case.argument(1),
        ));
    }
}

#[test]
fn a_breadcrumb_starts_at_home() {
    for case in cases("breadcrumb") {
        let crumbs = breadcrumb_of(&case.argument::<String>(0), &case.argument::<String>(1));
        let crumbs = crumbs
            .iter()
            .map(|crumb| json!({ "label": crumb.label, "path": crumb.path }));
        case.assert_returns(&crumbs.collect::<Vec<_>>());
    }
}

#[test]
fn a_new_planned_task_runs_with_the_defaults() {
    for case in cases("run-settings") {
        let row: Option<WorkflowTaskRunSettings> = case.argument(0);
        case.assert_returns(&run_settings_from(row.as_ref()));
    }
}

#[test]
fn a_card_of_a_board_shows_no_planned_rows() {
    for case in cases("planned-task-rows") {
        let is_workflow: bool = case.argument(0);
        let initial = WorkflowTaskInitial {
            title: String::new(),
            description: String::new(),
            labels: Vec::new(),
            priority: Number::ZERO,
            project_id: None,
            board_id: None,
            existing_task_id: case.argument(1),
            run_settings: run_settings_from(None),
        };
        case.assert_returns(&[
            shows_planned_task_rows(is_workflow, None),
            shows_planned_task_rows(is_workflow, Some(&initial)),
        ]);
    }
}
