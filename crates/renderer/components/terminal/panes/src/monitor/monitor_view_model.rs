//! What the monitor shows of its rows: which state each is in, which are left after the filters, and in what order.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::HashSet;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_i18n::{compare_text, t};
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ActivityReason, MonitorGroupBy, MonitorSessionRow, MonitorSort, MonitorStateBucket,
    MonitorView, OrUnknown, SessionStatus,
};
use kangentic_ui_board::activity::activity_line::{ActivityLineInput, activity_line_sort_value};
use kangentic_ui_board::activity::agent_wait::agent_activity_mark;
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_stores_board::Shared;

pub type MonitorRow = Shared<MonitorSessionRow>;

/// What waits for the person comes first.
const BUCKET_ORDER: [MonitorStateBucket; 4] = [
    MonitorStateBucket::NeedsYou,
    MonitorStateBucket::Working,
    MonitorStateBucket::Idle,
    MonitorStateBucket::Finished,
];

/// The name of a state, in the words the board has for it.
#[must_use]
fn bucket_label(bucket: MonitorStateBucket) -> String {
    match bucket {
        MonitorStateBucket::NeedsYou => t!("Idle", context: "Agent status"),
        MonitorStateBucket::Working => t!("Active", context: "Agent status"),
        MonitorStateBucket::Idle => t!("Paused", context: "Agent status"),
        MonitorStateBucket::Finished => t!("Recently finished"),
    }
}

/// The state of a row. An agent that ends its own call is about to be gone, so it does not wait for the person, as
/// in the Activity column.
#[must_use]
pub fn bucket_of(row: &MonitorSessionRow) -> MonitorStateBucket {
    match row.status {
        SessionStatus::Exited => return MonitorStateBucket::Finished,
        SessionStatus::Suspended | SessionStatus::Queued => return MonitorStateBucket::Idle,
        SessionStatus::Running => {}
    }
    let in_own_call = matches!(
        row.activity_reason,
        Some(ActivityReason::Idle {
            in_own_call: Some(true),
            ..
        })
    );
    if !requires_user_interaction(row.activity) || in_own_call {
        MonitorStateBucket::Working
    } else {
        MonitorStateBucket::NeedsYou
    }
}

/// The mark of a row with an agent. A Command Terminal has marks of its own, and none that names a wait.
#[must_use]
pub fn monitor_activity_mark(row: &MonitorSessionRow, needs_you: bool) -> ActivityMarkName {
    if row.is_command_terminal {
        return if needs_you {
            ActivityMarkName::TerminalIdle
        } else {
            ActivityMarkName::TerminalWorking
        };
    }
    if !needs_you {
        return ActivityMarkName::AgentWorking;
    }
    match agent_activity_mark(row.activity, row.activity_reason.as_ref()) {
        ActivityMarkName::AgentWorking => ActivityMarkName::AgentIdle,
        mark => mark,
    }
}

/// Whether an agent is on it now. One that waits for the person is.
#[must_use]
pub fn is_live_bucket(bucket: MonitorStateBucket) -> bool {
    matches!(
        bucket,
        MonitorStateBucket::Working | MonitorStateBucket::NeedsYou
    )
}

/// What a card has under its title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorSlotKind {
    /// What the agent said.
    Trail,
    Description,
    /// The last lines of its terminal.
    Peek,
}

impl MonitorSlotKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trail => "trail",
            Self::Description => "description",
            Self::Peek => "peek",
        }
    }
}

/// Which of the three a row gets. The card asks it, and so does what tells the main process whose terminals to read.
///
/// `shows_trail` is whether the Card Preview is one of the two that show the agent. What an agent said stays after it
/// is gone, so a row without an agent shows what its task is.
#[must_use]
pub fn monitor_slot_kind(
    row: &MonitorSessionRow,
    shows_trail: bool,
    has_trail: bool,
) -> MonitorSlotKind {
    if shows_trail && is_live_bucket(bucket_of(row)) {
        return if has_trail {
            MonitorSlotKind::Trail
        } else {
            MonitorSlotKind::Peek
        };
    }
    // As it was written, so one of nothing but Markdown counts and shows as an empty line.
    match row.description.as_deref() {
        None | Some("") => MonitorSlotKind::Peek,
        Some(_) => MonitorSlotKind::Description,
    }
}

/// A row, for the line both the board and the monitor say about a session.
#[must_use]
pub fn monitor_line_input(
    row: &MonitorSessionRow,
    reason_started_at: Option<f64>,
    reason_settled: bool,
) -> ActivityLineInput {
    ActivityLineInput {
        status: row.status,
        activity: row.activity,
        reason: row.activity_reason.clone(),
        suspended_by: row.suspended_by.as_ref().and_then(OrUnknown::known),
        exited_at: row.exited_at.clone(),
        is_command_terminal: row.is_command_terminal,
        reason_started_at,
        reason_settled,
    }
}

/// Sorts the Activity column by state, and the waits by how long they are.
#[must_use]
pub fn monitor_activity_sort_value(row: &MonitorSessionRow) -> f64 {
    activity_line_sort_value(&monitor_line_input(row, None, false))
}

/// Whether the row waits for the person, for its amber edge. Unlike [`bucket_of`], it is so for an agent that ends
/// its own call too, as in the original.
#[must_use]
pub fn needs_user(row: &MonitorSessionRow) -> bool {
    row.status == SessionStatus::Running && requires_user_interaction(row.activity)
}

/// A time the app wrote, which is always in UTC.
fn millis(time: &str) -> Option<i64> {
    js::parse_date(time, &TimeZone::UTC)
}

fn matches_text(row: &MonitorSessionRow, needle: &str) -> bool {
    let number = row
        .display_id
        .map(|id| format!("#{id}"))
        .unwrap_or_default();
    let mut fields = vec![
        row.task_title.as_str(),
        row.project_name.as_str(),
        row.column_name.as_str(),
        row.agent_name.as_deref().unwrap_or_default(),
        row.model_display_name.as_deref().unwrap_or_default(),
        number.as_str(),
    ];
    fields.extend(row.labels.iter().map(String::as_str));
    fields.join(" ").to_lowercase().contains(needle)
}

/// The rows that the view's filters leave.
#[must_use]
pub fn filter_rows(rows: &[MonitorRow], view: &MonitorView) -> Vec<MonitorRow> {
    let needle = js::trim(&view.text_filter).to_lowercase();
    let is_left = |row: &&MonitorRow| {
        let bucket = bucket_of(row);
        (!view.live_only || is_live_bucket(bucket))
            && (view.state_filter.is_empty()
                || view.state_filter.iter().any(|state| *state == bucket))
            && (view.project_filter.is_empty() || view.project_filter.contains(&row.project_id))
            && (needle.is_empty() || matches_text(row, &needle))
    };
    rows.iter().filter(is_left).cloned().collect()
}

/// The rows of the picked projects, for the numbers above the list, which follow no other filter.
#[must_use]
pub fn apply_project_scope<'a>(
    rows: &'a [MonitorRow],
    project_filter: &[String],
) -> Cow<'a, [MonitorRow]> {
    if project_filter.is_empty() {
        return Cow::Borrowed(rows);
    }
    let is_picked = |row: &&MonitorRow| project_filter.contains(&row.project_id);
    Cow::Owned(rows.iter().filter(is_picked).cloned().collect())
}

/// Sorts by when each began. One whose time cannot be read began first of all.
#[must_use]
pub fn sort_rows(rows: &[MonitorRow], sort: &OrUnknown<MonitorSort>) -> Vec<MonitorRow> {
    let started_at = |row: &MonitorRow| millis(&row.started_at).unwrap_or(0);
    let mut sorted = rows.to_vec();
    if *sort == MonitorSort::RecentlyStarted {
        sorted.sort_by_key(|row| Reverse(started_at(row)));
    } else {
        sorted.sort_by_key(started_at);
    }
    sorted
}

/// What stands over a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupLabel {
    State(MonitorStateBucket),
    Project(String),
}

impl GroupLabel {
    /// In the language of the window now.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::State(bucket) => bucket_label(*bucket),
            Self::Project(name) => name.clone(),
        }
    }

    /// A project without a name has nothing over its group.
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, Self::Project(name) if name.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MonitorGroup {
    /// The state or the id of the project.
    pub key: String,
    pub label: GroupLabel,
    pub rows: Vec<MonitorRow>,
}

/// Puts the rows in groups, in the order they come. The states have a fixed order, and the projects that of their names.
#[must_use]
pub fn group_rows(rows: &[MonitorRow], group_by: &OrUnknown<MonitorGroupBy>) -> Vec<MonitorGroup> {
    let by_state = *group_by == MonitorGroupBy::State;
    let mut groups: IndexMap<String, MonitorGroup> = IndexMap::new();
    for row in rows {
        let bucket = bucket_of(row);
        let key = if by_state {
            bucket.as_str()
        } else {
            &row.project_id
        };
        if let Some(group) = groups.get_mut(key) {
            group.rows.push(row.clone());
            continue;
        }
        let label = if by_state {
            GroupLabel::State(bucket)
        } else {
            GroupLabel::Project(row.project_name.clone())
        };
        let group = MonitorGroup {
            key: key.to_owned(),
            label,
            rows: vec![row.clone()],
        };
        groups.insert(key.to_owned(), group);
    }
    let mut ordered: Vec<MonitorGroup> = groups.into_values().collect();
    ordered.sort_by(|left, right| match (&left.label, &right.label) {
        (GroupLabel::State(left), GroupLabel::State(right)) => {
            place_of(*left).cmp(&place_of(*right))
        }
        (left, right) => compare_text(&left.text(), &right.text()),
    });
    ordered
}

fn place_of(bucket: MonitorStateBucket) -> Option<usize> {
    BUCKET_ORDER.iter().position(|each| *each == bucket)
}

/// One line of the list that is drawn only while it is in view.
#[derive(Debug, Clone, PartialEq)]
pub enum MonitorRenderUnit {
    Header {
        key: String,
        label: GroupLabel,
        count: usize,
    },
    /// As many cards as fit beside each other.
    Row { key: String, rows: Vec<MonitorRow> },
}

impl MonitorRenderUnit {
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::Header { key, .. } | Self::Row { key, .. } => key,
        }
    }
}

/// The lines of the groups, with `columns` cards on each.
#[must_use]
pub fn to_render_units(groups: &[MonitorGroup], columns: usize) -> Vec<MonitorRenderUnit> {
    let mut units = Vec::new();
    for group in groups {
        if !group.label.is_empty() {
            units.push(MonitorRenderUnit::Header {
                key: format!("header:{}", group.key),
                label: group.label.clone(),
                count: group.rows.len(),
            });
        }
        units.extend(
            group
                .rows
                .chunks(columns.max(1))
                .map(|rows| MonitorRenderUnit::Row {
                    key: format!("row:{}:{}", group.key, rows[0].session_id),
                    rows: rows.to_vec(),
                }),
        );
    }
    units
}

/// The numbers above the list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MonitorSummary {
    pub needs_you: usize,
    pub working: usize,
    pub idle: usize,
    pub finished: usize,
    /// Projects with something that runs or waits for its turn.
    pub project_count: usize,
    /// When the agent that waits longest began to, in milliseconds.
    pub oldest_needs_you_since: Option<f64>,
    pub working_project_count: usize,
    /// When an agent last stopped working, in milliseconds. A paused one has no such time.
    pub last_active_at: Option<f64>,
}

#[must_use]
pub fn summarize(rows: &[MonitorRow]) -> MonitorSummary {
    let mut summary = MonitorSummary::default();
    let mut projects = HashSet::new();
    let mut working_projects = HashSet::new();
    let later = |last: Option<f64>, at: f64| Some(last.map_or(at, |last| last.max(at)));
    for row in rows {
        if matches!(row.status, SessionStatus::Running | SessionStatus::Queued) {
            projects.insert(row.project_id.as_str());
        }
        match bucket_of(row) {
            MonitorStateBucket::NeedsYou => {
                summary.needs_you += 1;
                if let Some(
                    ActivityReason::Idle { since, .. } | ActivityReason::Permission { since, .. },
                ) = &row.activity_reason
                {
                    let since = since.get();
                    let oldest = summary.oldest_needs_you_since;
                    summary.oldest_needs_you_since =
                        Some(oldest.map_or(since, |oldest| oldest.min(since)));
                    summary.last_active_at = later(summary.last_active_at, since);
                }
            }
            MonitorStateBucket::Working => {
                summary.working += 1;
                working_projects.insert(row.project_id.as_str());
            }
            MonitorStateBucket::Idle => summary.idle += 1,
            MonitorStateBucket::Finished => {
                summary.finished += 1;
                if let Some(exited) = row.exited_at.as_deref().and_then(millis) {
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "a time of today is far below 2^53"
                    )]
                    let exited = exited as f64;
                    summary.last_active_at = later(summary.last_active_at, exited);
                }
            }
        }
    }
    summary.project_count = projects.len();
    summary.working_project_count = working_projects.len();
    summary
}
