//! Connects this crate with the workflows of `kangentic-workflows`, in both directions. Nothing here decides.

use std::collections::HashMap;
use std::fmt;
use std::pin::pin;
use std::rc::Rc;

use futures_util::future::{Either, LocalBoxFuture, select};
use indexmap::IndexMap;
use kangentic_agent_common::agent::prompt::agent_reply::AgentReply;
use kangentic_db_repositories::AutomationRunRepository;
use kangentic_shared_domain::workflows::Route;
use kangentic_shared_types::{
    ActivityState, AppConfig, AutoCommandMode, AutomationTrigger, ColumnAutomation, SessionResumer,
    Swimlane, Task,
};
use kangentic_workflows::agent::agent_app::Settings;
use kangentic_workflows::app::{AutomationRules, Deliveries};
use kangentic_workflows::turn::turn_app::{
    ConditionAnswer as StepAnswer, ConditionAnswers as StepAnswers, ConditionGap,
    ConditionGapCause, EndedTaskTurn, Judge, MovedMessage, Nudge, Nudges, Replies, StepQuestions,
    UndeliveredNudge, UnreadReply,
};
use kangentic_workflows::{
    HeldMove, RecoveryTarget, RowConditionAnswer, RowMove, StepInput, StepOutcome, WorkflowError,
    WorkflowStepResult, Workflows,
};
use tokio_util::sync::CancellationToken;

use crate::app::Failure;
use crate::automation_agent::AutomationAgentGapCause;
use crate::conditions::condition_check::{
    ConditionCheckCall, ConditionCheckGapCause, ConditionCheckJob, ConditionCheckLimits,
    ConditionChecks,
};
use crate::conditions::condition_prompt::{
    ConditionAnswer, ConditionPromptInput, ConditionPromptRow,
};
use crate::held_messages::HeldMessages;
use crate::held_messages::move_message_outcome::MoveMessageOutcome;
use crate::runner::abort::{AbortController, AbortSignal, TokenOf};
use crate::runner::row_guards::{frequency_limit_reason, has_condition, has_final_line};
use crate::turn_end::move_target::resolve_move_target;
use crate::turn_end::turn_app::{AgentMessage, InjectionVerifiers};
use crate::turn_end::{
    AGENT_REPLY_TIMEOUT_MS, AgentMessages, MessageToSession, MoveFollowUp, MovesFromRows,
    TurnEndRunner, TurnEndWorkflow, TurnReader, TurnStep,
};

/// Runs work that takes a signal until it ends by itself. The signal follows the token.
async fn with_signal<Work: Future>(
    token: &CancellationToken,
    start: impl FnOnce(AbortSignal) -> Work,
) -> Work::Output {
    let controller = AbortController::new();
    if token.is_cancelled() {
        controller.abort();
    }
    let work = pin!(start(controller.signal().clone()));
    match select(pin!(token.cancelled()), work).await {
        Either::Left(((), work)) => {
            controller.abort();
            work.await
        }
        Either::Right((answer, _)) => answer,
    }
}

/// What the rows' conditions were answered, as a step takes it.
pub(crate) fn row_answers(
    answers: IndexMap<String, ConditionAnswer>,
) -> HashMap<String, RowConditionAnswer> {
    let answers = answers.into_iter().map(|(row_id, answer)| {
        let (met, reason) = (answer.met, answer.reason);
        (row_id, RowConditionAnswer { met, reason })
    });
    answers.collect()
}

/// The app's workflows, as an ended turn asks them.
#[derive(Debug, Clone)]
pub struct AppWorkflow(pub Rc<Workflows>);

impl TurnEndWorkflow for AppWorkflow {
    fn step_applies(&self, task: &Task, project_id: &str) -> bool {
        self.0.step_applies(task, project_id)
    }

    fn is_paused(&self, task: &Task, project_id: &str) -> bool {
        self.0.is_task_workflow_paused(task, project_id)
    }

    fn held_move_reason(&self, session_id: &str) -> Option<String> {
        self.0.held_move_reason(session_id)
    }

    fn run_step(&self, step: TurnStep) -> LocalBoxFuture<'static, Result<StepOutcome, Failure>> {
        let workflows = self.0.clone();
        Box::pin(async move {
            let stop = TokenOf::from(&step.signal);
            let answers = step.row_condition_answers.map(row_answers);
            let reply = step.agent_reply;
            let input = StepInput {
                turn: &step.turn,
                column_id: &step.column_id,
                signal: &stop.token,
                agent_reply: Box::pin(async { Ok(reply.await) }),
                accept_held: step.accept_held,
                released_move: step.released_move,
                row_condition_answers: answers.as_ref(),
            };
            Ok(workflows.run_step(input).await?)
        })
    }

    fn after_step(
        &self,
        target: &RecoveryTarget,
        result: &WorkflowStepResult,
        turn_started_at: Option<f64>,
        resumed_by: Option<SessionResumer>,
    ) {
        self.0
            .after_step(target, result, turn_started_at, resumed_by);
    }

    fn hold_row_move(&self, target: &RecoveryTarget, row_move: RowMove) {
        self.0.hold_row_move(target, row_move);
    }

    fn repeats_working_verdict(
        &self,
        task_id: &str,
        column_id: &str,
        final_line: Option<&str>,
    ) -> bool {
        self.0
            .repeats_working_verdict(task_id, column_id, final_line)
    }

    fn note_held_turn_drained(&self, target: &RecoveryTarget) {
        self.0.note_held_turn_drained(target);
    }

    fn resume_recovery(&self, target: &RecoveryTarget, resumed_by: SessionResumer) {
        self.0.resume_recovery(target, Some(resumed_by));
    }

    fn is_waiting_at_limit(&self, session_id: &str) -> bool {
        self.0.is_waiting_at_limit(session_id)
    }

    fn arm_recovery_on_idle(&self, session_id: &str) {
        self.0.arm_recovery_on_idle(session_id);
    }

    fn note_session_activity(&self, session_id: &str, activity: ActivityState) {
        self.0.note_session_activity(session_id, activity);
    }

    fn note_recovery_turn_ended(&self, session_id: &str) {
        self.0.note_recovery_turn_ended(session_id);
    }

    fn note_recovery_turn_failed(&self, session_id: &str) {
        self.0.note_recovery_turn_failed(session_id);
    }

    fn run_recovery_attempt(
        &self,
        task_id: &str,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (workflows, task_id, stop) =
            (self.0.clone(), task_id.to_owned(), TokenOf::from(signal));
        Box::pin(async move {
            workflows.run_recovery_attempt(&task_id, &stop.token).await;
            Ok(())
        })
    }

    fn note_recovery_attempt_dropped(&self, task_id: &str) {
        self.0.note_recovery_attempt_dropped(task_id);
    }

    fn held_move(&self, task_id: &str) -> Option<HeldMove> {
        self.0.recovery().held_move(task_id)
    }

    fn set_held_move(&self, task_id: &str, held: HeldMove) {
        self.0.recovery().set_held_move(task_id, held);
    }

    fn clear_held_move(&self, task_id: &str) {
        self.0.recovery().clear_held_move(task_id);
    }

    fn has_recovery(&self, task_id: &str) -> bool {
        self.0.recovery().entry(task_id).is_some()
    }
}

/// Tells the workflows who runs their passes, and the passes who forgets a recovery. Neither keeps the other.
pub fn connect_workflows(workflows: &Rc<Workflows>, runner: &Rc<TurnEndRunner>) {
    let attempts = Rc::downgrade(runner);
    workflows.set_attempt_runner(Some(Rc::new(move |project_id, task_id, session_id| {
        if let Some(runner) = attempts.upgrade() {
            runner.attempt_recovery(project_id, task_id, session_id);
        }
    })));
    let catch_ups = Rc::downgrade(runner);
    workflows.set_catch_up(Some(Rc::new(move |resumed| {
        if let Some(runner) = catch_ups.upgrade() {
            runner.catch_up_soon(resumed);
        }
    })));
    let recoveries = Rc::downgrade(workflows);
    runner.passes().set_forget_recovery(Rc::new(move |task_id| {
        if let Some(workflows) = recoveries.upgrade() {
            workflows.recovery().forget(task_id);
        }
    }));
}

/// The rules of this crate, as the workflows ask them.
#[derive(Debug, Clone, Copy)]
pub struct RowRules;

impl AutomationRules for RowRules {
    fn has_final_line(&self, row: &ColumnAutomation) -> bool {
        has_final_line(row)
    }

    fn has_condition(&self, row: &ColumnAutomation) -> bool {
        has_condition(row)
    }

    fn is_frequency_spent(
        &self,
        row: &ColumnAutomation,
        runs: &AutomationRunRepository<'_>,
        task_id: &str,
    ) -> Result<bool, WorkflowError> {
        Ok(frequency_limit_reason(row, runs, task_id)?.is_some())
    }

    fn resolve_move_target(
        &self,
        columns: &[Swimlane],
        from_column_id: &str,
        requested: Option<&str>,
        route: Option<Route<'_>>,
    ) -> Result<Swimlane, String> {
        resolve_move_target(columns, from_column_id, requested, route)
    }
}

/// The Automation agent, with the settings of the project it is asked for: `conditionCheckDeps`.
#[derive(Clone)]
pub struct StepJudge {
    pub checks: ConditionChecks,
    pub settings: Rc<dyn Settings>,
}

impl StepJudge {
    /// The settings of the project in this folder, and the app's own without one.
    fn config(&self, project_path: Option<&str>) -> Rc<AppConfig> {
        match project_path.filter(|path| !path.is_empty()) {
            Some(path) => self.settings.effective(path),
            None => self.settings.global(),
        }
    }
}

impl Judge for StepJudge {
    fn gap<'a>(
        &'a self,
        project_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Option<ConditionGapCause>> {
        let config = self.config(project_path);
        Box::pin(async move {
            let gap = self.checks.gap(&config).await?;
            Some(match gap.cause {
                AutomationAgentGapCause::Unavailable => ConditionGapCause::Unavailable,
                AutomationAgentGapCause::Failed => ConditionGapCause::Failed,
            })
        })
    }

    fn check<'a>(
        &'a self,
        questions: StepQuestions<'a>,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, Result<StepAnswers, ConditionGap>> {
        let config = self.config(questions.project_path);
        let rows = questions.rows.iter().map(|row| ConditionPromptRow {
            automation_id: row.automation_id.clone(),
            name: row.name.clone(),
            condition: row.condition.clone(),
        });
        let input = ConditionPromptInput {
            task: questions.task.into(),
            column: questions.column.name.clone(),
            trigger: AutomationTrigger::TurnEnd,
            r#move: None,
            agent_reply: questions.agent_reply.map(str::to_owned),
            rows: rows.collect(),
        };
        let call = ConditionCheckCall {
            project_id: Some(questions.project_id.to_owned()),
            task_id: Some(questions.task.id.clone()),
            swimlane_id: Some(questions.column.id.clone()),
            job: ConditionCheckJob::WorkflowStep,
        };
        Box::pin(with_signal(signal, move |signal| async move {
            let limits = ConditionCheckLimits {
                signal: Some(signal),
                timeout_ms: None,
            };
            match self.checks.check(config, input, limits, call).await {
                Ok(outcome) => {
                    let answers = outcome.answers.into_iter().map(|(row_id, answer)| {
                        let answer = StepAnswer {
                            met: answer.met,
                            reason: answer.reason,
                            call_id: answer.call_id,
                        };
                        (row_id, answer)
                    });
                    Ok(StepAnswers {
                        answers: answers.collect(),
                        call_id: outcome.call_id,
                    })
                }
                Err(gap) => Err(ConditionGap {
                    reason: gap.reason,
                    cause: match gap.cause {
                        ConditionCheckGapCause::Unavailable => ConditionGapCause::Unavailable,
                        ConditionCheckGapCause::Failed => ConditionGapCause::Failed,
                        ConditionCheckGapCause::Stopped => ConditionGapCause::Stopped,
                    },
                    call_id: gap.call_id,
                }),
            }
        }))
    }
}

impl fmt::Debug for StepJudge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("StepJudge").finish_non_exhaustive()
    }
}

impl Replies for TurnReader {
    fn final_reply<'a>(
        &'a self,
        turn: &'a EndedTaskTurn,
    ) -> LocalBoxFuture<'a, Result<Option<AgentReply>, UnreadReply>> {
        Box::pin(async move {
            let reply = self.final_reply(&turn.into(), AGENT_REPLY_TIMEOUT_MS).await;
            reply.map_err(|_| UnreadReply)
        })
    }
}

/// The messages that help a stopped task on.
#[derive(Clone)]
pub struct RecoveryMessages {
    pub moves: Rc<MovesFromRows>,
    pub verifiers: Rc<dyn InjectionVerifiers>,
}

impl RecoveryMessages {
    fn messages(&self) -> &Rc<AgentMessages> {
        &self.moves.parts.held.parts.messages
    }
}

impl Nudges for RecoveryMessages {
    fn deliver<'a>(
        &'a self,
        nudge: Nudge<'a>,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, Result<(), UndeliveredNudge>> {
        let verifier = self
            .verifiers
            .for_agent(nudge.project_id, nudge.agent, nudge.task_id);
        let message = AgentMessage {
            task_id: nudge.task_id.to_owned(),
            session_id: nudge.session_id.to_owned(),
            message: nudge.message.to_owned(),
            mode: AutoCommandMode::Immediate,
            verifier,
            freshly_spawned: false,
        };
        Box::pin(with_signal(signal, move |signal| async move {
            let message = MessageToSession {
                message,
                signal,
                accept_held: true,
                idle_without_quiet_ms: Some(nudge.quiet_give_up_ms),
            };
            let delivered = self.moves.deliver_to_session(message).await;
            delivered.map_err(|error| {
                let errors = &self.messages().parts.paste_errors;
                if errors.reached_permission_prompt(&*error) {
                    UndeliveredNudge::ReachedPermissionPrompt
                } else {
                    UndeliveredNudge::Failed(error.to_string())
                }
            })
        }))
    }

    fn take_moved_message(&self, task_id: &str) -> Option<Box<dyn MovedMessage>> {
        let follow_up = self.messages().parts.passes.take_follow_up(task_id)?;
        Some(Box::new(TakenMessage {
            follow_up,
            held: self.moves.parts.held.clone(),
        }))
    }
}

impl fmt::Debug for RecoveryMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecoveryMessages")
            .finish_non_exhaustive()
    }
}

/// A moved task's message that recovery took.
struct TakenMessage {
    follow_up: MoveFollowUp,
    held: Rc<HeldMessages>,
}

impl MovedMessage for TakenMessage {
    fn text(&self) -> &str {
        &self.follow_up.message
    }

    fn superseded(&self) {
        (self.follow_up.report)(&MoveMessageOutcome::Superseded);
    }

    fn sent_by_recovery(&self) {
        (self.follow_up.report)(&MoveMessageOutcome::SentByRecovery);
    }

    fn hold(&self, project_id: &str, task_id: &str) -> Result<(), String> {
        let message = &self.follow_up.message;
        let outcome = self.held.hold_move_message(project_id, task_id, message);
        (self.follow_up.report)(&outcome);
        match outcome {
            MoveMessageOutcome::NotHeld { reason } => Err(reason),
            _ => Ok(()),
        }
    }
}

/// What is about to reach a task's agent.
#[derive(Clone)]
pub struct AgentDeliveries {
    pub messages: Rc<AgentMessages>,
    /// `taskId in getInFlightSpawnProgress()`
    pub is_starting: Rc<dyn Fn(&str) -> bool>,
}

impl Deliveries for AgentDeliveries {
    fn has_turn_end_group(&self, task_id: &str) -> bool {
        self.messages.parts.passes.has_group(task_id)
    }

    fn has_move_follow_up(&self, task_id: &str) -> bool {
        self.messages.parts.passes.has_follow_up(task_id)
    }

    fn has_pending_message(&self, task_id: &str) -> bool {
        self.messages.parts.passes.has_delivery(task_id)
    }

    fn has_pending_submit(&self, task_id: &str) -> bool {
        self.messages.parts.keys.has_pending(task_id)
    }

    fn is_starting(&self, task_id: &str) -> bool {
        (self.is_starting)(task_id)
    }

    fn supersede_turn_end_work(&self, task_id: &str) {
        self.messages.parts.passes.supersede(task_id, false);
    }
}

impl fmt::Debug for AgentDeliveries {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentDeliveries")
            .finish_non_exhaustive()
    }
}
