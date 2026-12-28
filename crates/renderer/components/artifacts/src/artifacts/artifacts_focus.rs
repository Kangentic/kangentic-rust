//! From a card's Artifacts chip to the task's window.

use kangentic_ui_stores::sessions::DetailOptions;

use crate::app::ArtifactsApp;

/// Opens the task's window on its Artifacts view. A task whose only artifact is local opens on that one, and any
/// other where it was left.
pub fn open_artifacts_view(
    app: &ArtifactsApp,
    task_id: &str,
    only_local_artifact_id: Option<&str>,
) {
    if !app.sessions.get().artifacts_open_tasks.contains(task_id) {
        app.sessions.toggle_artifacts_open(task_id);
    }
    if let Some(artifact_id) = only_local_artifact_id.filter(|id| !id.is_empty()) {
        app.sessions
            .set_artifacts_selected(task_id, Some(artifact_id));
    }
    // Without the wish for the view, a To Do task opens on its edit form.
    let options = DetailOptions {
        artifacts_view: true,
        ..DetailOptions::default()
    };
    app.replica.set_detail_task_id(Some(task_id), options);
}
