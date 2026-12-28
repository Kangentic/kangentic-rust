//! What follows when an agent changes a task, and what the agents of tasks are asked and told.

use futures_util::future::{Either, LocalBoxFuture, select};
use kangentic_agent_commands::app::{MovedSettings, TaskMoveOptions};
use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval};
use kangentic_artifacts::artifacts::outside::Announcements;
use kangentic_automations::turn_app::TaskAgentState;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_domain::js;
use kangentic_shared_types::ipc::{
    TASK_PR_LINK_CHANGED, TASK_SESSION_RESYNC, TASK_UPDATED_BY_AGENT,
};
use kangentic_shared_types::{
    OrUnknown, SwimlaneRole, Task, TaskArtifactSource, TaskMoveInput, TaskSetRuntimeOverrideResult,
    TaskSetRuntimeOverrideResultOkMode,
};
use tokio::sync::oneshot;

use super::app::AgentMove;
use super::{ContextError, ProjectContext};

/// `onTaskPrLinkChanged`: what a change to a task tells the app, without a notice, for what no agent just asked for.
pub(super) fn tell_link_changed(announcements: &dyn Announcements, project_id: &str, task: &Task) {
    announcements.send_to_renderer(TASK_PR_LINK_CHANGED, &[project_id.into()]);
    announcements.board_changed(BoardChanged {
        project_id: project_id.to_owned(),
        change: BoardChange::TaskUpdated,
        ids: vec![task.id.clone()],
    });
}

impl ProjectContext {
    /// `reportAgentArtifactDomains`: a host is reported once for each install, so a link may come again.
    pub(super) fn report_agent_links(&self, task: &Task) {
        let by_agent = OrUnknown::Known(TaskArtifactSource::Agent);
        let added = task.artifacts.iter().filter(|link| link.source == by_agent);
        let urls: Vec<&str> = added.map(|link| link.url.as_str()).collect();
        if !urls.is_empty() {
            self.app.domains.report_domains(&urls);
        }
    }

    /// `onTaskUpdated`
    pub fn task_updated(&self, task: &Task) {
        self.push(TASK_UPDATED_BY_AGENT, &[&task.id, &task.title]);
        self.board_changed(BoardChange::TaskUpdated, vec![task.id.clone()]);
        self.report_agent_links(task);
    }

    /// `onTaskPrLinkChanged`
    pub fn task_pr_link_changed(&self, task: &Task) {
        tell_link_changed(&*self.app.announcements, &self.project_id, task);
    }

    /// `onTaskSettingsChanged`: gives the task's running agent its new model or effort, in any project.
    ///
    /// It starts after the caller has answered. A restart ends the agent, and the agent may be the one that calls.
    pub fn task_settings_changed(&self, task: &Task, moved: MovedSettings) {
        if task.session_id.as_deref().is_none_or(str::is_empty) {
            return;
        }
        let (context, task_id) = (self.clone(), task.id.clone());
        self.app.background.spawn(Box::pin(async move {
            context.apply_settings(&task_id, moved).await
        }));
    }

    async fn apply_settings(&self, task_id: &str, moved: MovedSettings) {
        let applied = {
            let _lock = self.app.task_locks.lock(task_id).await;
            let agents = &self.app.running_agents;
            agents
                .apply_task_settings(&self.project_id, &self.project_path, task_id, moved)
                .await
        };
        let short_id = js::first_units(task_id, 8);
        match applied {
            Ok(TaskSetRuntimeOverrideResult::Ok { mode, .. }) => {
                if mode == TaskSetRuntimeOverrideResultOkMode::Restart {
                    self.push(TASK_SESSION_RESYNC, &[]);
                }
            }
            Ok(TaskSetRuntimeOverrideResult::Failed { reason, .. }) => {
                // A restart that failed took the task's session with it, and the board still shows it.
                self.push(TASK_SESSION_RESYNC, &[]);
                tracing::warn!(
                    "[mcp-http update_task] Could not apply settings to task {short_id}: {reason}"
                );
            }
            Err(error) => {
                tracing::error!(
                    "[mcp-http update_task] Settings apply failed for task {short_id}: {error}"
                );
            }
        }
    }

    /// `readTaskAgentState`. The role is the one of the task's column.
    ///
    /// # Errors
    /// When the task's session cannot be read.
    pub fn task_agent_state(
        &self,
        task: &Task,
        role: Option<SwimlaneRole>,
    ) -> Result<TaskAgentState, ContextError> {
        self.app.messages.agent_state(&self.project_id, task, role)
    }

    /// `notifyTaskAgentOfEdit`: what the agent was doing when it got the note.
    ///
    /// # Errors
    /// When the note could not be kept.
    pub fn note_task_edit(&self, task: &Task, note: &str) -> Result<TaskAgentState, ContextError> {
        self.app.messages.note_edit(&self.project_id, task, note)
    }

    /// `resolveOwnerApproval`
    pub async fn owner_approval(
        &self,
        caller_session_id: &str,
        tasks: &[ApprovalTask],
    ) -> OwnerApproval {
        self.app.approvals.resolve(caller_session_id, tasks).await
    }

    /// `onTaskMove`. It does nothing until it is polled.
    ///
    /// # Errors
    /// When the task did not move, or the board cannot be read after it did.
    pub fn move_task(
        &self,
        input: TaskMoveInput,
        options: TaskMoveOptions,
    ) -> LocalBoxFuture<'static, Result<(), ContextError>> {
        let context = self.clone();
        Box::pin(async move { context.make_move(input, options).await })
    }

    async fn make_move(
        &self,
        input: TaskMoveInput,
        options: TaskMoveOptions,
    ) -> Result<(), ContextError> {
        let message = options.message.as_deref().map(js::trim);
        let message = message.filter(|message| !message.is_empty());
        let (task_id, target) = (input.task_id.clone(), input.target_swimlane_id.clone());
        // The read of who asked starts first and goes on beside the move, which waits for it only once it has
        // registered. So a newer move of the task still replaces this one meanwhile.
        let (tell, told) = oneshot::channel();
        let ask = self.app.messages.is_owners_call(options.caller_session_id);
        let ask = Box::pin(async move {
            // The move may have ended without the answer.
            let _ = tell.send(ask.await);
        });
        let moving = self.app.task_work.move_task(AgentMove {
            input,
            project_id: self.project_id.clone(),
            project_path: self.project_path.clone(),
            mover_is_task_agent: options.mover_is_task_agent,
            mover_session_id: options.mover_session_id.filter(|id| !id.is_empty()),
            carries_message: message.is_some(),
            owner_requested: Box::pin(async { told.await.unwrap_or(false) }),
        });
        match select(ask, moving).await {
            Either::Left(((), moving)) => moving.await?,
            Either::Right((moved, _)) => moved?,
        }
        let Some(message) = message else {
            return Ok(());
        };
        // A move that was refused or replaced has nobody there for the message.
        let rows = &self.app.rows;
        if rows.column_of_task(&self.project_id, &task_id)?.as_ref() != Some(&target) {
            return Ok(());
        }
        let column = rows.column_name(&self.project_id, &target)?;
        let column = column.as_deref().unwrap_or("the next column");
        let messages = &self.app.messages;
        messages.deliver_after_move(&self.project_id, &task_id, column, message);
        Ok(())
    }
}
