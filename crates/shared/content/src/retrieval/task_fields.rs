//! `src/shared/retrieval/knowledge-graph-task-fields.ts`: what the Knowledge Graph knows about a task, as a
//! cell an agent reads and as a text a person reads.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use kangentic_i18n::{DateForm, Locale, Message, format_date, msg, text};
use kangentic_shared_types::{KnowledgeGraphNodeOutcome, Number};
use serde::{Deserialize, Serialize};

use crate::js::{self, filled};
use kangentic_shared_types::text_enum;

#[must_use]
pub const fn task_outcome_label(outcome: KnowledgeGraphNodeOutcome) -> Message {
    match outcome {
        KnowledgeGraphNodeOutcome::Done => msg!("Done", context: "task status"),
        KnowledgeGraphNodeOutcome::Active => msg!("Open", context: "task status"),
    }
}

/// A task's facts. Each is `None` when it was never recorded.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KnowledgeGraphTaskFacts {
    pub display_id: Option<Number>,
    pub sessions: Option<Number>,
    pub cost_usd: Option<Number>,
    pub duration_ms: Option<Number>,
    pub tokens: Option<Number>,
    pub outcome: Option<KnowledgeGraphNodeOutcome>,
    pub last_activity_ms: Option<Number>,
    pub region: Option<String>,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub files_changed: Option<Number>,
    pub lines_added: Option<Number>,
    pub lines_removed: Option<Number>,
    pub pr_number: Option<Number>,
    pub pr_state: Option<String>,
}

text_enum! {
    /// One fact as a column. The order is the one of the table an agent gets.
    pub enum KnowledgeGraphTaskField {
        Ticket = "ticket",
        CostUsd = "cost_usd",
        Duration = "duration",
        Tokens = "tokens",
        Sessions = "sessions",
        Files = "files",
        LinesAdded = "lines_added",
        LinesRemoved = "lines_removed",
        LastActive = "last_active",
        Outcome = "outcome",
        Pr = "pr",
        Region = "region",
        Agent = "agent",
        Model = "model",
    }
}

text_enum! {
    /// Whether a field is summed, grouped by, or a moment.
    pub enum KnowledgeGraphTaskFieldKind {
        Measure = "measure",
        Dimension = "dimension",
        Time = "time",
    }
}

/// `45m`, `2h`, `2h 10m`.
#[must_use]
pub fn format_task_duration(milliseconds: Number) -> String {
    let minutes = js::round(milliseconds.get() / 60_000.0);
    if minutes < 60.0 {
        return format!("{}m", Number::new(minutes));
    }
    let hours = Number::new((minutes / 60.0).floor());
    let remainder = minutes % 60.0;
    // A duration that is no number has no remainder either.
    if remainder == 0.0 || remainder.is_nan() {
        format!("{hours}h")
    } else {
        format!("{hours}h {}m", Number::new(remainder))
    }
}

/// `950`, `12k`, `3.1M`, `1.2B`.
///
/// A bug of the original, kept: 999,500 to 999,999 tokens read `1000k`, and just under a billion `1000M`.
#[must_use]
pub fn format_task_tokens(tokens: Number) -> String {
    let rounded = |unit: f64| js::round(tokens.get() / unit);
    let tenths = |unit: f64| Number::new(rounded(unit / 10.0) / 10.0);
    if tokens >= 1e9 {
        format!("{}B", tenths(1e9))
    } else if tokens >= 1e6 {
        format!("{}M", tenths(1e6))
    } else if tokens >= 1e3 {
        format!("{}k", Number::new(rounded(1e3)))
    } else {
        tokens.to_string()
    }
}

/// `$4.12`.
#[must_use]
pub fn format_task_cost(cost_usd: Number) -> String {
    format!("${}", js::to_fixed_2(cost_usd.get()))
}

fn pull_request_text(number: Number, state: Option<&str>, locale: Locale) -> String {
    let number = number.to_string();
    let shown = match filled(state) {
        None => text!("PR {number}", number = number),
        Some(state) => text!(
            "{state, select, open {PR {number} open} draft {PR {number} draft} merged {PR {number} merged} closed {PR {number} closed} other {PR {number} {state}}}",
            state = state,
            number = number,
        ),
    };
    shown.in_language(locale)
}

/// The moment on a clock in this time zone. `None` for one no date can name.
///
/// The original goes on to the year 275760. This stops at the end of December 30, 9999, which no activity
/// reaches. A date before the year 0 is written with another number of digits here.
fn moment(milliseconds: Number, time_zone: &TimeZone) -> Option<DateTime> {
    let whole = Number::new(milliseconds.get().trunc()).as_i64()?;
    let moment = Timestamp::from_millisecond(whole).ok()?;
    Some(time_zone.to_datetime(moment))
}

fn iso_date(milliseconds: Number) -> String {
    moment(milliseconds, &TimeZone::UTC)
        .map_or_else(String::new, |moment| moment.date().to_string())
}

fn texts(value: Option<Number>) -> Option<String> {
    value.map(|value| value.to_string())
}

impl KnowledgeGraphTaskField {
    #[must_use]
    pub const fn kind(self) -> KnowledgeGraphTaskFieldKind {
        match self {
            Self::CostUsd
            | Self::Duration
            | Self::Tokens
            | Self::Sessions
            | Self::Files
            | Self::LinesAdded
            | Self::LinesRemoved => KnowledgeGraphTaskFieldKind::Measure,
            Self::Ticket | Self::Outcome | Self::Pr | Self::Region | Self::Agent | Self::Model => {
                KnowledgeGraphTaskFieldKind::Dimension
            }
            Self::LastActive => KnowledgeGraphTaskFieldKind::Time,
        }
    }

    /// Whether it can be picked as a column. The ticket always leads the row.
    #[must_use]
    pub const fn is_selectable(self) -> bool {
        !matches!(self, Self::Ticket)
    }

    /// What the field means, for the agent.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Ticket => "the board ticket number the user sees on a card, written #529.",
            Self::CostUsd => "total USD the task spent across every one of its sessions.",
            Self::Duration => "total wall time the task ran, summed across its sessions.",
            Self::Tokens => "input plus output tokens across the task, as a compact count.",
            Self::Sessions => "how many separate agent conversations the task ran.",
            Self::Files => {
                "how many files the task's branch changed against its base, from git. Blank when the task never recorded it."
            }
            Self::LinesAdded => "lines of code the task's branch added against its base, from git.",
            Self::LinesRemoved => {
                "lines of code the task's branch removed against its base, from git."
            }
            Self::LastActive => {
                "the date of the task's most recent activity, as YYYY-MM-DD. Use this for anything about recency or a date window."
            }
            Self::Outcome => {
                "where the work ended up: done means it reached a Done column, active means it is still open on the board."
            }
            Self::Pr => {
                "the pull request linked to the task and its state, like \"PR 417 merged\". Write a pull request as PR 417, never #417, since #N always names a task."
            }
            Self::Region => {
                "the labelled area of the Knowledge Graph map the task sits in, which is derived from what its conversations are about."
            }
            Self::Agent => "the coding agent that ran the task's most recent session.",
            Self::Model => "the model that task's most recent session actually ran at.",
        }
    }

    /// The fact as the agent's table holds it. Empty when it was never recorded.
    #[must_use]
    pub fn cell(self, facts: &KnowledgeGraphTaskFacts) -> String {
        let written = match self {
            Self::Ticket => facts.display_id.map(|id| format!("#{id}")),
            Self::CostUsd => facts.cost_usd.map(|cost| js::to_fixed_2(cost.get())),
            Self::Duration => facts.duration_ms.map(format_task_duration),
            Self::Tokens => facts.tokens.map(format_task_tokens),
            Self::Sessions => texts(facts.sessions),
            Self::Files => texts(facts.files_changed),
            Self::LinesAdded => texts(facts.lines_added),
            Self::LinesRemoved => texts(facts.lines_removed),
            Self::LastActive => facts.last_activity_ms.map(iso_date),
            Self::Outcome => facts.outcome.map(|outcome| outcome.to_string()),
            Self::Pr => facts
                .pr_number
                .map(|number| match filled(facts.pr_state.as_deref()) {
                    Some(state) => format!("PR {number} {state}"),
                    None => format!("PR {number}"),
                }),
            Self::Region => facts.region.clone(),
            Self::Agent => facts.agent.clone(),
            Self::Model => facts.model.clone(),
        };
        written.unwrap_or_default()
    }

    /// The fact as a person reads it, or `None` when it was never recorded.
    ///
    /// `time_zone` is the reader's, for the date of the last activity. The original writes that date in the
    /// language of the computer and the rest in the language of the app. This takes one language.
    #[must_use]
    pub fn display(
        self,
        facts: &KnowledgeGraphTaskFacts,
        locale: Locale,
        time_zone: &TimeZone,
    ) -> Option<String> {
        match self {
            Self::CostUsd => facts.cost_usd.map(format_task_cost),
            Self::LinesAdded => facts.lines_added.map(|lines| format!("+{lines}")),
            Self::LinesRemoved => facts.lines_removed.map(|lines| format!("-{lines}")),
            Self::LastActive => facts
                .last_activity_ms
                .and_then(|milliseconds| moment(milliseconds, time_zone))
                .map(|moment| format_date(locale, DateForm::YearMonthDay, moment)),
            Self::Outcome => facts
                .outcome
                .map(|outcome| task_outcome_label(outcome).in_language(locale)),
            Self::Pr => facts
                .pr_number
                .map(|number| pull_request_text(number, facts.pr_state.as_deref(), locale)),
            Self::Region => facts.region.clone(),
            Self::Agent => facts.agent.clone(),
            Self::Model => facts.model.clone(),
            Self::Ticket | Self::Duration | Self::Tokens | Self::Sessions | Self::Files => {
                Some(self.cell(facts)).filter(|cell| !cell.is_empty())
            }
        }
    }

    /// What to sort the rows by, or `None` for a field with no order.
    #[must_use]
    pub const fn sort_value(self, facts: &KnowledgeGraphTaskFacts) -> Option<Number> {
        match self {
            Self::Ticket => facts.display_id,
            Self::CostUsd => facts.cost_usd,
            Self::Duration => facts.duration_ms,
            Self::Tokens => facts.tokens,
            Self::Sessions => facts.sessions,
            Self::Files => facts.files_changed,
            Self::LinesAdded => facts.lines_added,
            Self::LinesRemoved => facts.lines_removed,
            Self::LastActive => facts.last_activity_ms,
            Self::Outcome | Self::Pr | Self::Region | Self::Agent | Self::Model => None,
        }
    }
}

/// The fields every row has the same cell for, so a table can say them once. The ticket is never one, and
/// one row alone has none.
#[must_use]
pub fn constant_fields(rows: &[KnowledgeGraphTaskFacts]) -> Vec<KnowledgeGraphTaskField> {
    let [first, others @ ..] = rows else {
        return Vec::new();
    };
    if others.is_empty() {
        return Vec::new();
    }
    let is_constant = |field: &KnowledgeGraphTaskField| {
        let cell = field.cell(first);
        *field != KnowledgeGraphTaskField::Ticket
            && others.iter().all(|row| field.cell(row) == cell)
    };
    KnowledgeGraphTaskField::ALL
        .iter()
        .copied()
        .filter(is_constant)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    #[test]
    fn has_the_same_fields() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "task-fields") {
            let fields: Vec<_> = KnowledgeGraphTaskField::ALL
                .iter()
                .map(|field| {
                    json!({
                        "key": field,
                        "kind": field.kind(),
                        "selectable": field.is_selectable(),
                        "describe": field.describe(),
                    })
                })
                .collect();
            let labels = [
                KnowledgeGraphNodeOutcome::Done,
                KnowledgeGraphNodeOutcome::Active,
            ]
            .map(|outcome| task_outcome_label(outcome).id());
            case.assert_returns(&(fields, labels));
        }
    }

    #[test]
    fn writes_the_facts() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "task-facts") {
            let facts: KnowledgeGraphTaskFacts = case.argument(0);
            let written: Vec<_> = KnowledgeGraphTaskField::ALL
                .iter()
                .map(|field| {
                    (
                        field.cell(&facts),
                        field.display(&facts, Locale::En, &TimeZone::UTC),
                        field.sort_value(&facts),
                    )
                })
                .collect();
            case.assert_returns(&written);
        }
    }

    #[test]
    fn dates_the_last_activity_on_the_readers_clock() {
        let new_york = TimeZone::get("America/New_York").unwrap();
        for case in load(env!("CARGO_MANIFEST_DIR"), "last-activity-in-new-york") {
            let facts = KnowledgeGraphTaskFacts {
                last_activity_ms: Some(case.argument(0)),
                ..KnowledgeGraphTaskFacts::default()
            };
            let field = KnowledgeGraphTaskField::LastActive;
            case.assert_returns(&(
                field.cell(&facts),
                field.display(&facts, Locale::En, &new_york),
            ));
        }
    }

    /// A recording hands NaN and the infinities over as `null`. The original's `remainder ? ... : ...` has no
    /// minutes for either.
    #[test]
    fn writes_a_duration_that_is_no_number() {
        assert_eq!(format_task_duration(Number::new(f64::NAN)), "NaNh");
        assert_eq!(
            format_task_duration(Number::new(f64::INFINITY)),
            "Infinityh"
        );
    }

    #[test]
    fn finds_what_never_varies() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "constant-task-fields") {
            let rows: Vec<KnowledgeGraphTaskFacts> = case.argument(0);
            case.assert_returns(&constant_fields(&rows));
        }
    }
}
