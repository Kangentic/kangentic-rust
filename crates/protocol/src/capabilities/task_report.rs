//! What a finished task did, for the phone's report screen. It answers the `get_task_report` board tool.

use serde::Serialize;
use serde_json::Value;

use crate::events::payloads::{DiffFile, DiffFileStatus};
use crate::wire::record::{Fields, PayloadError, Record, named, record, required_list, text};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportVisit {
    pub started_at: String,
    pub duration_ms: f64,
}

/// One column the task went through.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportRouteColumn {
    pub swimlane_id: String,
    pub name: String,
    pub color: String,
    pub icon: Option<String>,
    /// A [`BoardColumnRole`](crate::events::payloads::BoardColumnRole), or one a newer desktop has.
    pub role: Option<String>,
    pub total_ms: f64,
    pub visits: Vec<TaskReportVisit>,
    /// How many there were, which can be more than are listed.
    pub visit_count: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportCommit {
    pub sha: String,
    pub subject: String,
    pub committed_at: String,
}

wire_enum! {
    /// Why a report lists no changes.
    TaskReportChangesEmptyReason {
        NoCommits = "no-commits",
        IndexingOff = "indexing-off",
        NotInClone = "not-in-clone",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportTotals {
    pub insertions: f64,
    pub deletions: f64,
    pub files_changed: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReportChanges {
    pub files: Vec<DiffFile>,
    /// How many there were, which can be more than are listed.
    pub file_count: f64,
    pub totals: Option<TaskReportTotals>,
    pub empty_reason: Option<TaskReportChangesEmptyReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TaskReportSummaryState {
    Written { text: String },
    Pending,
    Off,
    IndexingOff,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskReport {
    pub task_id: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub route: Vec<TaskReportRouteColumn>,
    pub commits: Option<Vec<TaskReportCommit>>,
    /// How many there were, which can be more than are listed.
    pub commit_count: Option<f64>,
    pub changes: Option<TaskReportChanges>,
    pub changes_error: Option<String>,
    pub summary_state: TaskReportSummaryState,
}

fn read_list<T>(
    list: &[Value],
    read: impl Fn(&Value, usize) -> Result<T, PayloadError>,
) -> Result<Vec<T>, PayloadError> {
    list.iter()
        .enumerate()
        .map(|(index, value)| read(value, index))
        .collect()
}

fn list_in<'a>(
    report: &'a Record,
    field: &str,
    context: &str,
) -> Result<&'a [Value], PayloadError> {
    required_list(
        report,
        field,
        &format!("{context} is missing an array \"{field}\""),
    )
}

/// The count sent, or how many are listed.
#[expect(clippy::cast_precision_loss, reason = "no list holds 2^53 entries")]
fn count_of<T>(report: &Record, field: &str, listed: &[T]) -> f64 {
    report
        .lenient(field, Value::as_f64)
        .unwrap_or(listed.len() as f64)
}

fn route_column(value: &Value, index: usize) -> Result<TaskReportRouteColumn, PayloadError> {
    let context = format!("task report route column {index}");
    let column = record(value, &context)?;
    let visits = read_list(list_in(column, "visits", &context)?, |visit, index| {
        let context = format!("{context} visit {index}");
        let visit = record(visit, &context)?;
        Ok(TaskReportVisit {
            started_at: visit.string("startedAt", &context)?,
            duration_ms: visit.number("durationMs", &context)?,
        })
    })?;
    Ok(TaskReportRouteColumn {
        swimlane_id: column.string("swimlaneId", &context)?,
        name: column.string("name", &context)?,
        color: column.string("color", &context)?,
        icon: column.lenient("icon", text),
        role: column.lenient("role", text),
        total_ms: column.number("totalMs", &context)?,
        visit_count: count_of(column, "visitCount", &visits),
        visits,
    })
}

fn commit(value: &Value, index: usize) -> Result<TaskReportCommit, PayloadError> {
    let context = format!("task report commit {index}");
    let commit = record(value, &context)?;
    Ok(TaskReportCommit {
        sha: commit.string("sha", &context)?,
        subject: commit.string("subject", &context)?,
        committed_at: commit.string("committedAt", &context)?,
    })
}

fn file(value: &Value, index: usize) -> Result<DiffFile, PayloadError> {
    let context = format!("task report file {index}");
    let file = record(value, &context)?;
    Ok(DiffFile {
        path: file.string("path", &context)?,
        // A letter from a newer desktop reads as modified, so one file cannot fail the report.
        status: file
            .lenient("status", named(DiffFileStatus::from_wire))
            .unwrap_or(DiffFileStatus::Modified),
        insertions: file.number("insertions", &context)?,
        deletions: file.number("deletions", &context)?,
        old_path: file.lenient("oldPath", text),
        binary: file.lenient("binary", Value::as_bool).unwrap_or(false),
    })
}

fn changes(value: Option<&Value>) -> Result<Option<TaskReportChanges>, PayloadError> {
    let changes = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(changes)) => changes,
        Some(_) => {
            return Err(PayloadError::new(
                "task report changes must be an object or null",
            ));
        }
    };
    let files = read_list(list_in(changes, "files", "task report changes")?, file)?;
    let totals = changes
        .get("totals")
        .and_then(Value::as_object)
        .map(|totals| {
            let context = "task report totals";
            Ok::<_, PayloadError>(TaskReportTotals {
                insertions: totals.number("insertions", context)?,
                deletions: totals.number("deletions", context)?,
                files_changed: totals.number("filesChanged", context)?,
            })
        })
        .transpose()?;
    Ok(Some(TaskReportChanges {
        file_count: count_of(changes, "fileCount", &files),
        files,
        totals,
        empty_reason: changes.lenient(
            "emptyReason",
            named(TaskReportChangesEmptyReason::from_wire),
        ),
    }))
}

/// A state from a newer desktop reads as pending.
fn summary_state(value: Option<&Value>) -> TaskReportSummaryState {
    let member = |field: &str| {
        value
            .and_then(|state| state.get(field))
            .and_then(Value::as_str)
    };
    match (member("kind"), member("text")) {
        (Some("written"), Some(text)) => TaskReportSummaryState::Written {
            text: text.to_owned(),
        },
        (Some("off"), _) => TaskReportSummaryState::Off,
        (Some("indexing-off"), _) => TaskReportSummaryState::IndexingOff,
        _ => TaskReportSummaryState::Pending,
    }
}

/// # Errors
/// When a part it needs is missing or bad. A part the desktop could not fill is `None`.
pub fn parse_task_report(payload: &Value) -> Result<TaskReport, PayloadError> {
    let context = "task report";
    let report = record(payload, context)?;
    let commits = report
        .get("commits")
        .and_then(Value::as_array)
        .map(|commits| read_list(commits, commit))
        .transpose()?;
    Ok(TaskReport {
        task_id: report.string("taskId", context)?,
        started_at: report.lenient("startedAt", text),
        ended_at: report.lenient("endedAt", text),
        route: read_list(list_in(report, "route", context)?, route_column)?,
        commit_count: commits
            .as_deref()
            .map(|commits| count_of(report, "commitCount", commits)),
        commits,
        changes: changes(report.get("changes"))?,
        changes_error: report.lenient("changesError", text),
        summary_state: summary_state(report.get("summaryState")),
    })
}
