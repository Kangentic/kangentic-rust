//! What the check of a finished turn, and the help for a task that stopped, ask of the rest of the app. Like
//! [`crate::app`], one trait for each part.

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::agent::prompt::agent_reply::AgentReply;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_git_core::worktree::worktree_head::WorktreeWork;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{Swimlane, Task};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::error::Result;

/// A turn of a task's agent that is over: `TurnEndedPayload` of the session manager.
#[derive(Debug, Clone, PartialEq)]
pub struct EndedTaskTurn {
    pub session_id: String,
    pub task_id: String,
    pub project_id: String,
    pub agent_session_id: Option<String>,
    pub isolated_swimlane_id: Option<String>,
    pub turn_started_at: Option<f64>,
    /// Goes up with each turn, so a newer one shows.
    pub work_serial: f64,
    pub transcript_anchor: Option<TranscriptAnchor>,
}

/// One question for the Automation agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionQuestion {
    /// The key of its answer.
    pub automation_id: String,
    pub name: String,
    pub condition: String,
}

/// What the Automation agent is asked about a turn. The trigger is always `turn_end`, there is no move, and the
/// call is recorded as the job `workflow_step`.
#[derive(Debug, Clone, Copy)]
pub struct StepQuestions<'a> {
    pub project_id: &'a str,
    pub project_path: Option<&'a str>,
    pub task: &'a Task,
    pub column: &'a Swimlane,
    pub agent_reply: Option<&'a str>,
    pub rows: &'a [ConditionQuestion],
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionAnswer {
    pub met: bool,
    pub reason: Option<String>,
    /// The call that answered it, when that is not the call of the whole check.
    pub call_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionAnswers {
    pub answers: IndexMap<String, ConditionAnswer>,
    /// The call's row in the log of calls.
    pub call_id: Option<String>,
}

/// `ConditionCheckGapCause`: why there is no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConditionGapCause {
    /// Something a person has to set up.
    Unavailable,
    /// A later try may work.
    Failed,
    /// The caller stopped waiting.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionGap {
    pub reason: String,
    pub cause: ConditionGapCause,
    pub call_id: Option<String>,
}

/// The Automation agent, which judges prose: `checkAutomationConditions`, with the project's `conditionCheckDeps`.
pub trait Judge {
    /// `automationAgentGap`: what keeps the steps of a project from being judged, or `None` when an agent is ready.
    /// It starts no agent.
    fn gap<'a>(
        &'a self,
        project_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Option<ConditionGapCause>>;

    fn check<'a>(
        &'a self,
        questions: StepQuestions<'a>,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, std::result::Result<ConditionAnswers, ConditionGap>>;
}

/// A task that a workflow moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskMove<'a> {
    pub project_id: &'a str,
    pub project_path: Option<&'a str>,
    pub task_id: &'a str,
    pub to_swimlane_id: &'a str,
    pub origin: WorkflowMoveOrigin,
    /// Goes into the log of moves.
    pub reason: &'a str,
    /// The turn-end work of the column makes this move, so the move does not stop that work.
    pub from_turn_end_group: bool,
    /// `workflowSendBack`: the paused workflow that the task waits in again.
    pub sent_back_in: Option<&'a str>,
}

/// `handleTaskMove`
pub trait TaskMoves {
    /// Moves the task with all that follows: its agent, its worktree and the automations of both columns.
    fn move_task<'a>(&'a self, task_move: TaskMove<'a>) -> LocalBoxFuture<'a, Result<()>>;
}

pub trait Branches {
    /// `readWorktreeWork`: `None` when the worktree cannot be read.
    fn work<'a>(
        &'a self,
        worktree_path: &'a str,
        base_branch: &'a str,
    ) -> LocalBoxFuture<'a, Option<WorktreeWork>>;
}

/// The agent's conversation could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnreadReply;

pub trait Replies {
    /// `tryReadSessionFinalReply`: what the agent said last. `None` when it has said nothing.
    fn final_reply<'a>(
        &'a self,
        turn: &'a EndedTaskTurn,
    ) -> LocalBoxFuture<'a, std::result::Result<Option<AgentReply>, UnreadReply>>;
}

/// A message that gets an agent going again. It goes at once, to an agent that is idle or that only its
/// background work holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Nudge<'a> {
    pub project_id: &'a str,
    pub task_id: &'a str,
    pub session_id: &'a str,
    pub message: &'a str,
    /// Its adapter knows how to see that the message went in: `resolveInjectionVerifier`.
    pub agent: Option<&'a str>,
    /// `idleWithoutQuietMs`: how long to wait for the terminal of an idle agent to go quiet.
    pub quiet_give_up_ms: f64,
}

/// Why a nudge did not go in.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UndeliveredNudge {
    /// `KeysReachedPermissionPromptError`: the keys may have answered it.
    #[error("the keys reached a permission prompt")]
    ReachedPermissionPrompt,
    #[error("{0}")]
    Failed(String),
}

/// A message that follows a moved task, taken from the work that was going to deliver it.
pub trait MovedMessage {
    fn text(&self) -> &str;

    /// The task moved on, so the message is not sent.
    fn superseded(&self);

    /// The recovery sent it in place of a nudge.
    fn sent_by_recovery(&self);

    /// `holdMoveMessage`: keeps it for the task's next agent, and says so in the log of runs.
    ///
    /// # Errors
    /// Why it is not kept.
    fn hold(&self, project_id: &str, task_id: &str) -> std::result::Result<(), String>;
}

pub trait Nudges {
    /// `deliverMessageToSession`. It ends early when `signal` is cancelled.
    fn deliver<'a>(
        &'a self,
        nudge: Nudge<'a>,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, std::result::Result<(), UndeliveredNudge>>;

    /// `takeMoveFollowUpMessage`
    fn take_moved_message(&self, task_id: &str) -> Option<Box<dyn MovedMessage>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskNoticeKind {
    Stalled,
    Waiting,
}

/// A task that waits for the user, for a notice on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskNotice {
    pub project_id: String,
    pub task_id: String,
    /// The session that waits, for [`TaskNoticeKind::Waiting`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub kind: TaskNoticeKind,
    pub reason: String,
}

/// The same for the paired phones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneTaskNotice {
    pub project_id: String,
    pub task_id: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_session_id: Option<String>,
}

/// `hungTurn` of an adapter: when a busy agent that writes nothing counts as hung.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HungTurn {
    pub quiet_limit_ms: f64,
    /// What its CLI takes as an interrupt of a busy turn.
    pub interrupt_keys: String,
}
