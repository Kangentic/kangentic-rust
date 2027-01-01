//! Starts a running session again on another account, and says when that loses nothing.

use std::rc::Rc;
use std::time::Duration;

use kangentic_accounts::moves::continuation::CONTINUE_PROMPT;
use kangentic_accounts::moves::move_notice::{AccountMoveDelivery, account_move_delivery};
use kangentic_accounts::moves::session_move::{
    BETWEEN_TOOLS_SAFE_FOR, RestartOutcome, RunningSession, RunningSessionKind, SafePoint,
};
use kangentic_accounts::moves::task_switch::SessionToRestart;
use kangentic_diagnostics::logs::project_log::{
    ProjectLogTarget, run_with_project_log, with_project_log,
};
use kangentic_ipc_task_lifecycle::agents::idle_restart::SettingsRestart;
use kangentic_pty_sessions::typing::safe_point::{QuickSafePoint, quick_safe_point};
use kangentic_retrieval_index::worker::calls::{CallTimeout, call};
use kangentic_retrieval_worker::worker::requests::{ReadToolResultsWritten, RunTranscriptRef};
use kangentic_shared_domain::agent::account_display_name;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::{
    is_command_terminal_session, is_design_agent_session, is_workflow_agent_session,
};
use kangentic_shared_types::{EventType, Session, SessionEvent, SessionStatus, ipc};
use kangentic_transition_engine::spawn::spawn_progress::SpawnPhase;
use serde_json::json;

use super::AccountMessages;
use super::parts::AgentMove;
use crate::app::Failure;
use crate::sessions::session_reconcile::RestartRequest;

/// How long a look at a transcript may take.
const TOOL_RESULTS_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// The last tool call of a session that ended, while nothing of its agent's started since.
#[derive(Debug, Clone)]
pub(super) struct ToolEnd {
    tool_use_id: String,
    ended_at: i64,
}

fn short(id: &str) -> &str {
    js::first_units(id, 8)
}

/// One line for each session that started again on another account. It has only ids, never an email.
pub(super) fn log_restart(
    cause: &str,
    session_id: &str,
    from: Option<&str>,
    to: &str,
    has_moved: bool,
) {
    let what = if has_moved {
        "restarted"
    } else {
        "could not restart"
    };
    let (session, from) = (short(session_id), from.unwrap_or("none"));
    tracing::info!("[ACCOUNTS] {cause} {what} session {session} from account {from} to {to}");
}

impl AccountMessages {
    /// A task's session that runs, which a Command Terminal's is not.
    pub(super) fn live_session_of(&self, task_id: &str) -> Option<Session> {
        self.parts.sessions.list().into_iter().find(|session| {
            session.task_id == task_id
                && session.transient != Some(true)
                && session.status == SessionStatus::Running
        })
    }

    fn live_account_of(&self, task_id: &str) -> Option<String> {
        self.live_session_of(task_id)?.account_id
    }

    /// How a session is told that it changed accounts. An agent that takes text as it starts hears the account's
    /// name there. Any other finds the notice, without a name, before the prompt that it gets anyway.
    fn move_delivery(
        &self,
        session_id: &str,
        account_id: &str,
        prompt: Option<&str>,
    ) -> Result<AccountMoveDelivery, Failure> {
        let agent = self.parts.sessions.agent_name(session_id);
        let account = self.outside.account(account_id)?;
        let agent = agent.filter(|agent| !agent.is_empty());
        let takes_context = agent
            .and_then(|agent| self.outside.agents.get(&agent))
            .is_some_and(|agent| agent.delivers_session_start_context);
        let name = account.as_ref().and_then(account_display_name);
        Ok(account_move_delivery(takes_context, name, prompt))
    }

    /// The work, whose lines go to the log of the project rather than to that of the open one.
    pub(super) async fn in_project_log<Answer>(
        &self,
        project_id: &str,
        work: impl Future<Output = Result<Answer, Failure>>,
    ) -> Result<Answer, Failure> {
        match self.parts.repos.projects.get(project_id)? {
            Some(project) => {
                let project = ProjectLogTarget::new(&project.name, Some(&project.path));
                with_project_log(project, work).await
            }
            None => work.await,
        }
    }

    /// Writes one line to the log of the project rather than to that of the open one.
    pub(super) fn log_for_project(&self, project_id: &str, line: &str) {
        // Without an answer about the project the line goes to the log of the open one, which beats losing it.
        let project = self.parts.repos.projects.get(project_id).ok().flatten();
        match project {
            Some(project) => {
                let project = ProjectLogTarget::new(&project.name, Some(&project.path));
                run_with_project_log(project, || tracing::info!("{line}"));
            }
            None => tracing::info!("{line}"),
        }
    }

    /// Starts a task's session again on the account, with its conversation. False when that did not happen.
    pub(super) async fn restart_task_on(
        &self,
        session: &SessionToRestart,
        account_id: &str,
        prompt: Option<&str>,
    ) -> Result<bool, Failure> {
        let _held = self.parts.locks.lock(&session.task_id).await;
        self.restart_task_in_lock(session, account_id, prompt).await
    }

    fn task_session_id(&self, session: &SessionToRestart) -> Result<Option<String>, Failure> {
        let repos = self.parts.repos.of(Some(&session.project_id))?;
        let task = repos.tasks().get_by_id(&session.task_id)?;
        Ok(task.and_then(|task| task.session_id))
    }

    /// The same for a caller that has the task's lock.
    async fn restart_task_in_lock(
        &self,
        session: &SessionToRestart,
        account_id: &str,
        prompt: Option<&str>,
    ) -> Result<bool, Failure> {
        let parts = &self.parts;
        let SessionToRestart {
            session_id,
            task_id,
            project_id,
        } = session;
        // It was decided before the lock was taken, and a move or a restart may have replaced the session since.
        let task = parts
            .repos
            .of(Some(project_id))?
            .tasks()
            .get_by_id(task_id)?;
        let project = parts.repos.projects.get(project_id)?;
        let project_path = project.map(|project| project.path);
        let (Some(task), Some(project_path)) = (task, project_path.filter(|path| !path.is_empty()))
        else {
            return Ok(false);
        };
        if task.session_id.as_ref() != Some(session_id) {
            // Whoever replaced it may have put the task on this account already.
            return Ok(self.live_account_of(task_id).as_deref() == Some(account_id));
        }
        let delivery = self.move_delivery(session_id, account_id, prompt)?;
        let request = RestartRequest {
            phase: SpawnPhase::SwitchingAccount,
            resume_prompt: delivery.prompt,
            account_id: Some(account_id.to_owned()),
            session_start_context: delivery.session_start_context,
        };
        // A column's message can wait for the turn of this session that answers its recap. It then waits for the
        // same turn of the session that comes after. The task's row says which one that is, also when it is queued.
        let restart = async || {
            let restart = parts
                .task_restarts
                .restart(project_id, &project_path, task_id, request);
            Ok(restart.await)
        };
        let replacement = || self.task_session_id(session);
        let restart = parts
            .recaps
            .carry_across(session_id, restart, replacement)
            .await?;
        // The board has the id from before the pause.
        self.push(ipc::TASK_SESSION_RESYNC, vec![json!(project_id)])?;
        if let SettingsRestart::Declined(reason) = restart {
            let task = short(task_id);
            tracing::warn!("[ACCOUNTS] Could not restart task {task} on another account: {reason}");
            return Ok(false);
        }
        let replacement = self.task_session_id(session)?.filter(|id| !id.is_empty());
        // An idle session takes no turn, so what waits for the recap goes on now. An empty prompt starts it idle too.
        if let Some(replacement) = replacement.filter(|_| prompt.is_none_or(str::is_empty)) {
            parts.recaps.forget(&replacement, true);
        }
        let now = self.outside.clock.now_ms();
        self.moved_tasks.borrow_mut().insert(task_id.clone(), now);
        // When the account is not usable the session comes back on the agent's own login.
        if self.live_account_of(task_id).as_deref() != Some(account_id) {
            let task = short(task_id);
            tracing::warn!(
                "[ACCOUNTS] Task {task} restarted, but not on the account it was moved to"
            );
            return Ok(false);
        }
        Ok(true)
    }

    pub(super) fn running_session_of(&self, session: &Session) -> Option<RunningSession> {
        let agent = self.parts.sessions.agent_name(&session.id);
        let agent = agent.filter(|agent| !agent.is_empty())?;
        // No task is started again for a Design agent. The next one starts on the new account.
        if session.status != SessionStatus::Running || is_design_agent_session(session) {
            return None;
        }
        let kind = if is_command_terminal_session(session) {
            RunningSessionKind::CommandTerminal
        } else if is_workflow_agent_session(session) {
            RunningSessionKind::Workflow
        } else {
            RunningSessionKind::Task
        };
        let workflow_id = session.workflow_id.clone().flatten();
        Some(RunningSession {
            session_id: session.id.clone(),
            kind,
            project_id: session.project_id.clone(),
            owner_id: workflow_id.unwrap_or_else(|| session.task_id.clone()),
            agent,
            account_id: session.account_id.clone(),
        })
    }

    /// Follows the tool calls of the session's own agent, not of those it started.
    pub(super) fn note_tool_calls(&self, session_id: &str, event: &SessionEvent) {
        if event.subagent_id.as_ref().is_some_and(|id| !id.is_empty()) {
            return;
        }
        let Some(kind) = event.r#type.known() else {
            return;
        };
        match kind {
            EventType::ToolEnd => match event.tool_id.as_ref().filter(|id| !id.is_empty()) {
                Some(tool_use_id) => {
                    let ended = ToolEnd {
                        tool_use_id: tool_use_id.clone(),
                        ended_at: self.outside.clock.now_ms(),
                    };
                    self.last_tool_end
                        .borrow_mut()
                        .insert(session_id.to_owned(), ended);
                    self.mover.note_tool_ended(session_id);
                }
                // Without an id nobody can look for its result, so the session moves when its turn ends.
                None => drop(self.last_tool_end.borrow_mut().remove(session_id)),
            },
            EventType::ToolStart | EventType::Prompt | EventType::Idle => {
                self.last_tool_end.borrow_mut().remove(session_id);
                self.mover.drop_rechecks(session_id);
            }
            _ => {}
        }
    }

    fn last_tool_use(&self, session_id: &str) -> Option<String> {
        let ended = self.last_tool_end.borrow();
        Some(ended.get(session_id)?.tool_use_id.clone())
    }

    /// The call the session is after, for as long as [`BETWEEN_TOOLS_SAFE_FOR`]. Later the agent may ask its model
    /// for more already, and a restart would throw that away.
    fn fresh_tool_end(&self, session_id: &str) -> Option<String> {
        let ended = self.last_tool_end.borrow();
        let ended = ended.get(session_id)?;
        let age = self.outside.clock.now_ms() - ended.ended_at;
        let is_fresh =
            u128::try_from(age).map_or(true, |age| age <= BETWEEN_TOOLS_SAFE_FOR.as_millis());
        is_fresh.then(|| ended.tool_use_id.clone())
    }

    fn quick_safe_point(&self, session_id: &str) -> Option<QuickSafePoint> {
        quick_safe_point(&*self.parts.sessions, session_id)
    }

    /// Whether the session is still where it was found, between two tools after the same call.
    fn still_at(&self, session_id: &str, point: SafePoint, tool_use_id: Option<&str>) -> bool {
        let quick = self.quick_safe_point(session_id);
        match point {
            SafePoint::Idle => quick == Some(QuickSafePoint::Idle),
            SafePoint::BetweenTools => {
                quick == Some(QuickSafePoint::MidTurn)
                    && tool_use_id.is_some()
                    && self.fresh_tool_end(session_id).as_deref() == tool_use_id
            }
        }
    }

    /// Whether the session can be started again now. While its agent works, its transcript has to hold the results
    /// of the last calls, which come a moment after the calls end. An agent that cannot say moves when its turn ends.
    pub(super) async fn safe_point(&self, session_id: &str) -> Option<SafePoint> {
        if self.quick_safe_point(session_id)? == QuickSafePoint::Idle {
            return Some(SafePoint::Idle);
        }
        let tool_use_id = self.fresh_tool_end(session_id)?;
        // What is written stays written.
        if self.results_written.borrow().get(session_id) == Some(&tool_use_id) {
            return Some(SafePoint::BetweenTools);
        }
        let sessions = &self.parts.sessions;
        let session = sessions.get(session_id)?;
        let agent_name = sessions.agent_name(session_id)?;
        if !self.outside.agents.get(&agent_name)?.tells_written_results {
            return None;
        }
        let request = ReadToolResultsWritten {
            run: RunTranscriptRef {
                agent_name,
                // The worker finds the transcript by the id of the conversation.
                transcript_path: None,
                agent_session_id: session.agent_session_id,
                cwd: Some(session.cwd),
                cli_target: sessions.cli_target(session_id),
            },
            tool_use_id: tool_use_id.clone(),
        };
        let timeout = CallTimeout::After(TOOL_RESULTS_READ_TIMEOUT);
        // A transcript that was not read is no safe point. The next tool, or the turn's end, asks again.
        let written = call(&*self.parts.retrieval, &request, timeout).await.ok()?;
        if written != Some(true)
            || !self.still_at(session_id, SafePoint::BetweenTools, Some(&tool_use_id))
        {
            return None;
        }
        let mut results_written = self.results_written.borrow_mut();
        results_written.insert(session_id.to_owned(), tool_use_id);
        Some(SafePoint::BetweenTools)
    }

    /// Starts a session of any kind again on the account.
    pub(super) async fn restart_on(
        self: &Rc<Self>,
        running: &RunningSession,
        account_id: &str,
        point: SafePoint,
    ) -> Result<RestartOutcome, Failure> {
        let session_id = &running.session_id;
        // One that is stopped between two tools is told to go on. One whose turn was over hears nothing.
        let prompt = (point == SafePoint::BetweenTools).then_some(CONTINUE_PROMPT);
        let tool_use_id = self.last_tool_use(session_id);
        let outcome = if running.kind == RunningSessionKind::Task {
            let _held = self.parts.locks.lock(&running.owner_id).await;
            if self.still_at(session_id, point, tool_use_id.as_deref()) {
                let session = SessionToRestart {
                    session_id: session_id.clone(),
                    task_id: running.owner_id.clone(),
                    project_id: running.project_id.clone(),
                };
                let has_moved = self
                    .restart_task_in_lock(&session, account_id, prompt)
                    .await?;
                if has_moved {
                    RestartOutcome::Moved
                } else {
                    RestartOutcome::Failed
                }
            } else {
                RestartOutcome::Deferred
            }
        } else {
            let delivery = self.move_delivery(session_id, account_id, prompt)?;
            let (app, session) = (self.clone(), session_id.clone());
            let to = AgentMove {
                account_id: account_id.to_owned(),
                prompt: delivery.prompt,
                still_safe: Rc::new(move || app.still_at(&session, point, tool_use_id.as_deref())),
                session_start_context: delivery.session_start_context,
            };
            let restarts = &self.parts.agent_restarts;
            if running.kind == RunningSessionKind::CommandTerminal {
                restarts.command_terminal(session_id, to).await?
            } else {
                restarts.workflow_agent(&running.owner_id, to).await?
            }
        };
        if outcome != RestartOutcome::Deferred {
            let cause = format!("move of a {}", running.kind);
            let has_moved = outcome == RestartOutcome::Moved;
            log_restart(
                &cause,
                session_id,
                running.account_id.as_deref(),
                account_id,
                has_moved,
            );
        }
        Ok(outcome)
    }
}
