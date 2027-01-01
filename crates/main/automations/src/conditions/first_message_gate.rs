//! `first-message-gate.ts`: whether a column's first message is sent to a task.

use std::cell::RefCell;
use std::error::Error;
use std::fmt;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_shared_content::automations::filter::matches_task_filter;
use kangentic_shared_content::automations::first_message::{
    FirstMessageFields, first_message_guard_for, first_message_template_for,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    AutomationConfig, AutomationTrigger, AutomationType, ColumnAutomation, Number, OrUnknown,
    Swimlane, TextMatchSource,
};

use crate::conditions::condition_check::ConditionCheckLimits;
use crate::conditions::condition_prompt::ConditionAnswer;
use crate::runner::abort::AbortSignal;
use crate::runner::{CONDITION_CHECK_WAIT_MS, CheckConditions, JoinedCondition};

/// What the gate looks at in a task.
#[derive(Debug, Clone, PartialEq)]
pub struct FirstMessageTask {
    pub id: String,
    pub priority: Number,
    pub labels: Vec<String>,
}

pub struct FirstMessageGateInput<'a> {
    pub column: &'a Swimlane,
    pub task: FirstMessageTask,
    /// This start opens on something else.
    pub skip: bool,
    /// Asks about the message's Condition when no other check carried it.
    pub check_alone: CheckConditions,
    pub signal: Option<AbortSignal>,
    /// `new Date().toISOString()`
    pub now: String,
}

/// Why the gate could not decide. Everyone who waited gets the same one.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct GateFailure(Rc<dyn Error>);

type Decision = Result<Option<String>, GateFailure>;

/// Decides once, when it is first asked.
pub struct FirstMessageGate {
    decision: Shared<LocalBoxFuture<'static, Decision>>,
    /// The message's Condition, for the check of the column's enter rows to carry along.
    pub join_condition: Option<JoinedCondition>,
}

impl FirstMessageGate {
    /// The message to open on, or `None` for no message.
    ///
    /// # Errors
    /// When the check failed to run at all.
    pub async fn resolve(&self) -> Decision {
        self.decision.clone().await
    }
}

impl fmt::Debug for FirstMessageGate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FirstMessageGate")
            .finish_non_exhaustive()
    }
}

/// The id of the message's Condition among the rows of a check.
#[must_use]
pub fn first_message_condition_id(column_id: &str) -> String {
    format!("first-message:{column_id}")
}

fn condition_row(column_id: &str, condition: String, now: String) -> ColumnAutomation {
    ColumnAutomation {
        id: first_message_condition_id(column_id),
        swimlane_id: column_id.to_owned(),
        name: "Send first message".to_owned(),
        r#type: OrUnknown::Known(AutomationType::SendMessage),
        trigger: OrUnknown::Known(AutomationTrigger::Enter),
        position: Number::new(-1.0),
        enabled: true,
        config: AutomationConfig::default(),
        condition: Some(condition),
        final_line: None,
        text_match_source: OrUnknown::Known(TextMatchSource::Agent),
        filter: None,
        max_runs: None,
        created_at: now.clone(),
        updated_at: now,
    }
}

/// `createFirstMessageGate`
#[must_use]
pub fn create_first_message_gate(input: FirstMessageGateInput<'_>) -> FirstMessageGate {
    let fields = FirstMessageFields::from(input.column);
    let template = first_message_template_for(&fields, DEFAULT_SPAWN_PROMPT_TEMPLATE)
        .filter(|_| !input.skip)
        .map(str::to_owned);
    let guard = template
        .as_ref()
        .and_then(|_| first_message_guard_for(&fields));
    let task = input.task;
    let lines_match = guard.as_ref().is_none_or(|guard| {
        matches_task_filter(guard.filter.as_ref(), task.priority, &task.labels)
    });
    let row = guard
        .and_then(|guard| guard.condition)
        .filter(|_| lines_match)
        .map(|condition| condition_row(&input.column.id, condition, input.now));

    // `None` until a check that carried the Condition along has ended.
    let joined: Rc<RefCell<Option<Option<ConditionAnswer>>>> = Rc::default();
    let join_condition = row.clone().map(|row| {
        let joined = joined.clone();
        JoinedCondition {
            row,
            on_answer: Rc::new(move |answer| *joined.borrow_mut() = Some(answer)),
        }
    });
    let (check_alone, signal) = (input.check_alone, input.signal);
    let decide = async move {
        let stands_aside = |why: &str| {
            let task = js::first_units(&task.id, 8);
            tracing::info!(
                "[spawnAgent] Task {task}: the column's first message stands aside ({why})."
            );
            Ok(None)
        };
        if template.is_none() {
            return Ok(None);
        }
        if !lines_match {
            return stands_aside("its Task lines do not match");
        }
        let Some(row) = row else {
            return Ok(template);
        };
        let answer = joined.borrow().clone();
        let answer = if let Some(answer) = answer {
            answer
        } else {
            let limits = ConditionCheckLimits {
                signal,
                timeout_ms: Some(CONDITION_CHECK_WAIT_MS),
            };
            let id = row.id.clone();
            let checked = check_alone(vec![row], limits).await;
            let checked = checked.map_err(|error| GateFailure(error.into()))?;
            checked
                .ok()
                .and_then(|mut answers| answers.shift_remove(&id))
        };
        match answer {
            None => stands_aside("its Evaluation was not answered"),
            Some(answer) if !answer.met => stands_aside("its Evaluation answered no"),
            Some(_) => Ok(template),
        }
    };
    FirstMessageGate {
        decision: decide.boxed_local().shared(),
        join_condition,
    }
}
