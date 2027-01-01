//! `turn-end/column-stop.ts`: whether a task stopped in its column until a person does something.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_database::Stamps;
use kangentic_db_repositories::{AutomationRunRepository, ColumnStopCause, RepositoryError};
use kangentic_shared_content::automations::final_line_match::{
    UserMessageRead, match_final_line, match_user_message,
};
use kangentic_shared_content::automations::manifest::automation_moves_task;
use kangentic_shared_domain::js;
use kangentic_shared_types::{ColumnAutomation, TextMatchSource};
use kangentic_workflows::app::Databases;
use kangentic_workflows::needs_owner_question;

use crate::app::Failure;
use crate::conditions::condition_check::{ConditionCheckGapCause, ConditionCheckOutcome};
use crate::conditions::condition_prompt::ConditionAnswer;
use crate::runner::row_guards::{
    final_line_of, frequency_limit_reason, has_condition, has_user_text_match, text_match_source_of,
};

/// The key of the question that is no row's.
pub const NEEDS_A_PERSON_CHECK_ID: &str = "column-stop-check";
/// That question.
pub const NEEDS_A_PERSON_CONDITION: &str = "The agent says it cannot go on with this work until a person does \
something only a person can do, such as signing in, granting access, approving a change or making a decision \
between options, and it has stopped to wait for that. A report of what it did, a table or list that mentions \
something blocked, steps it can do itself, a progress note, or an optional offer or question at the end of \
finished work does not count.";
const NO_MESSAGE_REASON: &str = "The agent's last turn ended with no message.";

/// What the judgment asks about the turn.
pub trait StoppedTurn {
    /// The agent's last message.
    fn reply(&self) -> LocalBoxFuture<'_, Result<Option<String>, Failure>>;

    /// What the user wrote.
    fn user_messages(&self) -> LocalBoxFuture<'_, Result<UserMessageRead, Failure>>;

    /// Asks the Automation agent for the conditions of these rows, and, when `ask_needs_a_person`, whether
    /// [`NEEDS_A_PERSON_CONDITION`] holds.
    fn check(
        &self,
        condition_rows: Vec<ColumnAutomation>,
        ask_needs_a_person: bool,
    ) -> LocalBoxFuture<'_, Result<ConditionCheckOutcome, Failure>>;

    /// The task is still in the column, and its agent has not worked since.
    ///
    /// # Errors
    /// When the board cannot be read.
    fn is_still_current(&self) -> Result<bool, Failure>;
}

/// `JudgeColumnStopInput`
pub struct ColumnStopJudgment<'a> {
    pub databases: &'a dyn Databases,
    pub stamps: &'a dyn Stamps,
    pub project_id: &'a str,
    pub task_id: &'a str,
    pub swimlane_id: &'a str,
    /// The rows of the column that this turn end looked at.
    pub rows: &'a [ColumnAutomation],
    pub visit_started_at: Option<&'a str>,
    pub turn: Rc<dyn StoppedTurn>,
}

/// A row that would move the task, and ran as often as it may.
struct SpentRow<'a> {
    row: &'a ColumnAutomation,
    limit_reason: String,
}

impl SpentRow<'_> {
    fn reason(&self) -> String {
        format!(
            "\"{}\" would have moved the card. {}",
            self.row.name, self.limit_reason
        )
    }
}

impl ColumnStopJudgment<'_> {
    fn with_runs<T>(
        &self,
        work: impl FnOnce(&AutomationRunRepository<'_>) -> Result<T, RepositoryError>,
    ) -> Result<T, Failure> {
        let connection = self.databases.get(self.project_id)?;
        Ok(work(&AutomationRunRepository::new(
            &connection,
            self.stamps,
        ))?)
    }

    fn stop(
        &self,
        cause: ColumnStopCause,
        reason: &str,
        call_id: Option<&str>,
    ) -> Result<(), Failure> {
        self.with_runs(|runs| {
            runs.record_column_stop(self.task_id, self.swimlane_id, cause, reason, call_id)
        })
    }

    /// `clearReplyStop`
    fn clear(&self, is_stopped: bool, reason: &str, call_id: Option<&str>) -> Result<(), Failure> {
        if !is_stopped {
            return Ok(());
        }
        self.with_runs(|runs| {
            runs.record_column_stop_cleared(self.task_id, self.swimlane_id, reason, call_id)
        })
    }

    fn spent_rows(&self) -> Result<Vec<SpentRow<'_>>, Failure> {
        self.with_runs(|runs| {
            let mut spent = Vec::new();
            for row in self.rows {
                if row.r#type.known().is_some_and(automation_moves_task)
                    && let Some(limit_reason) = frequency_limit_reason(row, runs, self.task_id)?
                {
                    spent.push(SpentRow { row, limit_reason });
                }
            }
            Ok(spent)
        })
    }

    /// `judgeColumnStop`: writes down that the task stopped, or that it no longer is. A stop from a row that may
    /// not run again lasts for the visit.
    ///
    /// # Errors
    /// When the runs cannot be read or written, or a part of the turn fails.
    pub async fn judge(&self) -> Result<(), Failure> {
        let turn = &self.turn;
        let current = self.with_runs(|runs| {
            runs.column_stop(self.task_id, self.swimlane_id, self.visit_started_at)
        })?;
        let is_spent = current
            .as_ref()
            .is_some_and(|stop| stop.cause == ColumnStopCause::SpentRow);
        let is_stopped = current.is_some();
        if is_spent || !turn.is_still_current()? {
            return Ok(());
        }
        let reply = turn.reply().await?;
        if !turn.is_still_current()? {
            return Ok(());
        }

        let spent = self.spent_rows()?;
        let user_messages = if spent.iter().any(|spent| has_user_text_match(spent.row)) {
            turn.user_messages().await?
        } else {
            UserMessageRead::Unreadable
        };
        if !turn.is_still_current()? {
            return Ok(());
        }
        let is_text_met = |row: &ColumnAutomation| {
            final_line_of(row).is_none_or(|text| match text_match_source_of(row) {
                TextMatchSource::User => match_user_message(text, &user_messages).met,
                TextMatchSource::Agent => match_final_line(text, reply.as_deref()).met,
            })
        };
        let would_have_run = spent
            .iter()
            .find(|spent| !has_condition(spent.row) && is_text_met(spent.row));
        if let Some(spent) = would_have_run {
            return self.stop(ColumnStopCause::SpentRow, &spent.reason(), None);
        }
        if let Some(question) = needs_owner_question(reply.as_deref()) {
            let reason = if question.is_empty() {
                "The agent asked for its owner."
            } else {
                &question
            };
            return if is_stopped {
                Ok(())
            } else {
                self.stop(ColumnStopCause::Reply, reason, None)
            };
        }

        let judged: Vec<&SpentRow<'_>> = spent
            .iter()
            .filter(|spent| has_condition(spent.row) && is_text_met(spent.row))
            .collect();
        let ask_needs_a_person = reply.is_some_and(|reply| !js::trim(&reply).is_empty());
        if judged.is_empty() && !ask_needs_a_person {
            return self.clear(is_stopped, NO_MESSAGE_REASON, None);
        }
        let condition_rows = judged.iter().map(|spent| spent.row.clone()).collect();
        let outcome = turn.check(condition_rows, ask_needs_a_person).await?;
        if !turn.is_still_current()? {
            return Ok(());
        }
        let checked = match outcome {
            Ok(checked) => checked,
            Err(gap) if gap.cause == ConditionCheckGapCause::Unavailable => {
                let reason = "The agent's last message does not end on Needs owner, and no Automation agent is set up to ask.";
                return self.clear(is_stopped, reason, None);
            }
            Err(_) => return Ok(()),
        };
        let is_met = |id: &str| checked.answers.get(id).is_some_and(|answer| answer.met);
        if let Some(spent) = judged.iter().find(|spent| is_met(&spent.row.id)) {
            let call_id = checked.call_id.as_deref();
            return self.stop(ColumnStopCause::SpentRow, &spent.reason(), call_id);
        }
        match checked.answers.get(NEEDS_A_PERSON_CHECK_ID) {
            None if ask_needs_a_person => Ok(()),
            None => self.clear(is_stopped, NO_MESSAGE_REASON, None),
            Some(ConditionAnswer {
                met: true,
                reason,
                call_id,
            }) => {
                if is_stopped {
                    return Ok(());
                }
                let reason = reason
                    .as_deref()
                    .unwrap_or("The agent cannot continue until a person acts.");
                self.stop(ColumnStopCause::Reply, reason, call_id.as_deref())
            }
            Some(ConditionAnswer {
                reason, call_id, ..
            }) => {
                let reason = reason.as_deref().unwrap_or("The agent can continue.");
                self.clear(is_stopped, reason, call_id.as_deref())
            }
        }
    }
}
