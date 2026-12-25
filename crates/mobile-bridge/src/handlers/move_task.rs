//! `move-task`

use kangentic_automations::app::Failure;
use kangentic_mobile_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_mobile_protocol::wire::payloads::{
    CapabilityRequestPayload, MoveTaskResponse, parse_capability_request_payload,
};
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{Number, TaskMoveInput};
use serde_json::Value;
use tokio::sync::oneshot;

use super::after_answer::Named;
use super::known_project::resolve_known_project;
use super::move_unsaved_work::refuse_move_over_unsaved_work;
use crate::app::PhoneApp;
use crate::capability_router::Answer;
use crate::phone_tasks::PhoneMove;

/// Answers once the task is on its new place. The agent of the column can take minutes to start, which is longer
/// than a phone waits.
///
/// # Errors
/// When the payload is bad, a database cannot be read, or the move fails or is refused before it is on the board.
pub async fn move_task(app: &PhoneApp, payload: &Value) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::MoveTask, payload)?;
    let CapabilityRequestPayload::MoveTask(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let Some(project) = resolve_known_project(app.boards.projects(), &request.project_id)? else {
        return Ok(Answer::refused(format!(
            "No such project: {}",
            request.project_id
        )));
    };
    if let Some(refusal) = refuse_move_over_unsaved_work(app, &request, &project).await? {
        return Ok(refusal);
    }
    let tasks = app.boards.tasks(&project.project_id)?;
    let in_column = tasks
        .iter()
        .filter(|task| task.swimlane_id == request.target_swimlane_id);
    #[expect(clippy::cast_precision_loss, reason = "a column has no 2^53 tasks")]
    let is_last = request.target_position >= in_column.count() as f64;
    let named = Named {
        stage: "move_after_commit",
        request: format!("move-task {}", first_units(&request.task_id, 8)),
        after: "commit",
    };
    let asked = PhoneMove {
        input: TaskMoveInput {
            task_id: request.task_id,
            target_swimlane_id: request.target_swimlane_id,
            // The phone counts the cards it shows. The board's own last place is not always that number.
            target_position: (!is_last).then(|| Number::from(request.target_position)),
        },
        project_id: project.project_id,
        project_path: project.project_path,
    };
    let (commit, committed) = oneshot::channel();
    let on_committed = Box::new(move || {
        // Nobody waits for it when the phone's request is gone.
        commit.send(()).ok();
    });
    let moving = app.actions.tasks.move_task(asked, on_committed);
    named.until_certain(app, committed, moving).await?;
    Answer::done(&MoveTaskResponse { ok: true })
}
