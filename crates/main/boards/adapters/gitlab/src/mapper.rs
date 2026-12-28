//! Turns GitLab's issues into the app's: `mapper.ts`.

use std::collections::HashSet;
use std::sync::LazyLock;

use kangentic_boards_shared::shared::mapping::extract_inline_image_urls;
use kangentic_shared_domain::js::{SPACE, capitalize, trim};
use kangentic_shared_types::{
    ExternalIssue, ExternalIssueStateCategory, ExternalSource, ImportSourceScopeKind, Number,
};
use regex::{Captures, Regex};
use serde_json::Value;

use super::status::status_for;
use crate::answer::{filled, id_text, items, number, text};
use crate::js::pattern;
use crate::service::server_label;

/// What the issues of one page have in common.
pub(super) struct GitLabPage<'call> {
    pub(super) base: &'call str,
    pub(super) scope_kind: ImportSourceScopeKind,
    pub(super) label_lists: &'call [String],
    pub(super) already_imported: &'call HashSet<String>,
    pub(super) now: i64,
}

/// `gitLabExternalId`
pub(super) fn external_id(base: &str, issue: &Value) -> String {
    format!("{}:{}", server_label(base), id_text(&issue["id"]))
}

/// `projectPathOf`
fn project_path_of<'issue>(issue: &'issue Value, base: &str) -> Option<&'issue str> {
    if let Some((path, _)) =
        filled(&issue["references"]["full"]).and_then(|full| full.rsplit_once('#'))
    {
        return Some(path);
    }
    let rest = issue["web_url"]
        .as_str()?
        .strip_prefix(base)?
        .strip_prefix('/')?;
    let (path, _) = rest.split_once("/-/")?;
    Some(path).filter(|path| !path.is_empty())
}

/// `typeName`
fn type_name(issue: &Value) -> Option<String> {
    let kind = issue["type"]
        .as_str()
        .or_else(|| issue["issue_type"].as_str());
    let kind = kind.unwrap_or_default().to_lowercase();
    let (first, _) = kind.char_indices().nth(1).unwrap_or((kind.len(), ' '));
    let (first, rest) = kind.split_at(first);
    // `issue`, `task`, `incident` and `test_case` come out as the original's own names for them.
    (!kind.is_empty()).then(|| format!("{}{}", capitalize(first), rest.replace('_', " ")))
}

/// `normalizeDescription`: drops the sizes of images, and gives uploaded files the address of their project.
pub(super) fn normalize_description(
    description: &str,
    base: &str,
    project_path: Option<&str>,
) -> String {
    static SIZED: LazyLock<Regex> =
        LazyLock::new(|| pattern(&format!(r"(!\[[^\]]*\]\([^){SPACE}]+\))\{{[^}}\n]*\}}")));
    static UPLOAD: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r#"(^|[("'{SPACE}])/uploads/([0-9a-f]{{16,}})/([^){SPACE}"']+)"#
        ))
    });
    let body = SIZED.replace_all(description, "$1");
    let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
        return body.into_owned();
    };
    let full = |found: &Captures<'_>| {
        format!(
            "{}{base}/{project_path}/uploads/{}/{}",
            &found[1], &found[2], &found[3]
        )
    };
    UPLOAD.replace_all(&body, full).into_owned()
}

/// `gitLabSection`: what the app has no field for.
pub(super) fn section(issue: &Value) -> String {
    let title = |value: &Value| {
        let title = trim(value["title"].as_str().unwrap_or_default());
        Some(title.to_owned()).filter(|title| !title.is_empty())
    };
    let iteration = &issue["iteration"];
    let dates = || {
        let (start, due) = (
            filled(&iteration["start_date"])?,
            filled(&iteration["due_date"])?,
        );
        Some(format!("{start} to {due}"))
    };
    let assignees = items(&issue["assignees"]).iter();
    let assignees: Vec<_> = assignees
        .filter_map(|assignee| filled(&assignee["username"]))
        .map(|username| format!("@{username}"))
        .collect();
    let lines = [
        ("Milestone", title(&issue["milestone"])),
        ("Iteration", title(iteration).or_else(dates)),
        (
            "Weight",
            number(&issue["weight"]).map(|weight| weight.to_string()),
        ),
        ("Due", filled(&issue["due_date"]).map(str::to_owned)),
        (
            "Assignees",
            (!assignees.is_empty()).then(|| assignees.join(", ")),
        ),
    ];
    let lines: Vec<_> = lines
        .into_iter()
        .filter_map(|(name, value)| Some(format!("- **{name}**: {}", value?)))
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("## GitLab\n\n{}", lines.join("\n"))
}

/// `mapGitLabIssue`
pub(super) fn to_external_issue(issue: &Value, page: &GitLabPage<'_>) -> ExternalIssue {
    let external_id = external_id(page.base, issue);
    let description = issue["description"].as_str().unwrap_or_default();
    let description =
        normalize_description(description, page.base, project_path_of(issue, page.base));
    let parts = [trim(&description).to_owned(), section(issue)];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    let body = parts.join("\n\n");
    let (state, state_order) = status_for(issue, page.label_lists);
    let username = |user: &Value| user["username"].as_str().map(str::to_owned);
    let relative = filled(&issue["references"]["relative"])
        .filter(|_| page.scope_kind == ImportSourceScopeKind::Group)
        .map(str::to_owned);
    let state_category = if issue["state"] == "closed" {
        ExternalIssueStateCategory::Closed
    } else {
        ExternalIssueStateCategory::Open
    };
    ExternalIssue {
        already_imported: page.already_imported.contains(&external_id),
        external_id,
        external_source: ExternalSource::Gitlab.into(),
        external_url: text(&issue["web_url"]),
        title: text(&issue["title"]),
        attachment_count: Number::new(extract_inline_image_urls(&body, page.now).len() as f64),
        body,
        labels: items(&issue["labels"]).iter().map(text).collect(),
        assignee: username(&issue["assignees"][0]).or_else(|| username(&issue["assignee"])),
        state: state.to_owned(),
        state_category: state_category.into(),
        work_item_type: type_name(issue),
        display_id: Some(relative.unwrap_or_else(|| format!("#{}", id_text(&issue["iid"])))),
        priority: None,
        due_date: issue["due_date"].as_str().map(str::to_owned),
        state_order: Some(Number::new(state_order as f64)),
        created_at: text(&issue["created_at"]),
        updated_at: text(&issue["updated_at"]),
        file_attachments: None,
    }
}
