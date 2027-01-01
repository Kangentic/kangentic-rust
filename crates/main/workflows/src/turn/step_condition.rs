//! When a step is done, in words for the agent that judges it and in rules on its final line:
//! `workflow-step-condition.ts`.

use kangentic_shared_content::automations::final_line_match::{
    final_match_line, shown_final_line, text_match_can_match, text_match_matches,
    text_match_source_of,
};
use kangentic_shared_content::automations::manifest::{
    AutomationColumnFacts, automation_move_target_name, automation_moves_task, can_column_run,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{
    Route, done_column, is_forward_of, next_on_route, route_candidates, route_columns,
};
use kangentic_shared_types::{
    AutomationTrigger, ColumnAutomation, Is, OrUnknown, Swimlane, SwimlaneRole, TextMatchSource,
};
use serde::{Deserialize, Serialize};

use crate::app::AutomationRules;

/// A task's route in names, as the judge reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRoute {
    pub steps: Vec<String>,
    pub skipped: Vec<String>,
    /// Whether nothing but Done comes after the task's column.
    pub is_last: bool,
}

#[must_use]
pub fn describe_step_route(
    columns: &[Swimlane],
    route: Route<'_>,
    current_column_id: &str,
) -> StepRoute {
    let on_route = route_columns(columns, route);
    let next = next_on_route(columns, route, current_column_id);
    let names = on_route.iter().copied().chain(done_column(columns));
    StepRoute {
        steps: names.map(|column| column.name.clone()).collect(),
        skipped: route_candidates(columns)
            .into_iter()
            .filter(|column| !on_route.iter().any(|visited| visited.id == column.id))
            .map(|column| column.name.clone())
            .collect(),
        is_last: next.is_none_or(|next| has_role(next, SwimlaneRole::Done)),
    }
}

pub(crate) fn has_role(column: &Swimlane, role: SwimlaneRole) -> bool {
    role_of(column) == Some(role)
}

pub(crate) fn role_of(column: &Swimlane) -> Option<SwimlaneRole> {
    column.role.as_ref().and_then(OrUnknown::known)
}

/// `a, b and c`
pub(crate) fn join_names<Name: AsRef<str>>(names: &[Name]) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match names.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        _ => names.concat(),
    }
}

fn route_line(route: &StepRoute, current_name: &str) -> String {
    let steps: Vec<String> = route
        .steps
        .iter()
        .map(|name| {
            if name == current_name {
                format!("{name} (this step)")
            } else {
                name.clone()
            }
        })
        .collect();
    let steps = steps.join(", then ");
    if route.skipped.is_empty() {
        steps
    } else {
        format!("{steps}; it skips {}", join_names(&route.skipped))
    }
}

const WAITS_ON_NO_ONE: &str =
    "the final message is not waiting on the user for an answer, a decision or an approval";

/// ` (the column's purpose: ...)`, or nothing for a column with no description.
fn purpose_note(column: &Swimlane) -> String {
    match column.description.as_deref().map(js::trim) {
        Some(purpose) if !purpose.is_empty() => format!(" (the column's purpose: {purpose})"),
        _ => String::new(),
    }
}

/// The question whether the step is done. `waits` is for a column only a person moves the task on from.
#[must_use]
pub fn workflow_step_condition(column: &Swimlane, route: &StepRoute, waits: bool) -> String {
    let name = &column.name;
    let line = route_line(route, name);
    if waits {
        let purpose = purpose_note(column);
        return format!(
            "The agent has finished what it can do alone in the {name} step{purpose}: what is left, if anything, waits on a person or on something outside the agent's control, such as a review or an approval. A person moves this card on, so a step that still waits for that counts as finished here. It is not finished while something the agent can still fix or do itself is left, such as a failing check or uncommitted work. The task's route: {line}."
        );
    }
    if route.is_last {
        return format!(
            "The {name} step is the last on the task's route ({line}). The task is finished when the agent's final message reports its work as done, not as still under way (a progress note such as \"running the tests now\" is not done), and {WAITS_ON_NO_ONE}. Anything the task's description asks of a column the route skips does not apply."
        );
    }
    let purpose = purpose_note(column);
    format!(
        "The work of the {name} step is done{purpose}, and {WAITS_ON_NO_ONE}. The task's route: {line}. Judge only the {name} step: anything the task's description asks of a later step, or of a column the route skips, does not apply here."
    )
}

/// What a step that is not done can be stuck on, when a nudge has advice for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkflowBlocker {
    Resource,
    MainFailsToo,
}

impl WorkflowBlocker {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Resource => "resource",
            Self::MainFailsToo => "main-fails-too",
        }
    }
}

/// The question for each blocker, in the order they are asked.
#[must_use]
pub fn workflow_blocker_conditions(
    column_name: &str,
    base_branch: &str,
) -> [(WorkflowBlocker, String); 2] {
    [
        (
            WorkflowBlocker::Resource,
            format!(
                "The agent's final message says a command, a test run, a build or the gate it ran for the {column_name} step was stopped, killed or failed because the machine ran low on memory or was too busy (other runs at the same time, a memory limit, a process reaper, timeouts under load), and not because of a mistake in the code."
            ),
        ),
        (
            WorkflowBlocker::MainFailsToo,
            format!(
                "The agent's final message says that some or all of the failures it is stuck on also happen on {base_branch} (the base branch, without this task's changes), so they are not caused by this task."
            ),
        ),
    ]
}

/// An automation that moves the task when its last line matches.
#[derive(Debug, Clone, PartialEq)]
pub struct StepExitRow {
    pub final_line: String,
    pub source: TextMatchSource,
    /// `None` when the board has no such column.
    pub target: Option<Swimlane>,
    pub condition_hold: Option<StepExitConditionHold>,
}

/// Why a row whose line matches does not move the task.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum StepExitConditionHold {
    /// Its Condition answered no.
    NotMet {
        row_name: String,
        reason: Option<String>,
    },
    /// Its Condition was not asked yet.
    Unasked { row_name: String },
}

/// What the rows that move the task make of the agent's last line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum StepExitVerdict {
    #[serde(rename_all = "camelCase")]
    Accepted {
        accepted: Is<true>,
        /// The step is done, and a person moves the task on.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        stops_here: bool,
    },
    Refused {
        accepted: Is<false>,
        reason: String,
    },
}

impl StepExitVerdict {
    const MOVES_ON: Self = Self::Accepted {
        accepted: Is,
        stops_here: false,
    };
    const STOPS_HERE: Self = Self::Accepted {
        accepted: Is,
        stops_here: true,
    };

    fn refused(reason: String) -> Self {
        Self::Refused {
            accepted: Is,
            reason,
        }
    }
}

/// The rows of a column that move the task by its last line. `condition_hold_of` says what holds a row.
pub fn column_exit_rows(
    rules: &dyn AutomationRules,
    turn_end_rows: &[ColumnAutomation],
    columns: &[Swimlane],
    column: &Swimlane,
    route: Option<Route<'_>>,
    mut condition_hold_of: impl FnMut(&ColumnAutomation) -> Option<StepExitConditionHold>,
) -> Vec<StepExitRow> {
    let mut exit_rows = Vec::new();
    for row in turn_end_rows {
        let Some(final_line) = row
            .final_line
            .as_ref()
            .filter(|_| rules.has_final_line(row))
        else {
            continue;
        };
        let Some(target) = turn_end_move_target(rules, row, columns, column, route) else {
            continue;
        };
        exit_rows.push(StepExitRow {
            condition_hold: condition_hold_of(row),
            final_line: final_line.clone(),
            source: text_match_source_of(Some(&row.text_match_source)),
            target: target.ok(),
        });
    }
    exit_rows
}

/// The names of the automations that move a task on from the column at a turn end.
#[must_use]
pub fn forward_move_row_names(
    rules: &dyn AutomationRules,
    turn_end_rows: &[ColumnAutomation],
    columns: &[Swimlane],
    column: &Swimlane,
    route: Option<Route<'_>>,
) -> Vec<String> {
    let moves_on = |row: &&ColumnAutomation| {
        turn_end_move_target(rules, row, columns, column, route)
            .and_then(Result::ok)
            .is_some_and(|target| is_forward_of(&target, column.position))
    };
    turn_end_rows
        .iter()
        .filter(moves_on)
        .map(|row| row.name.clone())
        .collect()
}

/// `None` for a row that moves nothing, or does not run in this column.
fn turn_end_move_target(
    rules: &dyn AutomationRules,
    row: &ColumnAutomation,
    columns: &[Swimlane],
    column: &Swimlane,
    route: Option<Route<'_>>,
) -> Option<Result<Swimlane, String>> {
    let automation_type = row
        .r#type
        .known()
        .filter(|kind| automation_moves_task(*kind))?;
    let facts = AutomationColumnFacts {
        auto_spawn: column.auto_spawn,
        role: role_of(column),
        reports_turn_end: None,
        reports_user_messages: None,
    };
    can_column_run(automation_type, &facts, AutomationTrigger::TurnEnd, None).ok()?;
    let requested = automation_move_target_name(automation_type, &row.config);
    Some(rules.resolve_move_target(columns, &column.id, requested, route))
}

fn matchable(row: &&StepExitRow) -> bool {
    text_match_can_match(Some(&row.final_line))
}

fn agent_exit_rows(exit_rows: &[StepExitRow]) -> Vec<&StepExitRow> {
    exit_rows
        .iter()
        .filter(matchable)
        .filter(|row| row.source != TextMatchSource::User)
        .collect()
}

fn is_forward(row: &StepExitRow, column: &Swimlane) -> bool {
    row.target
        .as_ref()
        .is_some_and(|target| is_forward_of(target, column.position))
}

fn has_user_forward_row(column: &Swimlane, exit_rows: &[StepExitRow]) -> bool {
    exit_rows
        .iter()
        .filter(matchable)
        .any(|row| row.source == TextMatchSource::User && is_forward(row, column))
}

/// Whether the agent's own last line can only send the task back, so a person moves it on.
#[must_use]
pub fn is_send_back_only(column: &Swimlane, exit_rows: &[StepExitRow]) -> bool {
    if has_user_forward_row(column, exit_rows) {
        return true;
    }
    let exits = agent_exit_rows(exit_rows);
    exits.iter().any(|row| row.target.is_some()) && !exits.iter().any(|row| is_forward(row, column))
}

const NO_FINAL_MESSAGE: &str = "the turn ended without a final message";

/// What the column's rows say of a step the judge found done. `None` when they leave it to the judge.
#[must_use]
pub fn step_exit_verdict(
    column: &Swimlane,
    exit_rows: &[StepExitRow],
    agent_reply: Option<&str>,
    waits: bool,
) -> Option<StepExitVerdict> {
    let exits = agent_exit_rows(exit_rows);
    let line = final_match_line(agent_reply);
    if exits.is_empty() {
        if !waits && !has_user_forward_row(column, exit_rows) {
            return None;
        }
        return Some(match line {
            None => StepExitVerdict::refused(NO_FINAL_MESSAGE.to_owned()),
            Some(_) => StepExitVerdict::STOPS_HERE,
        });
    }
    let matched: Vec<&StepExitRow> = line.map_or_else(Vec::new, |line| {
        let matches = |row: &&StepExitRow| text_match_matches(Some(&row.final_line), line);
        exits.iter().copied().filter(matches).collect()
    });
    if matched
        .iter()
        .any(|row| is_forward(row, column) && row.condition_hold.is_none())
    {
        return Some(StepExitVerdict::MOVES_ON);
    }
    let sends_back_to = matched
        .iter()
        .filter(|row| !is_forward(row, column))
        .find_map(|row| row.target.as_ref());
    if let (Some(line), Some(target)) = (line, sends_back_to) {
        return Some(StepExitVerdict::refused(format!(
            "the final line, \"{}\", sends the task back to {}",
            shown_final_line(line),
            target.name
        )));
    }
    let stops = waits || is_send_back_only(column, exit_rows);
    if !stops && !exits.iter().any(|row| is_forward(row, column)) {
        return None;
    }
    let Some(line) = line else {
        return Some(StepExitVerdict::refused(NO_FINAL_MESSAGE.to_owned()));
    };
    if stops {
        return Some(StepExitVerdict::STOPS_HERE);
    }
    let held = matched
        .iter()
        .filter(|row| is_forward(row, column))
        .find_map(|row| row.condition_hold.as_ref());
    Some(StepExitVerdict::refused(match held {
        Some(held) => condition_hold_reason(line, held),
        None => format!(
            "the final line, \"{}\", is not one {} moves the task on from",
            shown_final_line(line),
            column.name
        ),
    }))
}

fn condition_hold_reason(line: &str, held: &StepExitConditionHold) -> String {
    let quoted = format!("the final line, \"{}\",", shown_final_line(line));
    match held {
        StepExitConditionHold::Unasked { row_name } => {
            format!(
                "{quoted} moves the task on through {row_name} only once its Condition is checked at a turn end"
            )
        }
        StepExitConditionHold::NotMet { row_name, reason } => {
            let reason = reason.as_deref().map(js::trim).unwrap_or_default();
            let answer = if reason.is_empty() {
                String::new()
            } else {
                format!(": {reason}")
            };
            format!("{quoted} matches {row_name}, but its Condition answered no{answer}")
        }
    }
}
