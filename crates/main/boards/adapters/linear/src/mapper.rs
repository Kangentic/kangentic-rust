//! Turns Linear's issues into the app's.

use std::collections::{HashMap, HashSet};

use kangentic_shared_types::{ExternalIssue, ExternalIssueStateCategory, ExternalSource, Number};
use serde_json::Value;

use crate::answer::{field, filled, list, number, text};
use crate::error::BoardError;
use crate::js::trim;
use crate::shared::mapping::extract_inline_image_urls;

/// The priorities, named as the app names its own.
fn priority_name(priority: Number) -> Option<&'static str> {
    [
        (1.0, "Urgent"),
        (2.0, "High"),
        (3.0, "Medium"),
        (4.0, "Low"),
    ]
    .into_iter()
    .find_map(|(level, name)| (priority == level).then_some(name))
}

/// `buildLinearDetailsBlock`: what the app has no field for, at the end of the text.
fn details_block(issue: &Value) -> String {
    let priority = number(&issue["priority"]).unwrap_or(Number::ZERO);
    let mut lines = Vec::new();
    if let Some(label) = filled(&issue["priorityLabel"]).filter(|_| priority > 0.0) {
        lines.push(format!("- **Priority**: {label}"));
    }
    if let Some(project) = filled(&issue["project"]["name"]) {
        lines.push(format!("- **Project**: {project}"));
    }
    let cycle = &issue["cycle"];
    if !cycle.is_null() {
        let name = trim(cycle["name"].as_str().unwrap_or_default());
        if name.is_empty() {
            let cycle = number(&cycle["number"]).unwrap_or(Number::ZERO);
            lines.push(format!("- **Cycle**: Cycle {cycle}"));
        } else {
            lines.push(format!("- **Cycle**: {name}"));
        }
    }
    if let Some(estimate) = number(&issue["estimate"]) {
        let points = if estimate == 1.0 { "point" } else { "points" };
        lines.push(format!("- **Estimate**: {estimate} {points}"));
    }
    if let Some(due) = filled(&issue["dueDate"]) {
        lines.push(format!("- **Due**: {due}"));
    }
    if lines.is_empty() {
        return String::new();
    }
    format!("## Linear\n\n{}", lines.join("\n"))
}

/// `mapLinearIssues`. `state_order` has the place of each state on the board, and `now` names an image that
/// has no name of its own.
pub(super) fn map_issues(
    issues: &[Value],
    state_order: &HashMap<String, usize>,
    already_imported: &HashSet<String>,
    now: i64,
) -> Result<Vec<ExternalIssue>, BoardError> {
    issues
        .iter()
        .map(|issue| map_issue(issue, state_order, already_imported, now))
        .collect()
}

fn map_issue(
    issue: &Value,
    state_order: &HashMap<String, usize>,
    already_imported: &HashSet<String>,
    now: i64,
) -> Result<ExternalIssue, BoardError> {
    let id = text(&issue["id"]);
    let description = trim(issue["description"].as_str().unwrap_or_default());
    let details = details_block(issue);
    let parts: Vec<&str> = [description, &details]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    let state = &issue["state"];
    let state_order = state_order.get(&text(field(state, "id")?));
    let is_closed = matches!(
        state["type"].as_str(),
        Some("completed" | "canceled" | "duplicate")
    );
    let labels = list(&issue["labels"], "nodes")?;
    let assignee = &issue["assignee"];
    Ok(ExternalIssue {
        already_imported: already_imported.contains(&id),
        external_id: id,
        external_source: ExternalSource::Linear.into(),
        external_url: text(&issue["url"]),
        title: filled(&issue["title"]).unwrap_or("(untitled)").to_owned(),
        body: parts.join("\n\n"),
        labels: labels
            .iter()
            .filter_map(|label| filled(&label["name"]))
            .map(str::to_owned)
            .collect(),
        assignee: filled(&assignee["displayName"])
            .or(filled(&assignee["name"]))
            .map(str::to_owned),
        state: text(&state["name"]),
        state_category: if is_closed {
            ExternalIssueStateCategory::Closed.into()
        } else {
            ExternalIssueStateCategory::Open.into()
        },
        work_item_type: None,
        display_id: issue["identifier"].as_str().map(str::to_owned),
        priority: number(&issue["priority"])
            .and_then(priority_name)
            .map(str::to_owned),
        due_date: None,
        state_order: state_order.map(|place| Number::new(*place as f64)),
        created_at: text(&issue["createdAt"]),
        updated_at: text(&issue["updatedAt"]),
        attachment_count: Number::new(extract_inline_image_urls(description, now).len() as f64),
        file_attachments: None,
    })
}
