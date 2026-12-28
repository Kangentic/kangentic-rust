//! Moves a task to a window of its own: `open-task-pop-out.ts`.

use kangentic_artifact_viewer::bridge::messages::pop_out;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{PopOutDescriptor, PopOutTaskDetailParams, Task};
use kangentic_ui_stores::Running;

use crate::app::TaskDetailApp;

/// The new window opens on the panels this one shows, and on the same version of the same artifact.
pub fn open_task_pop_out(
    app: &TaskDetailApp,
    task: &Task,
    project_id: &str,
    artifacts_shown: bool,
) -> Running<Result<(), CaughtError>> {
    let state = app.sessions.get();
    let picked = state
        .artifacts_picked
        .get(&task.id)
        .filter(|_| artifacts_shown);
    let place = state.artifacts_place.get(&task.id);
    let params = PopOutTaskDetailParams {
        task_id: task.id.clone(),
        project_id: project_id.to_owned(),
        artifacts_view: artifacts_shown.then_some(true),
        artifact_id: picked.map(|picked| picked.artifact_id.clone()),
        version: picked.and_then(|picked| picked.version.clone()),
        place: place
            .filter(|place| picked.is_some_and(|picked| picked.artifact_id == place.artifact_id))
            .map(|place| (**place).clone()),
        task_display_id: task.display_id,
        task_title: task.title.clone(),
    };
    let (this, task_id) = (app.clone(), task.id.clone());
    app.start(async move {
        // The new window reads the panels from the database. A save that failed leaves it the older ones.
        let _ = this.sessions.flush_detail_view_save(&task_id).await;
        let descriptor = PopOutDescriptor::TaskDetail(params);
        this.ask(pop_out::Open {
            descriptor,
            seed: None,
        })
        .await
        .map(drop)
    })
}
