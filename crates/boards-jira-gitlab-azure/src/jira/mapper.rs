//! Turns Jira's issues into the app's: `mapper.ts`.

use std::collections::HashSet;
use std::sync::LazyLock;

use jiff::tz::TimeZone;
use kangentic_boards_github_linear::error::BoardError;
use kangentic_boards_github_linear::shared::html_to_markdown::convert_html_to_markdown;
use kangentic_shared_domain::js::{is_digits, parse_date, trim};
use kangentic_shared_types::{
    ExternalIssue, ExternalIssueStateCategory, ExternalSource, FileAttachmentRef, Number,
};
use regex::{Captures, Regex};
use serde_json::Value;
use url::Url;

use crate::answer::{field, filled, items, number, rows, text};
use crate::js::{EPOCH, pattern, to_iso_string};

/// A column of a board, and the states an issue can have in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct JiraBoardColumn {
    pub(super) name: String,
    pub(super) status_ids: Vec<String>,
}

/// `mapBoardColumns`
pub(super) fn board_columns(configuration: &Value) -> Result<Vec<JiraBoardColumn>, BoardError> {
    let mut columns = Vec::new();
    for column in rows(&field(configuration, "columnConfig")?["columns"])? {
        let Some(name) = filled(field(column, "name")?) else {
            continue;
        };
        let mut status_ids = Vec::new();
        for status in rows(&column["statuses"])? {
            status_ids.extend(field(status, "id")?.as_str().map(str::to_owned));
        }
        columns.push(JiraBoardColumn {
            name: name.to_owned(),
            status_ids,
        });
    }
    Ok(columns)
}

/// `absolutizeUrls`: Jira writes addresses on its own site without the site.
fn absolutize_urls(html: &str, site: &str) -> String {
    static ROOTED: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r#"([\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}](?i-u:src|href)=["'])/(/?)"#,
        )
    });
    let origin = Url::parse(site).map_or_else(|_| site.to_owned(), |url| url.origin().ascii_serialization());
    let absolute = |found: &Captures<'_>| {
        if &found[2] == "/" {
            // An address without a scheme names its own site.
            found[0].to_owned()
        } else {
            format!("{}{origin}/", &found[1])
        }
    };
    ROOTED.replace_all(html, absolute).into_owned()
}

/// `toIsoInstant`: Jira writes the zone as `+0100`.
fn to_iso(moment: &Value) -> String {
    let Some(moment) = filled(moment) else {
        return EPOCH.to_owned();
    };
    let mut moment = moment.to_owned();
    let zone = moment.len().checked_sub(5);
    if let Some(at) = zone
        && let Some(zone) = moment.get(at..)
        && zone.starts_with(['+', '-'])
        && is_digits(&zone[1..])
    {
        moment.insert(at + 3, ':');
    }
    parse_date(&moment, &TimeZone::UTC)
        .and_then(to_iso_string)
        .unwrap_or_else(|| EPOCH.to_owned())
}

/// `inlineAttachmentIds`: the files the description shows already.
fn inline_attachment_ids(html: &str) -> HashSet<&str> {
    static SHOWN: LazyLock<Regex> =
        LazyLock::new(|| pattern("(?:attachment/(?:content/|thumbnail/)?|secure/thumbnail/)([0-9]+)"));
    let shown = SHOWN.captures_iter(html).filter_map(|found| found.get(1));
    shown.map(|id| id.as_str()).collect()
}

/// `mapJiraIssues`, for one issue.
pub(super) fn to_external_issue(
    raw: &Value,
    site: &str,
    columns: &[JiraBoardColumn],
    already_imported: &HashSet<String>,
) -> Result<ExternalIssue, BoardError> {
    let fields = field(raw, "fields")?;
    let html = raw["renderedFields"]["description"].as_str().unwrap_or_default();
    let html = absolutize_urls(html, site);
    let status = &fields["status"];
    let column = filled(&status["id"]).and_then(|id| {
        columns
            .iter()
            .position(|column| column.status_ids.iter().any(|own| own == id))
    });
    let shown = inline_attachment_ids(&html);
    let attachments = items(&fields["attachment"]);
    let file = |attachment: &Value| {
        let (id, url) = (attachment["id"].as_str()?, attachment["content"].as_str()?);
        (!shown.contains(id)).then(|| FileAttachmentRef {
            url: url.to_owned(),
            filename: attachment["filename"]
                .as_str()
                .map_or_else(|| format!("attachment-{id}"), str::to_owned),
            size_bytes: number(&attachment["size"]).unwrap_or(Number::ZERO),
            external_ref: Some(id.to_owned()),
        })
    };
    let files: Vec<_> = attachments.iter().filter_map(file).collect();
    let known = |value: &Value| filled(value).map(str::to_owned);
    let title = trim(fields["summary"].as_str().unwrap_or_default());
    let id = text(&raw["id"]);
    let state_category = if status["statusCategory"]["key"] == "done" {
        ExternalIssueStateCategory::Closed
    } else {
        ExternalIssueStateCategory::Open
    };
    Ok(ExternalIssue {
        external_source: ExternalSource::Jira.into(),
        external_url: match filled(&raw["key"]) {
            Some(key) => format!("{site}/browse/{key}"),
            None => site.to_owned(),
        },
        title: if title.is_empty() { "(untitled)" } else { title }.to_owned(),
        body: convert_html_to_markdown(&html),
        labels: items(&fields["labels"]).iter().filter_map(known).collect(),
        assignee: fields["assignee"]["displayName"].as_str().map(str::to_owned),
        state: match column {
            Some(column) => columns[column].name.clone(),
            None => status["name"].as_str().unwrap_or("unknown").to_owned(),
        },
        state_category: state_category.into(),
        work_item_type: known(&fields["issuetype"]["name"]),
        display_id: raw["key"].as_str().map(str::to_owned),
        priority: known(&fields["priority"]["name"]),
        due_date: known(&fields["duedate"]),
        state_order: column.map(|column| Number::new(column as f64)),
        created_at: to_iso(&fields["created"]),
        updated_at: to_iso(&fields["updated"]),
        already_imported: already_imported.contains(&id),
        attachment_count: Number::new(attachments.len() as f64),
        file_attachments: Some(files).filter(|files| !files.is_empty()),
        external_id: id,
    })
}
