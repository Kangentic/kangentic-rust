//! The parts that draw nothing.

use kangentic_i18n::Message;
use kangentic_shared_types::{ChangesFileGroup, GitDiffFileEntry, GitDiffScope, GitDiffStatus};
use kangentic_ui_changes_list::changes_scope::{scope_for_group, staging_paths, to_live_scope};
use kangentic_ui_changes_list::file_status::file_status_config;
use kangentic_ui_kit::icon::{
    ARROW_RIGHT, COPY, FILE_QUESTION_MARK, IconData, MINUS, PENCIL, PLUS,
};
use serde_json::json;

use crate::cases;

#[test]
fn knows_what_a_scope_and_a_group_stand_for() {
    for case in cases("to-live-scope") {
        let scope = to_live_scope(case.argument::<Option<GitDiffScope>>(0));
        case.assert_returns(&GitDiffScope::from(scope));
    }
    for case in cases("scope-for-group") {
        let scope = to_live_scope(case.argument(0));
        case.assert_returns(&scope_for_group(
            scope,
            case.argument::<ChangesFileGroup>(1),
        ));
    }
    for case in cases("staging-paths") {
        let files: Vec<GitDiffFileEntry> = case
            .argument::<Vec<Vec<String>>>(1)
            .into_iter()
            .map(|names| GitDiffFileEntry {
                path: names[0].clone(),
                status: GitDiffStatus::R,
                insertions: 0.into(),
                deletions: 0.into(),
                old_path: names.get(1).cloned(),
                binary: false,
            })
            .collect();
        case.assert_returns(&staging_paths(&case.argument::<Vec<String>>(0), &files));
    }
}

#[test]
fn marks_a_file_by_what_happened_to_it() {
    let names: [(IconData, &str); 6] = [
        (PLUS, "Plus"),
        (PENCIL, "Pencil"),
        (MINUS, "Minus"),
        (ARROW_RIGHT, "ArrowRight"),
        (COPY, "Copy"),
        (FILE_QUESTION_MARK, "FileQuestionMark"),
    ];
    for case in cases("file-status") {
        let config = file_status_config(case.argument(0));
        let icon = names
            .iter()
            .find(|(icon, _)| *icon == config.icon)
            .map(|(_, name)| *name);
        let label = config.label.english();
        let context = "file status";
        let has_context = Message::find(&label, context) == Some(config.label);
        case.assert_returns(&json!({
            "icon": icon, "colorClass": config.color_class, "label": label,
            "context": has_context.then_some(context),
        }));
    }
}
