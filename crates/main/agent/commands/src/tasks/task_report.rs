//! What a task's report says, short enough to send: `task-report-commands.ts`.

use kangentic_shared_types::{
    GitTaskChangesFile, GitTaskChangesResult, TaskReport, TaskReportRouteColumn,
};
use serde_json::{Map, Value, json};

use crate::app::TaskReportOptions;
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::to_text;
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::task_resolver::resolve_task;

const MAX_FILES: usize = 200;
const MAX_COMMITS: usize = 100;
const MAX_VISITS: usize = 50;

fn route_column(column: &TaskReportRouteColumn) -> Value {
    let visits: Vec<Value> = column
        .visits
        .iter()
        .take(MAX_VISITS)
        .map(|visit| json!({ "startedAt": visit.started_at, "durationMs": visit.duration_ms }))
        .collect();
    json!({
        "swimlaneId": column.swimlane_id,
        "name": column.name,
        "color": column.color,
        "icon": column.icon,
        "role": column.role,
        "totalMs": column.total_ms,
        "visits": visits,
        "visitCount": column.visits.len(),
    })
}

fn changed_file(file: &GitTaskChangesFile) -> Value {
    let mut entry = json!({
        "path": file.path,
        "status": file.status,
        "insertions": file.insertions,
        "deletions": file.deletions,
    });
    if let Some(old_path) = &file.old_path {
        entry["oldPath"] = json!(old_path);
    }
    entry["binary"] = json!(file.binary);
    entry
}

fn all_changes(changes: &GitTaskChangesResult) -> Value {
    let totals = changes.totals.as_ref().filter(|_| changes.range.is_some());
    let totals = totals.map(|totals| {
        json!({
            "insertions": totals.insertions,
            "deletions": totals.deletions,
            "filesChanged": totals.files_changed,
        })
    });
    let files: Vec<Value> = changes
        .files
        .iter()
        .take(MAX_FILES)
        .map(changed_file)
        .collect();
    json!({
        "files": files,
        "fileCount": changes.files.len(),
        "totals": totals,
        "emptyReason": changes.empty_reason,
    })
}

/// `toTaskReportWire`: the report as a phone reads it (`TaskReportWire` of the protocol). `changes` is what the
/// task changed, or why that is not known.
#[must_use]
pub fn to_task_report_wire(
    task_id: &str,
    report: &TaskReport,
    changes: std::result::Result<&GitTaskChangesResult, &str>,
) -> Map<String, Value> {
    let commits = report.knowledge.as_ref().map(|knowledge| {
        let commits = knowledge.commits.iter().take(MAX_COMMITS);
        let commit = commits.map(|commit| {
            json!({ "sha": commit.sha, "subject": commit.subject, "committedAt": commit.committed_at })
        });
        commit.collect::<Vec<Value>>()
    });
    let route: Vec<Value> = report.route.iter().map(route_column).collect();
    let commit_count = report
        .knowledge
        .as_ref()
        .map(|knowledge| knowledge.commit_count);
    [
        ("taskId", json!(task_id)),
        ("startedAt", json!(report.started_at)),
        ("endedAt", json!(report.ended_at)),
        ("route", json!(route)),
        ("commits", json!(commits)),
        ("commitCount", json!(commit_count)),
        ("changes", json!(changes.ok().map(all_changes))),
        ("changesError", json!(changes.err())),
        ("summaryState", json!(report.summary_state)),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect()
}

/// `get_task_report`
pub(crate) async fn get_task_report(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let task_id = params
        .given("taskId")
        .filter(|id| id.is_number() || id.is_string());
    let task_id = task_id.map(|id| to_text(Some(id))).unwrap_or_default();
    if task_id.is_empty() {
        return decline("taskId is required");
    }
    let task = resolve_task(&context.tasks(&*context.database()?), &task_id)?;
    let Some(task) = task else {
        return decline(format!("Task \"{task_id}\" not found"));
    };
    let reports = &context.app.task_reports;
    let options = TaskReportOptions {
        commit_limit: Some(MAX_COMMITS),
        without_ledger: true,
        without_index: false,
    };
    let changes = async {
        reports.changes(&task.id).await.map_err(|error| {
            let reporter = &context.app.reports;
            reporter.report(&error, "get_task_report", Some("changes"), false);
            error.to_string()
        })
    };
    let (report, changes) =
        futures_util::future::join(reports.read(&task.id, options), changes).await;
    let report = report?;
    let changes = changes.as_ref().map_err(String::as_str);
    let mut data = to_task_report_wire(&task.id, &report, changes);
    let activity = report.activity.as_ref().map(|activity| {
        json!({
            "activeMs": activity.active_ms,
            "waitingMs": activity.waiting_ms,
            "approvalMs": activity.approval_ms,
        })
    });
    data.insert("activity".to_owned(), json!(activity));
    data.insert("agents".to_owned(), json!(report.agents));
    data.insert("agentsTotal".to_owned(), json!(report.totals.agents));
    data.insert(
        "agentTokenSource".to_owned(),
        json!(report.agent_token_source),
    );
    Ok(CommandResponse::data(Value::Object(data)))
}
