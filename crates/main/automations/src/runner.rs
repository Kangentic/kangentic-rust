//! `automation-runner.ts`: runs the rows of one trigger of a column, in their order.

pub(super) mod abort;
pub(super) mod errors;
pub(super) mod interpolate;
pub(super) mod reports;
pub mod row_guards;
pub(super) mod run_outcome;
pub(super) mod started;
pub(super) mod stopped_mark;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::pin::pin;
use std::rc::Rc;

use futures_util::future::{Either, LocalBoxFuture, select};
use indexmap::IndexMap;
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    AutomationRunRepository, RepositoryError, RunFinalLineAnswer, StartRunInput,
};
use kangentic_i18n::Locale;
use kangentic_shared_content::automations::final_line_match::{
    FinalLineMatch, UserMessageRead, match_final_line, match_user_message,
};
use kangentic_shared_content::automations::manifest::{
    AutomationColumnFacts, AutomationRunnability, EXIT_GROUP_BUDGET_MS, can_column_run,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutomationRunStatus, AutomationTrigger, AutomationType, ColumnAutomation, Number, OrUnknown,
    TextMatchSource,
};
use kangentic_workflows::app::Databases;
use serde::Serialize;
use tokio::sync::oneshot;

use crate::adapters::adapter::{AutomationAdapter, AutomationContext, PendingPrompt, RunContext};
use crate::adapters::registry::AutomationRegistry;
use crate::app::{Failure, PasteErrors, Reports};
use crate::conditions::condition_check::ConditionCheckLimits;
use crate::conditions::condition_prompt::ConditionAnswer;
use crate::held_messages::sent_message_runs::SentMessageRuns;
use crate::runner::abort::{AbortController, AbortReason, AbortSignal};
use crate::runner::errors::{AutomationError, thrown};
use crate::runner::interpolate::{interpolate_automation_config, interpolate_text_match};
use crate::runner::row_guards::{
    filled, final_line_of, frequency_limit_reason, has_condition, row_matches_task_filter,
    text_match_source_of,
};
use crate::runner::started::timer_delay;

pub const SENT_WITH_THE_MOVE: &str = "Sent with the move.";
pub const TEXT_MATCH_NO_TURN_REASON: &str = "A text match is checked only at an agent turn end.";
pub const AGENT_PAUSED_REASON: &str =
    "The agent is paused. This row runs if the agent is resumed in this column.";
/// How long a group waits for its conditions, in milliseconds.
pub const CONDITION_CHECK_WAIT_MS: f64 = 60_000.0;
const SUPERSEDED: &str = "The move was superseded.";
const SOURCE: &str = "automation_runner";

/// What came of one row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRunOutcome {
    pub run_id: String,
    pub automation_id: String,
    pub name: String,
    pub r#type: OrUnknown<AutomationType>,
    pub column_name: String,
    pub status: AutomationRunStatus,
    pub detail: String,
}

/// What came of a group.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRunSummary {
    pub outcomes: Vec<AutomationRunOutcome>,
    /// Those of [`outcomes`](Self::outcomes) that failed.
    pub failures: Vec<AutomationRunOutcome>,
    pub started_agent: bool,
    /// A row moved the task, so no row after it ran.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ended_group: bool,
    /// The row whose move was held back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_move_row_id: Option<String>,
}

/// What a start of the agent says to the rows that follow.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentStartReport {
    /// Why no row may message the agent.
    pub withhold_messages: Option<String>,
}

/// Why conditions were not checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionsUnchecked {
    pub reason: String,
    pub call_id: Option<String>,
}

/// Each row's answer, by its id.
pub type ConditionCheckResult = Result<IndexMap<String, ConditionAnswer>, ConditionsUnchecked>;

/// Checks the conditions of some rows.
pub type CheckConditions = Rc<
    dyn Fn(
        Vec<ColumnAutomation>,
        ConditionCheckLimits,
    ) -> LocalBoxFuture<'static, Result<ConditionCheckResult, Failure>>,
>;

/// Starts the column's agent. It can open on the message it gets.
pub type StartAgent =
    Rc<dyn Fn(Option<PendingPrompt>) -> LocalBoxFuture<'static, Result<AgentStartReport, Failure>>>;

/// A condition that is no row's and is asked along with those of the group.
#[derive(Clone)]
pub struct JoinedCondition {
    pub row: ColumnAutomation,
    /// Hears the answer, or `None` when there was none.
    pub on_answer: Rc<dyn Fn(Option<ConditionAnswer>)>,
}

impl fmt::Debug for JoinedCondition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("JoinedCondition")
            .field("row", &self.row.id)
            .finish_non_exhaustive()
    }
}

/// A group to run.
pub struct RunAutomations {
    pub automations: Vec<ColumnAutomation>,
    pub context: Rc<AutomationContext>,
    /// Aborted when the move is superseded.
    pub signal: AbortSignal,
    pub start_agent: Option<StartAgent>,
    /// How long the whole group may take, in milliseconds. An exit has a limit without it.
    pub group_budget_ms: Option<f64>,
    /// The rows whose message went along with the move, with the id of the run of each.
    pub already_delivered: HashMap<String, String>,
    pub suppress_agent_messages: bool,
    pub agent_paused: bool,
    /// Why no row may message an agent that is about to end.
    pub agent_ending_reason: Option<String>,
    /// The answers that are known already.
    pub condition_answers: IndexMap<String, ConditionAnswer>,
    pub check_conditions: Option<CheckConditions>,
    pub join_condition: Option<JoinedCondition>,
    pub condition_unavailable_reason: Option<String>,
    pub condition_unavailable_call_id: Option<String>,
    /// `None` when no turn ended, and `Some(None)` for a turn whose message could not be read.
    pub agent_reply: Option<Option<String>>,
    pub user_message: Option<UserMessageRead>,
    /// `Some(false)` when the column's agent cannot tell what the user wrote.
    pub reports_user_messages: Option<bool>,
    /// Why no row may move the task.
    pub hold_moves: Option<String>,
    /// Rows that ran up to their move before, and go on from there.
    pub release_held_moves: HashSet<String>,
}

impl RunAutomations {
    /// A group with nothing but what every group has.
    #[must_use]
    pub fn new(
        automations: Vec<ColumnAutomation>,
        context: Rc<AutomationContext>,
        signal: AbortSignal,
    ) -> Self {
        Self {
            automations,
            context,
            signal,
            start_agent: None,
            group_budget_ms: None,
            already_delivered: HashMap::new(),
            suppress_agent_messages: false,
            agent_paused: false,
            agent_ending_reason: None,
            condition_answers: IndexMap::new(),
            check_conditions: None,
            join_condition: None,
            condition_unavailable_reason: None,
            condition_unavailable_call_id: None,
            agent_reply: None,
            user_message: None,
            reports_user_messages: None,
            hold_moves: None,
            release_held_moves: HashSet::new(),
        }
    }
}

impl fmt::Debug for RunAutomations {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows = self.automations.iter().map(|row| &row.id);
        formatter
            .debug_struct("RunAutomations")
            .field("automations", &rows.collect::<Vec<_>>())
            .field("context", &self.context)
            .finish_non_exhaustive()
    }
}

/// `conditionNotMetReason`
#[must_use]
pub fn condition_not_met_reason(answer: &ConditionAnswer) -> String {
    let reason = answer.reason.as_deref().filter(|reason| !reason.is_empty());
    reason.map_or_else(
        || "Condition not met.".to_owned(),
        |reason| format!("Condition not met: {reason}"),
    )
}

/// `textMatchNotMetReason`
#[must_use]
pub fn text_match_not_met_reason(found: &FinalLineMatch) -> String {
    format!("Text match not met: {}", found.reason)
}

/// Runs groups of rows.
#[derive(Clone)]
pub struct AutomationRunner {
    pub registry: Rc<AutomationRegistry>,
    pub databases: Rc<dyn Databases>,
    pub timers: Rc<Timers>,
    pub stamps: Rc<dyn Stamps>,
    pub sent_runs: Rc<SentMessageRuns>,
    pub paste_errors: Rc<dyn PasteErrors>,
    pub reports: Rc<dyn Reports>,
}

impl fmt::Debug for AutomationRunner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AutomationRunner")
            .field("registry", &self.registry)
            .finish_non_exhaustive()
    }
}

/// Whether the group has started the column's agent.
enum AgentState {
    Untouched,
    Started,
    /// Why it did not start.
    Failed(String),
}

/// What the group does after a row.
#[derive(PartialEq, Eq)]
enum Next {
    GoOn,
    End,
}

/// The run of one row: what its record says, beside the row itself.
struct Run<'a> {
    id: String,
    row: &'a ColumnAutomation,
    condition: Option<ConditionAnswer>,
    final_line: Option<FinalLineMatch>,
    background_call_id: Option<String>,
}

impl Run<'_> {
    fn as_input<'b>(&'b self, task_id: &'b str) -> StartRunInput<'b> {
        StartRunInput {
            id: &self.id,
            automation: self.row.into(),
            task_id,
            condition: self.condition.as_ref().map(Into::into),
            final_line: self.final_line.as_ref().map(|found| RunFinalLineAnswer {
                met: found.met,
                reason: &found.reason,
            }),
            background_call_id: self.background_call_id.as_deref(),
        }
    }
}

/// What the group knows about its conditions.
struct Conditions {
    answers: IndexMap<String, ConditionAnswer>,
    /// Why a row has no answer.
    unavailable: ConditionsUnchecked,
}

/// One group while it runs.
struct Group<'a> {
    runner: &'a AutomationRunner,
    options: &'a RunAutomations,
    /// How long the whole group may take, in milliseconds.
    budget_ms: Option<f64>,
    started_at: f64,
    agent: AgentState,
    /// Why no row may message the agent that the group started.
    withheld: Option<String>,
    summary: AutomationRunSummary,
}

impl AutomationRunner {
    /// `runAutomations`. A row that fails does not stop the next. Dropping the future stops the group, which
    /// nothing in the original can, so a caller that may stop waiting starts it as work of its own.
    ///
    /// # Errors
    /// What the group was called off with, and an error of the database.
    pub async fn run(&self, options: RunAutomations) -> Result<AutomationRunSummary, Failure> {
        let task = &options.context.task;
        let rows: Vec<&ColumnAutomation> = options
            .automations
            .iter()
            .filter(|row| row_matches_task_filter(row, task))
            .collect();
        if rows.is_empty() {
            return Ok(AutomationRunSummary::default());
        }
        #[expect(clippy::cast_precision_loss, reason = "a minute")]
        let exit_budget = EXIT_GROUP_BUDGET_MS as f64;
        let is_exit = options.context.trigger == AutomationTrigger::Exit;
        let group = Group {
            runner: self,
            budget_ms: options.group_budget_ms.or(is_exit.then_some(exit_budget)),
            started_at: self.timers.now_ms(),
            agent: AgentState::Untouched,
            withheld: None,
            summary: AutomationRunSummary::default(),
            options: &options,
        };
        group.run(rows).await
    }
}

/// Why no row may message the agent, whatever the row says.
fn agent_unavailable(options: &RunAutomations) -> Option<&str> {
    if options.agent_paused {
        return Some(AGENT_PAUSED_REASON);
    }
    filled(options.agent_ending_reason.as_deref())
}

impl Group<'_> {
    async fn run(mut self, rows: Vec<&ColumnAutomation>) -> Result<AutomationRunSummary, Failure> {
        let conditions = self.check_conditions(&rows).await?;
        for row in rows {
            if let Some(reason) = self.options.signal.reason() {
                return Err(thrown(reason));
            }
            if self.run_row(row, &conditions).await? == Next::End {
                break;
            }
        }
        Ok(self.summary)
    }

    fn adapter_of(&self, row: &ColumnAutomation) -> Option<Rc<dyn AutomationAdapter>> {
        self.runner.registry.of(&row.r#type).cloned()
    }

    fn can_run(&self, row: &ColumnAutomation, kind: AutomationType) -> AutomationRunnability {
        let column = &self.options.context.column;
        let facts = AutomationColumnFacts {
            auto_spawn: column.auto_spawn,
            role: column.role.as_ref().and_then(OrUnknown::known),
            reports_turn_end: None,
            reports_user_messages: self.options.reports_user_messages,
        };
        // A group is the rows of one trigger, so a row whose trigger the app does not know is in none.
        let trigger = row.trigger.known().unwrap_or(self.options.context.trigger);
        can_column_run(kind, &facts, trigger, Some(text_match_source_of(row)))
    }

    /// Asks about every condition the group needs, with one call.
    async fn check_conditions(&self, rows: &[&ColumnAutomation]) -> Result<Conditions, Failure> {
        let options = self.options;
        let mut conditions = Conditions {
            answers: options.condition_answers.clone(),
            unavailable: ConditionsUnchecked {
                reason: options
                    .condition_unavailable_reason
                    .clone()
                    .unwrap_or_else(|| "The condition was not checked.".to_owned()),
                call_id: options.condition_unavailable_call_id.clone(),
            },
        };
        let has_no_agent = agent_unavailable(options).is_some();
        let mut asked = Vec::new();
        for row in rows {
            let Some(adapter) = self.adapter_of(row) else {
                continue;
            };
            if has_condition(row)
                && !conditions.answers.contains_key(&row.id)
                && !(has_no_agent && adapter.manifest().needs_agent)
                && self.can_run(row, adapter.id()).is_ok()
                && self.spent_frequency(row)?.is_none()
            {
                asked.push((*row).clone());
            }
        }
        let joined = options.join_condition.as_ref().filter(|_| !has_no_agent);
        asked.extend(joined.map(|joined| joined.row.clone()));
        let mut joined_answer = None;
        if let Some(check) = options
            .check_conditions
            .as_ref()
            .filter(|_| !asked.is_empty())
        {
            let left = self.time_left();
            let limits = ConditionCheckLimits {
                signal: Some(options.signal.clone()),
                timeout_ms: Some(left.map_or(CONDITION_CHECK_WAIT_MS, |left| {
                    left.clamp(0.0, CONDITION_CHECK_WAIT_MS)
                })),
            };
            match check(asked, limits).await? {
                Ok(checked) => {
                    for (id, answer) in checked {
                        if joined.is_some_and(|joined| joined.row.id == id) {
                            joined_answer = Some(answer);
                        } else {
                            conditions.answers.insert(id, answer);
                        }
                    }
                }
                Err(unchecked) => conditions.unavailable = unchecked,
            }
        }
        if let Some(joined) = joined {
            (joined.on_answer)(joined_answer);
        }
        Ok(conditions)
    }

    /// The database is let go of again at once, because other threads wait for it.
    fn with_runs<T>(
        &self,
        work: impl FnOnce(&AutomationRunRepository<'_>) -> Result<T, RepositoryError>,
    ) -> Result<T, Failure> {
        let database = self
            .runner
            .databases
            .get(&self.options.context.project_id)?;
        Ok(work(&AutomationRunRepository::new(
            &database,
            &*self.runner.stamps,
        ))?)
    }

    fn spent_frequency(&self, row: &ColumnAutomation) -> Result<Option<String>, Failure> {
        self.with_runs(|runs| frequency_limit_reason(row, runs, &self.options.context.task.id))
    }

    /// What was heard of the run's message before the run was written down.
    fn apply_parked(&self, run: &Run<'_>) -> Result<(), Failure> {
        self.with_runs(|runs| {
            self.runner.sent_runs.apply_parked(runs, &run.id);
            Ok(())
        })
    }

    async fn run_row(
        &mut self,
        row: &ColumnAutomation,
        conditions: &Conditions,
    ) -> Result<Next, Failure> {
        let options = self.options;
        let delivered = options.already_delivered.get(&row.id);
        let mut run = Run {
            id: delivered
                .cloned()
                .unwrap_or_else(|| self.runner.stamps.new_id()),
            row,
            condition: None,
            final_line: None,
            background_call_id: None,
        };
        if delivered.is_some() {
            let input = run.as_input(&options.context.task.id);
            self.with_runs(|runs| runs.record_delivered_by_caller(&input, SENT_WITH_THE_MOVE))?;
            self.record(&run, AutomationRunStatus::Succeeded, SENT_WITH_THE_MOVE);
            self.apply_parked(&run)?;
            return Ok(Next::GoOn);
        }
        let Some(adapter) = self.adapter_of(row) else {
            let kind = row.r#type.as_str();
            let input = run.as_input(&options.context.task.id);
            let reason = format!("Kangentic does not know the automation type \"{kind}\".");
            self.with_runs(|runs| runs.record_skipped(&input, &reason))?;
            let shown = format!("Unknown automation type \"{kind}\".");
            self.record(&run, AutomationRunStatus::Skipped, &shown);
            return Ok(Next::GoOn);
        };
        if let Some(reason) = self.skip_reason(&mut run, &*adapter, conditions)? {
            return self.skip(&run, &reason);
        }
        let hold_moves = filled(options.hold_moves.as_deref());
        if let Some(reason) = hold_moves.filter(|_| adapter.manifest().ends_group) {
            self.skip(&run, reason)?;
            self.summary.held_move_row_id = Some(row.id.clone());
            return Ok(Next::End);
        }
        if adapter.manifest().needs_agent {
            if let Some(reason) = self.start_agent(row, &*adapter).await {
                return self.skip(&run, &reason);
            }
            if let Some(reason) = self.withheld.clone() {
                return self.skip(&run, &reason);
            }
        }
        if self
            .budget_for(&*adapter)
            .is_some_and(|budget| budget <= 0.0)
        {
            return self.skip(
                &run,
                "Exit automations are capped so the board stays responsive.",
            );
        }
        self.execute(&run, &*adapter).await
    }

    /// Why the row does not run, by all that is asked before its agent is started. What was found out is written
    /// down with the run.
    fn skip_reason(
        &self,
        run: &mut Run<'_>,
        adapter: &dyn AutomationAdapter,
        conditions: &Conditions,
    ) -> Result<Option<String>, Failure> {
        let (options, row) = (self.options, run.row);
        if let Err(reason) = self.can_run(row, adapter.id()) {
            return Ok(Some(reason.in_language(Locale::En)));
        }
        if adapter.manifest().needs_agent {
            if options.suppress_agent_messages {
                let reason =
                    "Restoring a task from Done does not message the agent. The next move does.";
                return Ok(Some(reason.to_owned()));
            }
            if let Some(reason) = agent_unavailable(options) {
                return Ok(Some(reason.to_owned()));
            }
        }
        let spent = self.spent_frequency(row)?;
        if spent.is_some() || options.release_held_moves.contains(&row.id) {
            return Ok(spent);
        }
        if let Some(patterns) = final_line_of(row) {
            let Some(reply) = &options.agent_reply else {
                return Ok(Some(TEXT_MATCH_NO_TURN_REASON.to_owned()));
            };
            let patterns = interpolate_text_match(patterns, &options.context.template_vars);
            let found = match text_match_source_of(row) {
                TextMatchSource::User => {
                    let read = options.user_message.as_ref();
                    match_user_message(&patterns, read.unwrap_or(&UserMessageRead::Unreadable))
                }
                TextMatchSource::Agent => match_final_line(&patterns, reply.as_deref()),
            };
            let reason = (!found.met).then(|| text_match_not_met_reason(&found));
            run.final_line = Some(found);
            if reason.is_some() {
                return Ok(reason);
            }
        }
        if has_condition(row) {
            let Some(answer) = conditions.answers.get(&row.id) else {
                let unavailable = &conditions.unavailable;
                run.background_call_id.clone_from(&unavailable.call_id);
                return Ok(Some(unavailable.reason.clone()));
            };
            run.condition = Some(answer.clone());
            if !answer.met {
                return Ok(Some(condition_not_met_reason(answer)));
            }
        }
        Ok(None)
    }

    /// Sees to it that the task has an agent, or says why it has none.
    async fn start_agent(
        &mut self,
        row: &ColumnAutomation,
        adapter: &dyn AutomationAdapter,
    ) -> Option<String> {
        let context = &self.options.context;
        if context.task.session_id.is_some() {
            return None;
        }
        match &self.agent {
            AgentState::Started => return None,
            AgentState::Failed(reason) => return Some(reason.clone()),
            AgentState::Untouched => {}
        }
        let Some(start) = &self.options.start_agent else {
            let reason =
                "The agent is not running, and only a move into this column can start one.";
            return Some(reason.to_owned());
        };
        let fields = adapter.manifest().fields;
        let config = interpolate_automation_config(&row.config, fields, &context.template_vars);
        match start(adapter.pending_prompt(&config)).await {
            Ok(report) => {
                self.agent = AgentState::Started;
                self.summary.started_agent = true;
                self.withheld = report.withhold_messages.filter(|reason| !reason.is_empty());
                None
            }
            Err(error) => {
                let reason = format!("The agent could not be started: {error}");
                self.agent = AgentState::Failed(reason.clone());
                Some(reason)
            }
        }
    }

    /// Runs the row, again when it failed in a way that may pass.
    async fn execute(
        &mut self,
        run: &Run<'_>,
        adapter: &dyn AutomationAdapter,
    ) -> Result<Next, Failure> {
        let options = self.options;
        self.with_runs(|runs| runs.start(&run.as_input(&options.context.task.id)))?;
        if let Some(on_progress) = &options.context.on_progress {
            on_progress(&format!("Running \"{}\"...", run.row.name));
        }
        let limit = adapter.manifest().retry_attempts.unwrap_or(1);
        let mut attempt = 0;
        let error = loop {
            attempt += 1;
            let budget = self.budget_for(adapter);
            if budget.is_some_and(|budget| budget <= 0.0) {
                let reason = "Ran out of the group budget before the next attempt.";
                break AutomationError::Timeout(reason.to_owned()).into();
            }
            let timeout = AbortController::new();
            let timer = budget.map(|budget| {
                let timeout = timeout.clone();
                let timers = &self.runner.timers;
                timers.after(timer_delay(budget), move || timeout.abort())
            });
            let tried = self.attempt(run, adapter, attempt, timeout.signal()).await;
            if let Some(timer) = timer {
                self.runner.timers.clear(timer);
            }
            let Err(error) = tried else {
                return Ok(if adapter.manifest().ends_group {
                    self.summary.ended_group = true;
                    Next::End
                } else {
                    Next::GoOn
                });
            };
            if options.signal.is_aborted() {
                return Err(self.interrupted(run, attempt, error));
            }
            if timeout.signal().is_aborted() {
                let seconds = js::round(budget.unwrap_or(0.0) / 1000.0);
                break AutomationError::Timeout(format!("Gave up after {seconds}s.")).into();
            }
            let Some(AutomationError::Retryable {
                retry_after_seconds,
                ..
            }) = error.downcast_ref().filter(|_| attempt < limit)
            else {
                break error;
            };
            let delay = match retry_after_seconds {
                Some(seconds) => (seconds * 1000.0).min(30_000.0),
                None => (500.0 * f64::from(attempt - 1).exp2()).min(8000.0),
            };
            if let Err(aborted) = self.wait(delay).await {
                return Err(self.interrupted(run, attempt, aborted));
            }
        };
        let paste_detail = self.runner.paste_errors.user_facing_detail(&*error);
        let detail = paste_detail.unwrap_or_else(|| error.to_string());
        self.finish(run, AutomationRunStatus::Failed, &detail, attempt)?;
        self.record(run, AutomationRunStatus::Failed, &detail);
        let (row, column) = (run.row, &options.context.column);
        tracing::error!(
            "[automations] \"{}\" on {} failed: {error}",
            row.name,
            column.name
        );
        self.runner.reports.report(
            SOURCE,
            &*error,
            &[
                ("automation_type", row.r#type.as_str()),
                ("automation_trigger", options.context.trigger.as_str()),
            ],
            &[("attempts", &attempt.to_string())],
        );
        Ok(Next::GoOn)
    }

    /// One try. A run that cannot be written down as a success is a failure, as in the original. Also kept from it:
    /// a row that ignores its time limit and succeeds late counts as succeeded.
    async fn attempt(
        &mut self,
        run: &Run<'_>,
        adapter: &dyn AutomationAdapter,
        attempt: u32,
        timeout: &AbortSignal,
    ) -> Result<(), Failure> {
        let group = &self.options.context;
        let fields = adapter.manifest().fields;
        let config = interpolate_automation_config(&run.row.config, fields, &group.template_vars);
        let context = RunContext {
            group: group.clone(),
            run_id: run.id.clone(),
            signal: AbortSignal::any(&[&self.options.signal, timeout]),
            automation_name: run.row.name.clone(),
        };
        let outcome = adapter.execute(config, context).await?;
        self.finish(
            run,
            AutomationRunStatus::Succeeded,
            &outcome.detail,
            attempt,
        )?;
        self.record(run, AutomationRunStatus::Succeeded, &outcome.detail);
        self.apply_parked(run)
    }

    /// Waits for the next try. The error is what the group was called off with.
    async fn wait(&self, milliseconds: f64) -> Result<(), Failure> {
        let (sender, time_is_up) = oneshot::channel();
        let timer = self
            .runner
            .timers
            .after(timer_delay(milliseconds), move || {
                // The wait may be over already.
                let _ = sender.send(());
            });
        let signal = &self.options.signal;
        if let Either::Left(_) = select(time_is_up, pin!(signal.aborted())).await {
            return Ok(());
        }
        self.runner.timers.clear(timer);
        Err(match signal.reason() {
            Some(AbortReason::Text(_)) => AutomationError::Aborted.into(),
            _ => AbortError.into(),
        })
    }

    /// Ends the run of a group that was called off, and answers what the group fails with.
    fn interrupted(&mut self, run: &Run<'_>, attempt: u32, error: Failure) -> Failure {
        let status = AutomationRunStatus::Interrupted;
        match self.finish(run, status, SUPERSEDED, attempt) {
            Ok(()) => error,
            Err(error) => error,
        }
    }

    fn finish(
        &self,
        run: &Run<'_>,
        status: AutomationRunStatus,
        detail: &str,
        attempts: u32,
    ) -> Result<(), Failure> {
        let attempts = Number::new(f64::from(attempts));
        self.with_runs(|runs| runs.finish(&run.id, status, Some(detail), attempts))
    }

    fn skip(&mut self, run: &Run<'_>, reason: &str) -> Result<Next, Failure> {
        let input = run.as_input(&self.options.context.task.id);
        self.with_runs(|runs| runs.record_skipped(&input, reason))?;
        self.record(run, AutomationRunStatus::Skipped, reason);
        Ok(Next::GoOn)
    }

    /// Adds the run to the summary.
    fn record(&mut self, run: &Run<'_>, status: AutomationRunStatus, detail: &str) {
        let outcome = AutomationRunOutcome {
            run_id: run.id.clone(),
            automation_id: run.row.id.clone(),
            name: run.row.name.clone(),
            r#type: run.row.r#type.clone(),
            column_name: self.options.context.column.name.clone(),
            status,
            detail: detail.to_owned(),
        };
        if status == AutomationRunStatus::Failed {
            self.summary.failures.push(outcome.clone());
        }
        self.summary.outcomes.push(outcome);
    }

    /// What is left of the time of the group, in milliseconds.
    fn time_left(&self) -> Option<f64> {
        let budget = self.budget_ms?;
        Some(budget - (self.runner.timers.now_ms() - self.started_at))
    }

    /// `remainingBudget`: the row's own limit, or what is left of the group's when that is shorter.
    fn budget_for(&self, adapter: &dyn AutomationAdapter) -> Option<f64> {
        #[expect(clippy::cast_precision_loss, reason = "minutes at most")]
        let own = adapter.manifest().timeout_ms.map(|timeout| timeout as f64);
        let left = self.time_left();
        own.into_iter().chain(left).reduce(f64::min)
    }
}
