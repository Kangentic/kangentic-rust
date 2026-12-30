//! The messages of `kangentic-ipc-session-handlers`.

use std::fmt;
use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages;
use kangentic_artifact_viewer::bridge::pty_port::ScrollbackReply;
use kangentic_ipc_helpers::session_file_delivery::SessionFiles;
use kangentic_ipc_helpers::task_report::{TaskReportReadOptions, TaskReports};
use kangentic_ipc_session_handlers::sessions::AppSessions;
use kangentic_ipc_session_handlers::shell_pane::ShellPaneMessages;
use kangentic_ipc_session_handlers::task_archive::TaskArchiveMessages;
use kangentic_ipc_session_handlers::task_branch::TaskBranchMessages;
use kangentic_ipc_session_handlers::task_crud::TaskCrudMessages;
use kangentic_ipc_session_handlers::workflows::{WorkflowMessages, WorkflowPlace};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_types::{
    LaunchStartPath, PtyResizeOrigin, SessionsSpawnInput, SpawnSessionInput, Task,
    WorkflowDraftLink,
};
use kangentic_workflows::TaskOnBoard;
use serde_json::json;

use super::{Answers, Has, later, now, retyped};
use crate::app::Failure;

/// Who answers the messages about sessions.
pub struct SessionMessages {
    pub app: Rc<AppSessions>,
    /// Answers the ones that the original hands on as they are.
    pub manager: Rc<SessionManager>,
    pub reports: TaskReports,
    pub files: SessionFiles,
}

impl fmt::Debug for SessionMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionMessages")
            .finish_non_exhaustive()
    }
}

/// The page names no start path and hands no evidence of a resume, because only a start of the app's own knows
/// them, and reports read them.
fn spawn_input(input: SessionsSpawnInput) -> Result<SpawnSessionInput, Failure> {
    let mut input = serde_json::to_value(input)?;
    input["startPath"] = json!(LaunchStartPath::Board);
    input["resumeEvidence"] = serde_json::Value::Null;
    Ok(serde_json::from_value(input)?)
}

/// `registerSessionHandlers`, without its messages about pull requests and prompts of the board.
pub fn sessions(to: &mut impl Answers, part: &impl Has<SessionMessages>) {
    use messages::sessions::*;

    later(to, part, |part, _, asked: Spawn| async move {
        let input = spawn_input(asked.input)?;
        part.app
            .spawn_session(input, asked.project_id.as_deref())
            .await
    });
    later(to, part, |part, _, asked: Kill| async move {
        part.app.kill(&asked.session_id).await
    });
    later(to, part, |part, _, asked: Suspend| async move {
        let project_id = asked.project_id.as_deref();
        part.app.suspend(&asked.task_id, project_id).await
    });
    later(to, part, |part, _, asked: Resume| async move {
        let project_id = asked.project_id.as_deref();
        part.app
            .resume(&asked.task_id, asked.resume_prompt, project_id)
            .await
    });
    later(to, part, |part, _, asked: ResumeOnOpen| async move {
        let project_id = asked.project_id.as_deref();
        part.app.resume_on_open(&asked.task_id, project_id).await
    });
    now(to, part, |part, _, asked: Reconcile| {
        part.app
            .reconcile(&asked.task_id, asked.project_id.as_deref())
    });
    later(to, part, |part, _, asked: Reset| async move {
        let project_id = asked.project_id.as_deref();
        part.app.reset(&asked.task_id, project_id).await
    });
    later(to, part, |part, _, asked: ResolveLinkPaths| async move {
        part.app
            .resolve_link_paths(&asked.session_id, asked.printed_paths)
            .await
    });
    later(to, part, |part, _, asked: RevealLinkPath| async move {
        part.app
            .reveal_link_path(&asked.session_id, asked.printed_path)
            .await
    });
    later(to, part, |part, _, asked: CopyFileToHost| async move {
        part.files
            .copy_to_host(&asked.session_id, &asked.local_path)
            .await
    });
    now(to, part, |part, page, asked: SetFocused| {
        part.app.set_focused(&asked.session_ids, u64::from(page.id));
        Ok(())
    });
    now(to, part, |part, page, asked: SetMounted| {
        part.app.set_mounted(&asked.session_ids, u64::from(page.id));
        Ok(())
    });
    session_terminals(to, part);
    session_reads(to, part);
}

/// The messages of `registerSessionHandlers` about a terminal.
fn session_terminals(to: &mut impl Answers, part: &impl Has<SessionMessages>) {
    use messages::sessions::*;

    later(to, part, |part, _, asked: Resize| async move {
        let (cols, rows) = (asked.cols.get(), asked.rows.get());
        let origin = PtyResizeOrigin::Desktop;
        let resized = part.manager.resize(&asked.session_id, cols, rows, origin);
        // The page asks for a snapshot next, over a connection of its own to the terminals. A question that
        // follows the change on this one is answered after it, so the snapshot has the new size.
        drop(part.manager.output_peek(&asked.session_id).await);
        Ok(resized)
    });
    now(to, part, |part, _, asked: ResetTerminal| {
        part.manager.reset_terminal(&asked.session_id);
        Ok(())
    });
    later(to, part, |part, _, asked: OpenHistoryView| async move {
        Ok(part.manager.open_history_view(&asked.session_id).await?)
    });
    now(to, part, |part, _, asked: CloseHistoryView| {
        part.manager.close_history_view(&asked.session_id);
        Ok(())
    });
    later(to, part, |part, page, asked: GetScrollback| async move {
        let session_id = &asked.session_id;
        let Some(request) = asked.request_id else {
            return Ok(ScrollbackReply::Text(
                part.app.scrollback(session_id).await?,
            ));
        };
        let (page, request) = (u64::from(page.id), u64::from(request));
        let reply = part
            .app
            .scrollback_for_page(session_id, page, request)
            .await?;
        Ok(ScrollbackReply::Result(reply))
    });
    now(to, part, |part, _, asked: NotifyUserInterrupt| {
        part.manager
            .telemetry()
            .notify_user_interrupt(&asked.session_id);
        Ok(())
    });
}

/// The messages of `registerSessionHandlers` that only read.
fn session_reads(to: &mut impl Answers, part: &impl Has<SessionMessages>) {
    use messages::sessions::*;

    now(to, part, |part, _, _: List| {
        Ok(part.manager.list_sessions())
    });
    now(to, part, |part, _, _: GetFirstOutput| {
        Ok(part.manager.first_output_cache())
    });
    now(to, part, |part, _, asked: GetUsage| {
        Ok(part.app.usage(asked.project_id.as_deref()))
    });
    now(to, part, |part, _, _: GetQueueSnapshot| {
        part.app.queue_snapshot()
    });
    now(to, part, |part, _, asked: GetActivity| {
        Ok(part.app.activity(asked.project_id.as_deref()))
    });
    now(to, part, |part, _, _: GetMessageTrails| {
        Ok(part.app.message_trails())
    });
    now(to, part, |part, _, asked: GetActivityReason| {
        Ok(part.manager.activity_reason(&asked.session_id))
    });
    now(to, part, |part, _, asked: GetActivityReasons| {
        Ok(part.app.activity_reasons(asked.project_id.as_deref()))
    });
    now(to, part, |part, _, asked: GetActivityStats| {
        Ok(part
            .manager
            .telemetry()
            .activity_stats_snapshot(&asked.session_id))
    });
    now(to, part, |part, _, asked: GetEvents| {
        Ok(part
            .manager
            .telemetry()
            .events_for_session(&asked.session_id))
    });
    now(to, part, |part, _, asked: GetEventsCache| {
        Ok(part.app.events(asked.project_id.as_deref()))
    });
    now(to, part, |part, _, asked: GetSummary| {
        part.app.summary(&asked.task_id)
    });
    later(to, part, |part, _, _: ListSummaries| async move {
        part.app.summaries().await
    });
    later(to, part, |part, _, asked: GetTaskReport| async move {
        let options = TaskReportReadOptions::default();
        let reading = part
            .reports
            .read(&asked.project_id, &asked.task_id, options);
        reading.await
    });
    now(to, part, |part, _, asked: GetTaskRoute| {
        part.reports.route(&asked.project_id, &asked.task_id)
    });
    later(to, part, |part, _, asked: GetTaskLastMessage| async move {
        let reading = part.reports.last_message(&asked.project_id, &asked.task_id);
        reading.await
    });
    now(to, part, |part, _, asked: GetToolBreakdown| {
        Ok(part.manager.refresh_tool_breakdown(&asked.session_id))
    });
    later(to, part, |part, _, asked: GetToolResultTokens| async move {
        part.app.tool_result_tokens(&asked.session_id).await
    });
}

/// `registerShellPaneHandlers`
pub fn shell_panes(to: &mut impl Answers, part: &impl Has<ShellPaneMessages>) {
    use messages::sessions::StartShell;

    later(to, part, |part, _, asked: StartShell| async move {
        part.start(&json!(asked.project_id), &json!(asked.owner))
            .await
    });
}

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
        part.resolve_issue_link(&asked.text, project_id, task_id)
            .await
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
        let task = part
            .switch_branch(Some(page), &asked.input, project_id)
            .await?;
        still_there(task, &asked.input.task_id)
    });
    later(to, part, |part, page, asked: UpdateFromBase| async move {
        let project_id = asked.project_id.as_deref();
        part.update_from_base(Some(page), &asked.input, project_id)
            .await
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

    now(to, part, |part, _, asked: List| {
        Ok(part.list(&asked.project_id)?)
    });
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
        Ok(part
            .pause(place(&asked.project_id, &asked.workflow_id))
            .await?)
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
        Ok(part
            .resume(place(&asked.project_id, &asked.workflow_id))
            .await?)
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

#[cfg(test)]
mod tests {
    use kangentic_shared_types::{LaunchStartPath, SessionsSpawnInput};
    use serde_json::json;

    use super::spawn_input;

    #[test]
    fn a_spawn_of_the_page_keeps_all_it_named_and_starts_from_the_board() {
        let asked: SessionsSpawnInput = serde_json::from_value(json!({
            "projectId": "project-1",
            "taskId": "task-1",
            "id": "session-1",
            "command": "mock --go",
            "cwd": "/repo",
            "agentCliVersion": null,
            "env": { "KEY": "typed" },
            "statusOutputPath": "/repo/status.json",
            "eventsOutputPath": "/repo/events.jsonl",
            "resuming": true,
        }))
        .unwrap();

        let input = spawn_input(asked).unwrap();

        assert_eq!(input.start_path, LaunchStartPath::Board);
        assert_eq!(
            (&*input.project_id, &*input.task_id, input.id.as_deref()),
            ("project-1", "task-1", Some("session-1"))
        );
        assert_eq!((&*input.command, &*input.cwd), ("mock --go", "/repo"));
        // A version that was read and not found stays apart from one that was never read.
        assert_eq!(input.agent_cli_version, Some(None));
        assert_eq!(input.env.unwrap()["KEY"].0, "typed");
        assert_eq!(
            input.status_output_path.as_deref(),
            Some("/repo/status.json")
        );
        assert_eq!(
            input.events_output_path.as_deref(),
            Some("/repo/events.jsonl")
        );
        assert_eq!(input.resuming, Some(true));
    }

    /// A launch report reads both, so a page that could name them could make it say what it likes.
    #[test]
    fn a_spawn_the_page_asks_for_starts_from_the_board_with_no_evidence_of_a_resume() {
        let asked: SessionsSpawnInput = serde_json::from_value(json!({
            "projectId": "p",
            "taskId": "t",
            "command": "agent --resume abc",
            "cwd": "C:/Users/dev/project",
            "resuming": true,
            "startPath": "phone",
            "resumeEvidence": {
                "turns": "yes",
                "agentReport": "status",
                "transcript": "on_disk",
                "cwd": "same",
            },
        }))
        .unwrap();
        let input = spawn_input(asked).unwrap();
        assert!(input.start_path == LaunchStartPath::Board);
        assert!(matches!(input.resume_evidence, Some(None)));
        assert_eq!(input.command, "agent --resume abc");
        assert_eq!(input.resuming, Some(true));
    }
}
