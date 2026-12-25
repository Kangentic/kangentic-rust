//! The messages of `kangentic-app-messages-sessions`.

use kangentic_app_messages_sessions::task_archive::TaskArchiveMessages;
use kangentic_app_messages_sessions::task_branch::TaskBranchMessages;
use kangentic_app_messages_sessions::task_crud::TaskCrudMessages;
use kangentic_app_messages_sessions::workflows::{WorkflowMessages, WorkflowPlace};
use kangentic_artifact_viewer::bridge::messages;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::{Task, WorkflowDraftLink};
use kangentic_workflow_core::TaskOnBoard;
use serde_json::json;

use super::{Answers, Has, later, now, retyped};
use crate::app::Failure;

/// `registerTaskCrudHandlers`
pub fn task_crud(to: &mut impl Answers, part: &impl Has<TaskCrudMessages>) {
    use messages::tasks::*;

    now(to, part, |part, _, asked: List| {
        part.list(asked.swimlane_id.as_deref())
    });
    later(to, part, |part, page, asked: Create| async move {
        let project_id = asked.project_id.as_deref();
        part.create(Some(page), asked.input, project_id).await
    });
    later(to, part, |part, page, asked: Update| async move {
        let project_id = asked.project_id.as_deref();
        part.update(Some(page), asked.input, project_id).await
    });
    now(to, part, |part, _, asked: SetDetailViewState| {
        let state = asked.state.map(serde_json::to_value).transpose()?;
        part.set_detail_view_state(&asked.task_id, state.as_ref(), asked.project_id.as_deref())
    });
    later(to, part, |part, _, asked: ResolveIssueLink| async move {
        let (project_id, task_id) = (asked.project_id.as_deref(), asked.task_id.as_deref());
        part.resolve_issue_link(&asked.text, project_id, task_id).await
    });
    later(to, part, |part, page, asked: Delete| async move {
        let project_id = asked.project_id.as_deref();
        part.delete(Some(page), &asked.id, project_id).await
    });
    later(to, part, |part, page, asked: BulkDelete| async move {
        let project_id = asked.project_id.as_deref();
        part.bulk_delete(Some(page), asked.ids, project_id).await
    });
}

/// `registerTaskArchiveHandlers`
pub fn task_archive(to: &mut impl Answers, part: &impl Has<TaskArchiveMessages>) {
    use messages::tasks::*;

    now(to, part, |part, _, _: ListArchived| part.list());
    now(to, part, |part, _, asked: ListArchivedPreview| {
        part.preview(asked.limit)
    });
    later(to, part, |part, page, asked: Unarchive| async move {
        let project_id = asked.project_id.as_deref();
        let task = part.restore(Some(page), &asked.input, project_id).await?;
        still_there(task, &asked.input.id)
    });
    later(to, part, |part, page, asked: BulkUnarchive| async move {
        let project_id = asked.project_id.as_deref();
        part.restore_all(Some(page), asked.ids, &asked.target_swimlane_id, project_id)
            .await
    });
}

/// `registerTaskBranchHandlers`
pub fn task_branch(to: &mut impl Answers, part: &impl Has<TaskBranchMessages>) {
    use messages::tasks::*;

    later(to, part, |part, page, asked: SwitchBranch| async move {
        let project_id = asked.project_id.as_deref();
        let task = part.switch_branch(Some(page), &asked.input, project_id).await?;
        still_there(task, &asked.input.task_id)
    });
    later(to, part, |part, page, asked: UpdateFromBase| async move {
        let project_id = asked.project_id.as_deref();
        part.update_from_base(Some(page), &asked.input, project_id).await
    });
}

/// The original answers nothing for a task that was deleted meanwhile, and its page fails on that. Here the message
/// fails, because its answer is a task.
fn still_there(task: Option<Task>, task_id: &str) -> Result<Task, Failure> {
    task.ok_or_else(|| RefusalError::new(format!("Task {task_id} not found")).into())
}

/// `registerWorkflowHandlers`, without the messages of [`workflow_starts`].
pub fn workflows(to: &mut impl Answers, part: &impl Has<WorkflowMessages>) {
    use messages::workflows::*;

    now(to, part, |part, _, asked: List| Ok(part.list(&asked.project_id)?));
    now(to, part, |part, _, _: ListAll| Ok(part.list_all()?));
    now(to, part, |part, _, asked: ListSupersessions| {
        Ok(part.list_supersessions(&asked.project_id)?)
    });
    now(to, part, |part, _, asked: Get| {
        Ok(part.detail(place(&asked.project_id, &asked.workflow_id))?)
    });
    now(to, part, |part, _, asked: Create| {
        Ok(part.create(&asked.project_id, asked.source_task_id.as_deref())?)
    });
    now(to, part, |part, _, asked: Rename| {
        Ok(part.rename(place(&asked.project_id, &asked.workflow_id), &asked.title)?)
    });
    now(to, part, |part, _, asked: SetTaskPlanApproval| {
        let approval = json!(asked.plan_approval);
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.set_task_plan_approval(place, &asked.key, Some(&approval))?)
    });
    later(to, part, |part, _, asked: Delete| async move {
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.delete(place, asked.options.as_ref()).await?)
    });
    later(to, part, |part, _, asked: Pause| async move {
        Ok(part.pause(place(&asked.project_id, &asked.workflow_id)).await?)
    });
    later(to, part, |part, _, asked: AgentPause| async move {
        Ok(part.pause_agent(&asked.workflow_id).await?)
    });
    workflow_tasks(to, part);
}

/// The messages of `registerWorkflowHandlers` about the tasks in a workflow.
fn workflow_tasks(to: &mut impl Answers, part: &impl Has<WorkflowMessages>) {
    use messages::workflows::*;

    now(to, part, |part, _, asked: AddTask| {
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.add_task(place, retyped(asked.input)?)?)
    });
    now(to, part, |part, _, asked: UpdateTask| {
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.update_task(place, &asked.key, retyped(asked.input)?)?)
    });
    now(to, part, |part, _, asked: RemoveTask| {
        Ok(part.remove_task(place(&asked.project_id, &asked.workflow_id), &asked.key)?)
    });
    now(to, part, |part, _, asked: SetLink| {
        let link = WorkflowDraftLink {
            blocker: asked.blocker_key,
            blocked: asked.blocked_key,
        };
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.set_link(place, &link, asked.linked)?)
    });
    now(to, part, |part, _, asked: ListJoinCandidates| {
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.join_candidates(place, &asked.board_project_id)?)
    });
    now(to, part, |part, _, asked: AddCardBlocker| {
        let card = TaskOnBoard {
            project_id: &asked.card_project_id,
            task_id: &asked.card_task_id,
        };
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.add_card_blocker(place, &asked.blocked_key, card)?)
    });
    now(to, part, |part, _, asked: SetRoute| {
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.set_route(place, &asked.key, Some(&asked.swimlane_ids))?)
    });
    now(to, part, |part, _, asked: SetWait| {
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.set_wait(place, &asked.key, Some(&asked.swimlane_ids))?)
    });
    now(to, part, |part, _, asked: SetPositions| {
        let positions = json!(asked.positions);
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.set_positions(place, Some(&positions))?)
    });
}

/// The messages of `registerWorkflowHandlers` that start agents, for an app that has them.
pub fn workflow_starts(to: &mut impl Answers, part: &impl Has<WorkflowMessages>) {
    use messages::workflows::*;

    later(to, part, |part, _, asked: Start| async move {
        let place = place(&asked.project_id, &asked.workflow_id);
        Ok(part.start(place, &asked.reset_task_ids).await?)
    });
    later(to, part, |part, _, asked: Resume| async move {
        Ok(part.resume(place(&asked.project_id, &asked.workflow_id)).await?)
    });
    later(to, part, |part, _, asked: AgentOpen| async move {
        let place = place(&asked.project_id, &asked.workflow_id);
        let (cols, rows) = (json!(asked.cols), json!(asked.rows));
        Ok(part.open_agent(place, &cols, &rows).await?)
    });
    later(to, part, |part, _, asked: AgentResume| async move {
        let place = place(&asked.project_id, &asked.workflow_id);
        let (cols, rows) = (json!(asked.cols), json!(asked.rows));
        Ok(part.resume_agent(place, &cols, &rows).await?)
    });
}

fn place<'a>(project_id: &'a str, workflow_id: &'a str) -> WorkflowPlace<'a> {
    WorkflowPlace {
        project_id,
        workflow_id,
    }
}
