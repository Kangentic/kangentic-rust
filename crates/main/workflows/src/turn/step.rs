//! Judges a finished turn of a workflow's task, and moves the task on when its step is done: `workflow-step.ts`.

use std::collections::HashMap;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::OpenBackgroundShell;
use kangentic_db_repositories::{
    AutomationRunRepository, TaskMoveRepository, WorkflowStepCheck, WorkflowTask as StepTask,
};
use kangentic_shared_content::automations::filter::matches_task_filter;
use kangentic_shared_content::automations::final_line_match::final_match_line;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{WorkflowMoveOrigin, done_column, next_on_route};
use kangentic_shared_types::{
    AutomationRunStatus, AutomationTrigger, ColumnAutomation, Swimlane, SwimlaneRole, Task,
    WorkflowState,
};
use rusqlite::Connection;
use tokio_util::sync::CancellationToken;

use crate::error::{Result, WorkflowError};
use crate::recovery::recovery_state::WorkflowStepVerdict;
use crate::service::home::{given, is_archived};
use crate::turn::needs_owner::needs_owner_question;
use crate::turn::no_changes::no_changes_reason;
use crate::turn::step_condition::{
    StepExitConditionHold, StepExitRow, StepExitVerdict, WorkflowBlocker, column_exit_rows,
    describe_step_route, has_role, step_exit_verdict, workflow_blocker_conditions,
    workflow_step_condition,
};
use crate::turn::turn_app::{
    ConditionAnswers, ConditionGap, ConditionGapCause, ConditionQuestion, EndedTaskTurn,
    StepQuestions, TaskMove,
};
use crate::turn::wait::waits_at;
use crate::workflows::Workflows;

/// The key of the step's own question.
pub const WORKFLOW_STEP_CHECK_ID: &str = "workflow-step";
pub const HELD_MOVE_RELEASED_REASON: &str = "The step was judged done when its move was held, and the background work that held it has ended.";
const HELD_NO_CHANGES_RELEASED_REASON: &str = "The agent said no change was needed when its move was held, and the background work that held it has ended.";
const STOPPED_FOR_A_PERSON_DETAIL: &str =
    "Finished what it can do alone. Only a person moves this card on.";
const HELD_MOVE_SHELLS_NAMED: usize = 3;
const RUN_LOG_COMMAND_CHARS: usize = 80;

/// What came of the check of a step.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowStepResult {
    pub verdict: WorkflowStepVerdict,
    pub reason: Option<String>,
    pub work_serial: f64,
    /// Whether the task heard this verdict for the first time since it came to the column. `None` when that does
    /// not matter.
    pub first_this_visit: Option<bool>,
    pub blockers: Vec<WorkflowBlocker>,
    /// The column that a held move goes to.
    pub held_move_to: Option<String>,
    /// The move is held for an agent that said no change was needed.
    pub held_no_changes: bool,
    /// The last line of the reply that was judged, for [`WorkflowStepVerdict::Working`].
    pub final_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepOutcome {
    Judged(WorkflowStepResult),
    /// The agent works on another turn by now.
    NewerTurn,
    /// The turn is no step of a running workflow, or stopped being one meanwhile.
    Dropped,
}

/// A held move whose background work has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleasedMove {
    Step,
    NoChanges,
}

/// What a row's Condition was answered at this turn end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowConditionAnswer {
    pub met: bool,
    pub reason: Option<String>,
}

/// A finished turn to judge.
pub struct StepInput<'a> {
    pub turn: &'a EndedTaskTurn,
    /// The column the task was in when the turn ended.
    pub column_id: &'a str,
    pub signal: &'a CancellationToken,
    /// Read only when the turn is judged at all.
    pub agent_reply: LocalBoxFuture<'a, Result<Option<String>>>,
    /// Judge a turn that only its background work holds.
    pub accept_held: bool,
    pub released_move: Option<ReleasedMove>,
    /// By the row's id.
    pub row_condition_answers: Option<&'a HashMap<String, RowConditionAnswer>>,
}

impl std::fmt::Debug for StepInput<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StepInput")
            .field("turn", &self.turn)
            .field("column_id", &self.column_id)
            .finish_non_exhaustive()
    }
}

/// `taskBaseBranch`
pub(crate) fn task_base_branch(task: &Task) -> &str {
    let branch = task
        .resolved_base_branch
        .as_deref()
        .or(task.base_branch.as_deref());
    branch.unwrap_or("the base branch")
}

/// A command on one line, cut after `max_chars` characters.
pub(crate) fn short_command(command: &str, max_chars: usize) -> String {
    let joined = js::join_spaces(command);
    let flat = js::trim(&joined);
    match flat.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}...", &flat[..end]),
        None => flat.to_owned(),
    }
}

/// Why a check ends without a verdict.
enum Ended {
    NewerTurn,
    Dropped,
    Failed(WorkflowError),
}

impl<E: Into<WorkflowError>> From<E> for Ended {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

type Checked<T> = std::result::Result<T, Ended>;

/// A row of the log of runs.
#[derive(Default)]
struct StepRecord<'a> {
    met: Option<bool>,
    reason: Option<&'a str>,
    detail: &'a str,
    background_call_id: Option<&'a str>,
    unjudged_status: Option<AutomationRunStatus>,
}

/// What the judge said, or the rows of the column after it.
struct Answer {
    met: bool,
    reason: Option<String>,
    call_id: Option<String>,
}

struct StepCheck<'a> {
    workflows: &'a Workflows,
    turn: &'a EndedTaskTurn,
    column_id: &'a str,
    signal: &'a CancellationToken,
    accept_held: bool,
    released_move: Option<ReleasedMove>,
    row_condition_answers: Option<&'a HashMap<String, RowConditionAnswer>>,
}

/// The task as it was when its check began.
struct Subject {
    task: Task,
    column: Swimlane,
    project_path: Option<String>,
    agent_reply: Option<String>,
}

impl Workflows {
    pub(crate) fn runs_in<'a>(&'a self, database: &'a Connection) -> AutomationRunRepository<'a> {
        AutomationRunRepository::new(database, &*self.app.stamps)
    }

    /// `workflowStepApplies`: the task's workflow runs. No when it cannot be read.
    #[must_use]
    pub fn step_applies(&self, task: &Task, project_id: &str) -> bool {
        if given(task.workflow_id.as_ref()).is_none() {
            return false;
        }
        match self.workflow_of_task(task, project_id) {
            Ok(workflow) => {
                workflow.is_some_and(|workflow| workflow.state == WorkflowState::Running)
            }
            Err(error) => {
                self.report(&error, "step_applies_read");
                false
            }
        }
    }

    /// `runWorkflowStep`: judges a turn, writes what it found in the log of runs, and moves the task on when its
    /// step is done.
    ///
    /// # Errors
    /// When the board or the agent's reply cannot be read.
    pub async fn run_step(&self, input: StepInput<'_>) -> Result<StepOutcome> {
        let check = StepCheck {
            workflows: self,
            turn: input.turn,
            column_id: input.column_id,
            signal: input.signal,
            accept_held: input.accept_held,
            released_move: input.released_move,
            row_condition_answers: input.row_condition_answers,
        };
        match check.run(input.agent_reply).await {
            Ok(result) => Ok(StepOutcome::Judged(result)),
            Err(Ended::NewerTurn) => Ok(StepOutcome::NewerTurn),
            Err(Ended::Dropped) => Ok(StepOutcome::Dropped),
            Err(Ended::Failed(error)) => Err(error),
        }
    }

    /// `heldBackgroundShells`: the background commands that hold the session's turn.
    pub(crate) fn held_background_shells(&self, session_id: &str) -> Vec<OpenBackgroundShell> {
        let sessions = &self.app.sessions;
        let held = sessions.held_background_shell_ids(session_id);
        if held.is_empty() {
            return Vec::new();
        }
        let recorded = sessions.open_work(session_id).background_shells;
        held.into_iter()
            .map(|id| {
                // The original keeps the last of two with one id.
                let known = recorded.iter().rfind(|shell| shell.id == id);
                known.cloned().unwrap_or_else(|| OpenBackgroundShell {
                    id,
                    command: None,
                    since: self.app.timers.now_ms().into(),
                    expires_at: None,
                })
            })
            .collect()
    }

    /// `heldMoveReason`: what a move waits for. `None` when no background command holds the turn.
    #[must_use]
    pub fn held_move_reason(&self, session_id: &str) -> Option<String> {
        let shells = self.held_background_shells(session_id);
        if shells.is_empty() {
            return None;
        }
        let named: Vec<String> = shells
            .iter()
            .take(HELD_MOVE_SHELLS_NAMED)
            .map(|shell| match given(shell.command.as_ref()) {
                Some(command) => format!(
                    "{} ({})",
                    shell.id,
                    short_command(command, RUN_LOG_COMMAND_CHARS)
                ),
                None => shell.id.clone(),
            })
            .collect();
        let more = match shells.len().saturating_sub(HELD_MOVE_SHELLS_NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let (noun, verb) = if shells.len() == 1 {
            ("command", "ends")
        } else {
            ("commands", "end")
        };
        Some(format!(
            "Held: the move waits until the agent's background {noun} {}{more} {verb}. The task moves on at the agent's next turn end with none left running.",
            named.join(", ")
        ))
    }

    /// `openBackgroundWork`
    fn open_background_work(&self, session_id: &str) -> Option<String> {
        let open = self.app.sessions.open_work(session_id);
        if let Some(shell) = open.background_shells.first() {
            let command = given(shell.command.as_ref())
                .map(|command| format!(": {}", short_command(command, 120)))
                .unwrap_or_default();
            return Some(format!("a background command is still running{command}"));
        }
        let subagent = open.background_subagents.first()?;
        let kind = subagent.r#type.as_deref().unwrap_or("subagent");
        Some(format!("a background {kind} is still running"))
    }

    /// `noChangesBlocker`: why an agent that says no change was needed cannot be taken at its word.
    pub(crate) async fn no_changes_blocker(
        &self,
        project_path: Option<&str>,
        task: &Task,
    ) -> Option<String> {
        let worktree = given(task.worktree_path.as_ref())?;
        let named = given(task.resolved_base_branch.as_ref()).or(given(task.base_branch.as_ref()));
        let base = match (named, project_path.filter(|path| !path.is_empty())) {
            (Some(branch), _) => branch.to_owned(),
            (None, Some(path)) => self.app.settings.default_base_branch(path),
            (None, None) => "main".to_owned(),
        };
        let work = self.app.branches.work(worktree, &base).await;
        let read = work.and_then(|work| Some((work.commits_not_on_base?, work.uncommitted_files)));
        let Some((commits, uncommitted_files)) = read else {
            return Some(format!(
                "your \"No changes needed\" line moved nothing, because this branch could not be read against {base}"
            ));
        };
        let mut facts = Vec::new();
        if commits > 0 {
            let noun = if commits == 1 { "commit" } else { "commits" };
            facts.push(format!("{commits} {noun} that {base} does not have"));
        }
        if uncommitted_files > 0 {
            let noun = if uncommitted_files == 1 {
                "file"
            } else {
                "files"
            };
            facts.push(format!("{uncommitted_files} uncommitted {noun}"));
        }
        if facts.is_empty() {
            return None;
        }
        Some(format!(
            "your \"No changes needed\" line moved nothing, because this branch has {}. Remove what is not needed and end on that line again, or finish the step",
            facts.join(" and ")
        ))
    }
}

impl StepCheck<'_> {
    /// The task and its column, while the turn is still the one that task waits for.
    fn current(&self) -> Result<Option<(Task, Swimlane)>> {
        let database = self.workflows.database(&self.turn.project_id)?;
        let Some(task) = self
            .workflows
            .tasks_in(&database)
            .get_by_id(&self.turn.task_id)?
        else {
            return Ok(None);
        };
        let is_ours = task.session_id.as_deref() == Some(&self.turn.session_id)
            && task.swimlane_id == self.column_id
            && given(task.workflow_id.as_ref()).is_some();
        if is_archived(&task) || !is_ours {
            return Ok(None);
        }
        let column = self
            .workflows
            .columns_in(&database)
            .get_by_id(&task.swimlane_id)?;
        Ok(column.map(|column| (task, column)))
    }

    fn require_settled_turn(&self) -> Checked<()> {
        let sessions = &self.workflows.app.sessions;
        if !sessions.is_latest_turn(&self.turn.session_id, self.turn.work_serial) {
            return Err(Ended::NewerTurn);
        }
        if self
            .workflows
            .is_turn_settled(&self.turn.session_id, self.accept_held)
        {
            Ok(())
        } else {
            Err(Ended::Dropped)
        }
    }

    /// The task as it is now, when the check may still go by what it read.
    fn still_judged(&self) -> Checked<(Task, Swimlane)> {
        let (task, column) = self.current()?.ok_or(Ended::Dropped)?;
        if !self.workflows.step_applies(&task, &self.turn.project_id) {
            return Err(Ended::Dropped);
        }
        self.require_settled_turn()?;
        Ok((task, column))
    }

    fn require_wanted(&self) -> Checked<()> {
        if self.signal.is_cancelled() {
            Err(Ended::Dropped)
        } else {
            Ok(())
        }
    }

    fn result(&self, verdict: WorkflowStepVerdict, reason: Option<String>) -> WorkflowStepResult {
        WorkflowStepResult {
            verdict,
            reason,
            work_serial: self.turn.work_serial,
            first_this_visit: None,
            blockers: Vec::new(),
            held_move_to: None,
            held_no_changes: false,
            final_line: None,
        }
    }

    async fn run(
        &self,
        agent_reply: LocalBoxFuture<'_, Result<Option<String>>>,
    ) -> Checked<WorkflowStepResult> {
        let (task, column) = self.still_judged()?;
        let agent_reply = agent_reply.await?;
        self.require_wanted()?;
        let project = self.workflows.app.projects.get(&self.turn.project_id)?;
        let subject = Subject {
            task,
            column,
            project_path: project.map(|project| project.path),
            agent_reply,
        };
        let reply = subject.agent_reply.as_deref();
        if let Some(question) = needs_owner_question(reply) {
            self.still_judged()?;
            let reason = if question.is_empty() {
                "the agent needs the owner to decide something.".to_owned()
            } else {
                question
            };
            let detail = format!("Waiting on you: {reason}");
            self.record(
                &subject,
                StepRecord {
                    met: Some(false),
                    detail: &detail,
                    ..StepRecord::default()
                },
            );
            return Ok(self.result(WorkflowStepVerdict::Waiting, Some(reason)));
        }
        let released = || {
            (self.released_move == Some(ReleasedMove::NoChanges))
                .then(|| HELD_NO_CHANGES_RELEASED_REASON.to_owned())
        };
        if let Some(reason) = no_changes_reason(reply).or_else(released) {
            return self.finish_without_changes(&subject, reason).await;
        }
        if self.released_move.is_some() {
            let (after, _) = self.still_judged()?;
            let answer = Answer {
                met: true,
                reason: Some(HELD_MOVE_RELEASED_REASON.to_owned()),
                call_id: None,
            };
            return self.move_on(&subject, answer, &after, false).await;
        }
        self.judge(&subject).await
    }

    async fn finish_without_changes(
        &self,
        subject: &Subject,
        reason: String,
    ) -> Checked<WorkflowStepResult> {
        let blocker = self
            .workflows
            .no_changes_blocker(subject.project_path.as_deref(), &subject.task)
            .await;
        self.require_wanted()?;
        let (after, _) = self.still_judged()?;
        if let Some(blocker) = blocker {
            let detail = format!("Not done yet: {blocker}");
            self.record(
                subject,
                StepRecord {
                    met: Some(false),
                    reason: Some(&blocker),
                    detail: &detail,
                    ..StepRecord::default()
                },
            );
            return Ok(self.result(WorkflowStepVerdict::Stopped, Some(blocker)));
        }
        let answer = Answer {
            met: true,
            reason: Some(reason),
            call_id: None,
        };
        self.move_on(subject, answer, &after, true).await
    }

    async fn ask(
        &self,
        subject: &Subject,
        rows: &[ConditionQuestion],
    ) -> std::result::Result<ConditionAnswers, ConditionGap> {
        let questions = StepQuestions {
            project_id: &self.turn.project_id,
            project_path: subject.project_path.as_deref(),
            task: &subject.task,
            column: &subject.column,
            agent_reply: subject.agent_reply.as_deref(),
            rows,
        };
        self.workflows.app.judge.check(questions, self.signal).await
    }

    async fn judge(&self, subject: &Subject) -> Checked<WorkflowStepResult> {
        let Subject { task, column, .. } = subject;
        let question = {
            let database = self.workflows.database(&self.turn.project_id)?;
            let columns = self.workflows.columns_beside(&database, &column.id)?;
            let route = describe_step_route(&columns, task.into(), &column.id);
            let rows = self.exit_rows(&database, &columns, column, task, |_| Ok(None))?;
            ConditionQuestion {
                automation_id: WORKFLOW_STEP_CHECK_ID.to_owned(),
                name: "Step done".to_owned(),
                condition: workflow_step_condition(column, &route, waits_at(task, column, &rows)),
            }
        };
        let outcome = self.ask(subject, &[question]).await;
        self.require_wanted()?;
        let (after, _) = self.still_judged()?;
        let mut checked = match outcome {
            Ok(checked) => checked,
            Err(gap) => return self.not_judged(subject, gap),
        };
        let answer = checked.answers.shift_remove(WORKFLOW_STEP_CHECK_ID);
        let (met, reason, call_id) = match answer {
            Some(answer) => (answer.met, answer.reason, answer.call_id),
            None => (false, Some("No answer.".to_owned()), None),
        };
        let mut answer = Answer {
            met,
            reason,
            call_id: call_id.or(checked.call_id),
        };
        if answer.met {
            match self.exit_verdict(subject, &after)? {
                Some(StepExitVerdict::Refused { reason, .. }) => {
                    answer.met = false;
                    answer.reason = Some(reason);
                }
                Some(StepExitVerdict::Accepted {
                    stops_here: true, ..
                }) => {
                    return self.stop_for_a_person(subject, answer);
                }
                Some(StepExitVerdict::Accepted { .. }) | None => {}
            }
        }
        if !answer.met {
            return self.judge_why_not_done(subject, answer).await;
        }
        self.move_on(subject, answer, &after, false).await
    }

    fn not_judged(&self, subject: &Subject, gap: ConditionGap) -> Checked<WorkflowStepResult> {
        let detail = format!("The step check could not run: {}", gap.reason);
        let record = StepRecord {
            reason: Some(&gap.reason),
            detail: &detail,
            ..StepRecord::default()
        };
        match gap.cause {
            ConditionGapCause::Stopped => Err(Ended::Dropped),
            ConditionGapCause::Unavailable => {
                let is_first = self.is_first_this_visit(subject, &detail)?;
                if is_first {
                    self.record(
                        subject,
                        StepRecord {
                            unjudged_status: Some(AutomationRunStatus::Skipped),
                            ..record
                        },
                    );
                }
                Ok(WorkflowStepResult {
                    first_this_visit: Some(is_first),
                    ..self.result(WorkflowStepVerdict::HumanGate, Some(gap.reason))
                })
            }
            ConditionGapCause::Failed => {
                self.record(
                    subject,
                    StepRecord {
                        background_call_id: gap.call_id.as_deref(),
                        unjudged_status: Some(AutomationRunStatus::Failed),
                        ..record
                    },
                );
                Ok(self.result(WorkflowStepVerdict::CheckFailed, Some(gap.reason)))
            }
        }
    }

    /// `exitRowsForTask`
    fn exit_rows(
        &self,
        database: &Connection,
        columns: &[Swimlane],
        column: &Swimlane,
        task: &Task,
        mut hold_of: impl FnMut(&ColumnAutomation) -> Result<Option<StepExitConditionHold>>,
    ) -> Result<Vec<StepExitRow>> {
        let app = &self.workflows.app;
        let rows = self
            .workflows
            .automations_in(database)
            .get_for_trigger(&column.id, AutomationTrigger::TurnEnd)?;
        let mut failure = None;
        let exit_rows = column_exit_rows(
            &*app.automation_rules,
            &rows,
            columns,
            column,
            Some(task.into()),
            |row| {
                if failure.is_some() {
                    return None;
                }
                hold_of(row).unwrap_or_else(|error| {
                    failure = Some(error);
                    None
                })
            },
        );
        failure.map_or(Ok(exit_rows), Err)
    }

    /// What the column's rows say of a step that the judge found done.
    fn exit_verdict(&self, subject: &Subject, task: &Task) -> Result<Option<StepExitVerdict>> {
        let column = &subject.column;
        let database = self.workflows.database(&self.turn.project_id)?;
        let columns = self.workflows.columns_beside(&database, &column.id)?;
        let mut visit_started_at = None;
        let rows = self.exit_rows(&database, &columns, column, task, |row| {
            self.condition_hold(&database, row, task, column, &mut visit_started_at)
        })?;
        let waits = waits_at(task, column, &rows);
        Ok(step_exit_verdict(
            column,
            &rows,
            subject.agent_reply.as_deref(),
            waits,
        ))
    }

    /// `conditionHoldResolver`: why a row whose line matches does not move the task yet. `visit_started_at` is
    /// read once for all rows.
    fn condition_hold(
        &self,
        database: &Connection,
        row: &ColumnAutomation,
        task: &Task,
        column: &Swimlane,
        visit_started_at: &mut Option<Option<String>>,
    ) -> Result<Option<StepExitConditionHold>> {
        let rules = &self.workflows.app.automation_rules;
        if !rules.has_condition(row) {
            return Ok(None);
        }
        if let Some(answer) = self
            .row_condition_answers
            .and_then(|answers| answers.get(&row.id))
        {
            return Ok((!answer.met).then(|| StepExitConditionHold::NotMet {
                row_name: row.name.clone(),
                reason: answer.reason.clone(),
            }));
        }
        let runs = self.workflows.runs_in(database);
        if !matches_task_filter(row.filter.as_ref(), task.priority, &task.labels)
            || rules.is_frequency_spent(row, &runs, &task.id)?
        {
            return Ok(None);
        }
        let since = match visit_started_at {
            Some(since) => since,
            None => visit_started_at
                .insert(TaskMoveRepository::new(database).visit_started_at(&task.id, &column.id)?),
        };
        if runs.has_run_since(&row.id, &task.id, since.as_deref())? {
            return Ok(None);
        }
        Ok(Some(StepExitConditionHold::Unasked {
            row_name: row.name.clone(),
        }))
    }

    /// Whether the log has no such row of the task since it came to the column.
    fn is_first_this_visit(&self, subject: &Subject, detail: &str) -> Result<bool> {
        let (task_id, column_id) = (&subject.task.id, &subject.column.id);
        let database = self.workflows.database(&self.turn.project_id)?;
        let since = TaskMoveRepository::new(&database).visit_started_at(task_id, column_id)?;
        let runs = self.workflows.runs_in(&database);
        Ok(!runs.has_workflow_step_detail_since(task_id, column_id, since.as_deref(), detail)?)
    }

    fn record(&self, subject: &Subject, row: StepRecord<'_>) {
        let write = || -> Result<()> {
            let database = self.workflows.database(&self.turn.project_id)?;
            let task = StepTask {
                task_id: &subject.task.id,
                swimlane_id: &subject.column.id,
                workflow_id: subject.task.workflow_id.as_deref().unwrap_or_default(),
            };
            let check = WorkflowStepCheck {
                met: row.met,
                reason: row.reason,
                detail: row.detail,
                background_call_id: row.background_call_id,
                unjudged_status: row.unjudged_status,
            };
            Ok(self
                .workflows
                .runs_in(&database)
                .record_workflow_step(task, &check)?)
        };
        if let Err(error) = write() {
            self.workflows.report(&error, "step_record");
            tracing::warn!("[WORKFLOW] Could not record the step check: {error}");
        }
    }

    fn record_done(&self, subject: &Subject, answer: &Answer, detail: &str) {
        self.record(
            subject,
            StepRecord {
                met: Some(true),
                reason: answer.reason.as_deref(),
                detail,
                background_call_id: answer.call_id.as_deref(),
                unjudged_status: None,
            },
        );
    }

    fn record_not_done(&self, subject: &Subject, answer: &Answer, detail: &str) {
        self.record(
            subject,
            StepRecord {
                met: Some(false),
                reason: answer.reason.as_deref(),
                detail,
                background_call_id: answer.call_id.as_deref(),
                unjudged_status: None,
            },
        );
    }

    /// The step is done. `after` is the task as it is now.
    async fn move_on(
        &self,
        subject: &Subject,
        answer: Answer,
        after: &Task,
        no_changes: bool,
    ) -> Checked<WorkflowStepResult> {
        let Subject { task, column, .. } = subject;
        let project_id = &self.turn.project_id;
        let next = {
            let database = self.workflows.database(project_id)?;
            let columns = self.workflows.columns_beside(&database, &column.id)?;
            let next = if no_changes {
                done_column(&columns)
            } else {
                next_on_route(&columns, after.into(), &column.id)
            };
            next.cloned()
        };
        let Some(next) = next else {
            self.record_done(
                subject,
                &answer,
                "Done, with nowhere left to go on this board.",
            );
            return Ok(self.result(WorkflowStepVerdict::Done, answer.reason));
        };
        if let Some(held) = self.workflows.held_move_reason(&self.turn.session_id) {
            self.record_done(subject, &answer, &format!("Step done. {held}"));
            return Ok(WorkflowStepResult {
                held_move_to: Some(next.name),
                held_no_changes: no_changes,
                ..self.result(WorkflowStepVerdict::MoveHeld, answer.reason)
            });
        }
        let moved = self.workflows.app.moves.move_task(TaskMove {
            project_id,
            project_path: subject.project_path.as_deref(),
            task_id: &task.id,
            to_swimlane_id: &next.id,
            origin: WorkflowMoveOrigin::Workflow,
            reason: "Step done",
            from_turn_end_group: true,
            sent_back_in: None,
        });
        if let Err(error) = moved.await {
            if !self.workflows.step_applies(task, project_id) {
                return Err(Ended::Dropped);
            }
            self.workflows.report(&error, "step_move");
            let failed = format!("the move to {} failed: {error}", next.name);
            self.record_done(subject, &answer, &format!("Step done, but {failed}"));
            tracing::error!(
                "[WORKFLOW] Task {}'s step was done, but its move to {} failed: {error}",
                js::first_units(&task.id, 8),
                next.name
            );
            return Ok(self.result(WorkflowStepVerdict::MoveFailed, Some(failed)));
        }
        let database = self.workflows.database(project_id)?;
        let moved = self.workflows.tasks_in(&database).get_by_id(&task.id)?;
        let detail = if moved.is_none_or(|moved| moved.swimlane_id != next.id) {
            format!(
                "Step done, but the task was moved elsewhere before it reached {}.",
                next.name
            )
        } else if no_changes {
            "The agent said no change was needed, and the branch agrees, so the task moved to Done."
                .to_owned()
        } else if has_role(&next, SwimlaneRole::Done) {
            "Step done. The route is finished, so the task moved to Done.".to_owned()
        } else {
            format!("Step done. Moved on to {}.", next.name)
        };
        self.record_done(subject, &answer, &detail);
        Ok(self.result(WorkflowStepVerdict::Done, answer.reason))
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "the check ends here, as in its other endings"
    )]
    fn stop_for_a_person(&self, subject: &Subject, answer: Answer) -> Checked<WorkflowStepResult> {
        let is_first = self.is_first_this_visit(subject, STOPPED_FOR_A_PERSON_DETAIL)?;
        self.record_done(subject, &answer, STOPPED_FOR_A_PERSON_DETAIL);
        let reason = format!(
            "the agent has finished what it can do in {}, so move the card on when it is ready.",
            subject.column.name
        );
        Ok(WorkflowStepResult {
            first_this_visit: Some(is_first),
            ..self.result(WorkflowStepVerdict::Waiting, Some(reason))
        })
    }

    async fn judge_why_not_done(
        &self,
        subject: &Subject,
        answer: Answer,
    ) -> Checked<WorkflowStepResult> {
        let not_done = answer
            .reason
            .as_deref()
            .unwrap_or("the agent is not finished.");
        let reply = subject.agent_reply.as_deref();
        if let Some(running) = self.workflows.open_background_work(&self.turn.session_id) {
            self.record_not_done(
                subject,
                &answer,
                &format!("Not done yet, still working: {running}."),
            );
            return Ok(WorkflowStepResult {
                final_line: final_match_line(reply).map(str::to_owned),
                ..self.result(WorkflowStepVerdict::Working, answer.reason)
            });
        }
        if reply.map(js::trim).is_none_or(str::is_empty) {
            self.record_not_done(subject, &answer, &format!("Not done yet: {not_done}"));
            return Ok(self.result(WorkflowStepVerdict::Stopped, answer.reason));
        }
        let conditions =
            workflow_blocker_conditions(&subject.column.name, task_base_branch(&subject.task));
        let questions = conditions.map(|(blocker, condition)| {
            let question = ConditionQuestion {
                automation_id: format!("workflow-step-blocker:{}", blocker.as_str()),
                name: format!("Blocker: {}", blocker.as_str()),
                condition,
            };
            (blocker, question)
        });
        let rows = questions.clone().map(|(_, question)| question);
        let why = self.ask(subject, &rows).await;
        self.require_wanted()?;
        self.still_judged()?;
        let blockers: Vec<WorkflowBlocker> = match why {
            Ok(why) => questions
                .into_iter()
                .filter(|(_, question)| {
                    why.answers
                        .get(&question.automation_id)
                        .is_some_and(|answer| answer.met)
                })
                .map(|(blocker, _)| blocker)
                .collect(),
            Err(gap) if gap.cause == ConditionGapCause::Stopped => return Err(Ended::Dropped),
            Err(_) => Vec::new(),
        };
        let stuck_on = if blockers.is_empty() {
            String::new()
        } else {
            let names: Vec<&str> = blockers.iter().map(|blocker| blocker.as_str()).collect();
            format!(" Stuck on: {}.", names.join(", "))
        };
        self.record_not_done(
            subject,
            &answer,
            &format!("Not done yet: {not_done}{stuck_on}"),
        );
        Ok(WorkflowStepResult {
            blockers,
            ..self.result(WorkflowStepVerdict::Stopped, answer.reason)
        })
    }
}
