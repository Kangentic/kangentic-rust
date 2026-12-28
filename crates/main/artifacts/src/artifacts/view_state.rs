//! Opens and closes the Artifacts view in the saved layout of a task's window.
//!
//! The layout is a JSON object the window writes. Members this version does not know stay in it.

use kangentic_db_repositories::TaskRepository;
use kangentic_shared_domain::js;
use kangentic_shared_types::LocalArtifactsChangedEvent;
use serde_json::{Map, Value};

use super::ArtifactError;

type State = Map<String, Value>;

/// The saved layout, empty when there is none. `None` when it is not a JSON object.
fn saved_view_state(
    tasks: &TaskRepository<'_>,
    task_id: &str,
) -> Result<Option<State>, ArtifactError> {
    let saved = tasks
        .get_by_id(task_id)?
        .and_then(|task| task.detail_view_state);
    let Some(saved) = saved else {
        return Ok(Some(State::new()));
    };
    Ok(match serde_json::from_str(&saved) {
        Ok(Value::Object(state)) => Some(state),
        _ => None,
    })
}

/// `if (value)` of JavaScript.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn save(tasks: &TaskRepository<'_>, task_id: &str, state: State) -> Result<(), ArtifactError> {
    let state = js::stringify(&Value::Object(state));
    Ok(tasks.set_detail_view_state(task_id, Some(&state))?)
}

/// `saveArtifactsOpen(tasks, taskId, artifactId)`: the window opens on this artifact the next time.
///
/// # Errors
///
/// When the task cannot be read or written.
pub fn save_artifacts_open(
    tasks: &TaskRepository<'_>,
    task_id: &str,
    artifact_id: &str,
) -> Result<(), ArtifactError> {
    let Some(mut state) = saved_view_state(tasks, task_id)? else {
        return Ok(());
    };
    state.insert("artifactsOpen".to_owned(), true.into());
    state.insert("artifactsSelected".to_owned(), artifact_id.into());
    state.shift_remove("changesOpen");
    state.shift_remove("browserOpen");
    save(tasks, task_id, state)
}

/// `closeArtifactsView(tasks, projectId, taskId)`. `changed` is `localArtifactEvents.emit('changed', event)`.
///
/// # Errors
///
/// When the task cannot be read or written. No event goes out then.
pub fn close_artifacts_view(
    tasks: &TaskRepository<'_>,
    project_id: &str,
    task_id: &str,
    changed: impl FnOnce(LocalArtifactsChangedEvent),
) -> Result<(), ArtifactError> {
    if let Some(mut state) = saved_view_state(tasks, task_id)?
        && state.get("artifactsOpen").is_some_and(is_truthy)
    {
        state.shift_remove("artifactsOpen");
        save(tasks, task_id, state)?;
    }
    changed(LocalArtifactsChangedEvent {
        project_id: project_id.to_owned(),
        task_id: task_id.to_owned(),
        artifact_id: None,
        version: None,
        closes: Some(true),
        opens: None,
        shows: None,
    });
    Ok(())
}
