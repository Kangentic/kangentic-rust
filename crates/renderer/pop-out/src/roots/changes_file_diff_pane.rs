use dioxus::prelude::*;
use kangentic_shared_types::{AppConfigDiffViewMode, GitDiffFileEntry, GitDiffScope};

use super::pop_out_changes_file_root::is_named;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::DiffContent;
use crate::app::{DiffContentScope, DiffViewer, LinkedFiles, use_pop_out_app};
use kangentic_ui_stores_board::screen::use_picked;

/// The two sides that show, and the file they belong to.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayedFileDiffContent {
    pub result: Shared<DiffContent>,
    pub file_path: String,
}

#[component]
pub fn ChangesFileDiffPane(
    file_path: String,
    entry: GitDiffFileEntry,
    content: DisplayedFileDiffContent,
    scroll_key: String,
    content_scope: DiffContentScope,
    linked_files: LinkedFiles,
) -> Element {
    let app = use_pop_out_app();
    let stores = app.stores.clone();
    let view_mode = use_picked((), move |()| stores.config().diff_view_mode.clone());
    let on_view_mode_change = {
        let stores = app.stores.clone();
        use_callback(move |mode: AppConfigDiffViewMode| stores.set_diff_view_mode(mode))
    };
    let blame_eligible = !is_named(content_scope.commit_oid.as_ref())
        && content_scope.range.is_none()
        && content_scope.scope != Some(GitDiffScope::Staged);
    app.screens.diff_viewer(DiffViewer {
        content: content.result,
        file_path,
        content_file_path: content.file_path,
        scroll_key,
        entry,
        view_mode,
        on_view_mode_change,
        blame_eligible,
        shows_editor_boot_spinner: false,
        content_scope,
        linked_files,
    })
}
