//! What the turn-end runner asks of the rest of the app.

use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_shared_content::automations::final_line_match::UserMessageRead;
use kangentic_shared_types::{
    ActivityState, AutomationTrigger, ColumnAutomation, NotificationInput, SessionEvent, Swimlane, Task,
};

use crate::abort::AbortSignal;
use crate::adapter::{Call, MessageDelivery, MoveRequest, OnProgress};
use crate::app::Failure;
use crate::condition_check::ConditionCheckOutcome;
use crate::condition_prompt::{ConditionAnswer, ConditionPromptRow};
use crate::runner::AutomationRunSummary;
use crate::turn_app::AgentSessions;

/// `sessionManager`, for what it knows of a session's turns.
pub trait TurnSessions: AgentSessions {
    /// `currentWorkSerial`. `None` for a session that is gone.
    fn current_work_serial(&self, session_id: &str) -> Option<f64>;

    /// `isLatestTurn`: no turn of the session began after this one.
    fn is_latest_turn(&self, session_id: &str, work_serial: f64) -> bool;

    /// `getActivityCache()[sessionId]`
    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    /// `isTurnSettled`: the session is idle, or, with `accept_held`, only its background work holds its turn.
    fn is_turn_settled(&self, session_id: &str, accept_held: bool) -> bool;

    /// `isInternalAgentEvent`: the event is of an agent that the session started.
    fn is_internal_event(&self, session_id: &str, event: &SessionEvent) -> bool;

    /// `hadLeftPlanModeBy`, at a time in milliseconds since 1970.
    fn had_left_plan_mode_by(&self, session_id: &str, at_ms: f64) -> bool;

    /// `isSessionInOwnCall`: the session moves its own task right now.
    fn is_in_own_call(&self, session_id: &str) -> bool;
}

/// The task whose rows run, in its column.
#[derive(Debug, Clone)]
pub struct EngineSubject {
    pub project_id: String,
    pub project_path: Option<String>,
    pub task: Rc<Task>,
    pub column: Rc<Swimlane>,
}

/// Conditions to ask about a turn that ended.
#[derive(Debug, Clone)]
pub struct EngineCheck {
    pub subject: EngineSubject,
    pub rows: Vec<ColumnAutomation>,
    /// Asked along with the conditions of the rows.
    pub extra: Vec<ConditionPromptRow>,
    pub agent_reply: Option<String>,
    pub signal: AbortSignal,
}

/// The rows to run for a turn that ended.
pub struct EngineRun {
    pub subject: EngineSubject,
    pub signal: AbortSignal,
    /// `onlyIds`
    pub only_ids: HashSet<String>,
    pub agent_reply: Option<String>,
    /// `None` when no row looks at it, as for the next.
    pub user_message: Option<UserMessageRead>,
    pub reports_user_messages: Option<bool>,
    pub condition_answers: IndexMap<String, ConditionAnswer>,
    pub condition_unavailable_reason: Option<String>,
    pub condition_unavailable_call_id: Option<String>,
    pub deliver_to_agent: Call<MessageDelivery, Option<String>>,
    pub move_task: Call<MoveRequest, String>,
    pub show_notification: Rc<dyn Fn(NotificationInput) -> Result<(), Failure>>,
    pub on_progress: OnProgress,
    /// Why no row may move the task.
    pub hold_moves: Option<String>,
    pub release_held_moves: HashSet<String>,
}

impl fmt::Debug for EngineRun {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EngineRun")
            .field("subject", &self.subject)
            .field("only_ids", &self.only_ids)
            .finish_non_exhaustive()
    }
}

/// `createTransitionEngine(...)`, for the trigger `turn_end`.
pub trait ColumnEngine {
    /// `checkConditions(conditionCheckInput(...), { signal }, conditionCheckCall(...))`, with the variables of
    /// `resolveGroupTemplateVars`.
    fn check(&self, check: EngineCheck) -> LocalBoxFuture<'static, Result<ConditionCheckOutcome, Failure>>;

    /// `executeTransition`
    fn run(&self, run: EngineRun) -> LocalBoxFuture<'static, Result<AutomationRunSummary, Failure>>;
}

/// The small parts of the app around a turn that ended.
pub trait TurnEndHost {
    /// `projectRepo.getById(projectId)?.path`
    ///
    /// # Errors
    /// When the projects cannot be read.
    fn project_path(&self, project_id: &str) -> Result<Option<String>, Failure>;

    /// `planExitTargetFor`: the id of the column that a task in that column goes to when its plan is approved.
    ///
    /// # Errors
    /// When the board cannot be read.
    fn plan_exit_target(
        &self,
        project_id: &str,
        project_path: Option<&str>,
        task: &Task,
        from_swimlane_id: &str,
    ) -> Result<Option<String>, Failure>;

    /// `createProgressCallback`
    fn on_progress(&self, task_id: &str) -> OnProgress;

    /// `clearSpawnProgress`
    fn clear_progress(&self, task_id: &str);

    /// `reportAutomationFailures`
    fn report_failures(
        &self,
        summary: &AutomationRunSummary,
        task: &Task,
        project_id: &str,
        trigger: AutomationTrigger,
    );
}
