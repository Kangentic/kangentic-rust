//! Turns Asana's tasks into the app's issues: `mapper.ts`.

use std::collections::HashSet;

use kangentic_boards_shared::shared::mapping::extract_inline_image_urls;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{ExternalIssue, ExternalIssueStateCategory, ExternalSource, Number};
use serde_json::Value;

use crate::answer::{filled, items, number, text};
use crate::js::EPOCH;

/// `mapAsanaTasks`
pub(super) fn map_tasks(
    tasks: &[Value],
    already_imported: &HashSet<String>,
    now: i64,
) -> Vec<ExternalIssue> {
    let map = |task: &Value| {
        let mut issue = map_one(task, now);
        issue.already_imported = already_imported.contains(&issue.external_id);
        issue
    };
    tasks.iter().map(map).collect()
}

fn map_one(task: &Value, now: i64) -> ExternalIssue {
    let id = text(&task["gid"]);
    let due = filled(&task["due_on"]).map(|due| format!("**Due:** {due}"));
    let body = [
        trim(task["notes"].as_str().unwrap_or_default()).to_owned(),
        custom_fields_block(items(&task["custom_fields"])),
        due.unwrap_or_default(),
    ];
    let body: Vec<String> = body.into_iter().filter(|part| !part.is_empty()).collect();
    // An image in the text is an `<img>` in `html_notes`, and nothing in `notes`.
    let images =
        extract_inline_image_urls(task["html_notes"].as_str().unwrap_or_default(), now).len();
    let (state, state_category) = if task["completed"] == true {
        ("closed", ExternalIssueStateCategory::Closed)
    } else {
        ("open", ExternalIssueStateCategory::Open)
    };
    let created_at = task["created_at"].as_str();
    ExternalIssue {
        external_source: ExternalSource::Asana.into(),
        external_url: task["permalink_url"]
            .as_str()
            .map_or_else(|| format!("https://app.asana.com/0/0/{id}"), str::to_owned),
        external_id: id,
        title: task["name"].as_str().unwrap_or("(untitled)").to_owned(),
        body: body.join("\n\n"),
        labels: names(items(&task["tags"])),
        assignee: task["assignee"]["name"].as_str().map(str::to_owned),
        state: state.to_owned(),
        state_category: state_category.into(),
        work_item_type: items(&task["memberships"])
            .iter()
            .find_map(|membership| filled(&membership["section"]["name"]))
            .map(str::to_owned),
        display_id: None,
        priority: None,
        due_date: None,
        state_order: None,
        created_at: created_at.unwrap_or(EPOCH).to_owned(),
        updated_at: task["modified_at"]
            .as_str()
            .or(created_at)
            .unwrap_or(EPOCH)
            .to_owned(),
        already_imported: false,
        attachment_count: Number::new(
            number(&task["num_attachments"]).map_or(0.0, Number::get) + images as f64,
        ),
        file_attachments: None,
    }
}

/// Every name that has something in it.
fn names(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .filter_map(|row| filled(&row["name"]))
        .map(str::to_owned)
        .collect()
}

fn custom_fields_block(fields: &[Value]) -> String {
    let lines: Vec<String> = fields.iter().filter_map(render_field).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("## Custom Fields\n\n{}", lines.join("\n"))
}

fn render_field(field: &Value) -> Option<String> {
    let name = trim(field["name"].as_str()?);
    let value = field_value(field).filter(|_| !name.is_empty())?;
    Some(format!("- **{name}**: {value}"))
}

/// `extractFieldValue`
fn field_value(field: &Value) -> Option<String> {
    filled(&field["display_value"])
        .or_else(|| filled(&field["text_value"]))
        .map(str::to_owned)
        .or_else(|| number(&field["number_value"]).map(|number| number.to_string()))
        .or_else(|| filled(&field["enum_value"]["name"]).map(str::to_owned))
        .or_else(|| {
            let names = names(items(&field["multi_enum_values"]));
            (!names.is_empty()).then(|| names.join(", "))
        })
        .or_else(|| filled(&field["date_value"]["date"]).map(str::to_owned))
}
