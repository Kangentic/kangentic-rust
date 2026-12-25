//! The first step of `task-move.ts`, until the core has agents to start and to end.

use kangentic_artifact_viewer::bridge::messages::tasks as messages;
use kangentic_database::write_transaction;
use kangentic_shared_types::{OrUnknown, TaskMoveInput, TaskMoveProvenance, TaskMoveRecordOrigin};

use super::desk::{Desk, Result};
use crate::messages::is_done;

/// A move that a person made in the window.
pub fn move_to(desk: &Desk, messages::Move { input, project_id }: messages::Move) -> Result<()> {
    let by_a_person = TaskMoveProvenance {
        origin: OrUnknown::Known(TaskMoveRecordOrigin::Renderer),
        reason: None,
        owner_requested: None,
    };
    move_as(desk, project_id.as_deref(), &input, &by_a_person)
}

/// The first step of `handleTaskMove`: the move, and the archive that a move to Done is.
pub fn move_as(
    desk: &Desk,
    project_id: Option<&str>,
    input: &TaskMoveInput,
    made_by: &TaskMoveProvenance,
) -> Result<()> {
    let project = desk.project(project_id)?;
    let TaskMoveInput {
        task_id,
        target_swimlane_id,
        ..
    } = input;
    let tasks = project.tasks();
    let before = tasks.get_by_id(task_id)?;
    let target = project.columns().get_by_id(target_swimlane_id)?;
    let to_done = target.as_ref().is_some_and(is_done);
    write_transaction(project.database(), |_| {
        tasks.move_to(input, made_by)?;
        let Some(before) = before else { return Ok(()) };
        if to_done && &before.swimlane_id != target_swimlane_id {
            tasks.archive(task_id)
        } else if before.archived_at.is_some() && !to_done {
            tasks.clear_archived(task_id)
        } else {
            Ok(())
        }
    })?;
    Ok(())
}
