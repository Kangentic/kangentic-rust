//! A link that is brought into the Artifacts view.

use kangentic_i18n::t;
use kangentic_shared_content::artifacts::platforms::parse_artifact_url;
use kangentic_ui_stores::Running;
use kangentic_ui_stores::local_artifacts::{ArtifactLinkCopyState, local_artifacts_key};
use kangentic_ui_stores::window::ToastVariant;

use crate::app::ArtifactsApp;

/// Copies a link. When that fails and the link's own view is gone, a toast says why. `shows_live` is false for
/// the copy that is made when the live page is left.
pub fn copy_artifact_link(
    app: &ArtifactsApp,
    project_id: &str,
    task_id: &str,
    url: &str,
    shows_live: bool,
) -> Running<()> {
    let copied = app
        .local_artifacts
        .copy_link(project_id, task_id, url, shows_live);
    let (this, task_id, url) = (app.clone(), task_id.to_owned(), url.to_owned());
    let task_key = local_artifacts_key(project_id, &task_id);
    app.start(async move {
        let Some(ArtifactLinkCopyState::Failed { error }) = copied.await else {
            return;
        };
        // The store has a task only while a view shows it.
        let view_is_up = this.local_artifacts.get().by_key.contains_key(&task_key);
        if view_is_up && this.sessions.get().artifacts_link.get(&task_id) == Some(&url) {
            return;
        }
        this.toast_failure(ToastVariant::Error, t!("Couldn't bring it in"), &error);
    })
}

/// Opens a link at once: its own view waits for the copy, and then shows the copy, the live page, or why there is
/// no copy.
pub fn open_artifact_link(app: &ArtifactsApp, project_id: &str, task_id: &str, url: &str) {
    // The copy is noted before the view goes to the link, so the view never sees how an older one ended.
    drop(copy_artifact_link(app, project_id, task_id, url, true));
    // Text that is no web address has nothing to open. The toast says so.
    if parse_artifact_url(url).is_some() {
        app.sessions
            .set(|state| state.set_artifacts_link(task_id, Some(url)));
    }
}
