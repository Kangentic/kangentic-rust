//! Turns Bitbucket's pull requests into the app's issues: `mapper.ts`.

use std::collections::HashSet;

use kangentic_boards_github_linear::error::{BoardError, DefectKind};
use kangentic_boards_github_linear::shared::mapping::extract_inline_image_urls;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{ExternalIssue, ExternalIssueStateCategory, ExternalSource, Number};
use serde_json::Value;

use super::source::BitbucketSource;
use crate::answer::{field, id_text, text};
use crate::js::to_iso_string;
use crate::service::server_label;

/// `BitbucketPullRequestSummary`: what both kinds of server say about a pull request.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PullRequest {
    id: String,
    title: String,
    description: String,
    is_draft: bool,
    author: Option<String>,
    source_branch: String,
    destination_branch: String,
    url: String,
    created_at: String,
    updated_at: String,
}

/// `new Date(milliseconds).toISOString()`
fn moment(pull_request: &Value, key: &str) -> Result<String, BoardError> {
    let milliseconds = match pull_request.get(key) {
        Some(Value::Null) => Some(0.0),
        Some(milliseconds) => milliseconds.as_f64(),
        None => None,
    };
    let moment = milliseconds.and_then(|milliseconds| to_iso_string(milliseconds as i64));
    moment.ok_or_else(|| BoardError::Defect {
        kind: DefectKind::Range,
        message: "Invalid time value".to_owned(),
    })
}

impl PullRequest {
    /// `summarizeCloudPullRequest`
    pub(super) fn from_cloud(raw: &Value, repository_url: &str) -> Result<Self, BoardError> {
        let author = &raw["author"];
        Ok(Self {
            author: named(&author["display_name"]).or_else(|| named(&author["nickname"])),
            source_branch: text(&raw["source"]["branch"]["name"]),
            destination_branch: text(&raw["destination"]["branch"]["name"]),
            created_at: text(&raw["created_on"]),
            updated_at: text(&raw["updated_on"]),
            ..Self::common(raw, &raw["links"]["html"]["href"], repository_url)?
        })
    }

    /// `summarizeDataCenterPullRequest`
    pub(super) fn from_data_center(raw: &Value, repository_url: &str) -> Result<Self, BoardError> {
        let author = &raw["author"]["user"];
        Ok(Self {
            author: named(&author["displayName"]).or_else(|| named(&author["name"])),
            source_branch: text(&raw["fromRef"]["displayId"]),
            destination_branch: text(&raw["toRef"]["displayId"]),
            created_at: moment(raw, "createdDate")?,
            updated_at: moment(raw, "updatedDate")?,
            ..Self::common(raw, &raw["links"]["self"][0]["href"], repository_url)?
        })
    }

    fn common(raw: &Value, url: &Value, repository_url: &str) -> Result<Self, BoardError> {
        let id = id_text(field(raw, "id")?);
        Ok(Self {
            title: text(&raw["title"]),
            description: text(&raw["description"]),
            is_draft: raw["draft"] == true,
            url: named(url).unwrap_or_else(|| format!("{repository_url}/pull-requests/{id}")),
            id,
            author: None,
            source_branch: String::new(),
            destination_branch: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
        })
    }

    /// `bitbucketExternalId`. The number is unique only in its repository.
    pub(super) fn external_id(&self, source: &BitbucketSource) -> String {
        let (server, repository) = (server_label(&source.base), source.full_name());
        format!("{server}:{repository}#{}", self.id)
    }

    /// `bitbucketSection`: what the app has no field for.
    fn section(&self) -> String {
        let mut lines = Vec::new();
        if !self.source_branch.is_empty() && !self.destination_branch.is_empty() {
            let (source, destination) = (&self.source_branch, &self.destination_branch);
            lines.push(format!("- **Branch**: {source} into {destination}"));
        }
        if let Some(author) = self.author.as_deref().filter(|author| !author.is_empty()) {
            lines.push(format!("- **Author**: {author}"));
        }
        if self.is_draft {
            lines.push("- **Draft**: yes".to_owned());
        }
        if lines.is_empty() {
            return String::new();
        }
        format!("## Bitbucket\n\n{}", lines.join("\n"))
    }

    /// `mapBitbucketPullRequest`
    pub(super) fn into_issue(
        self,
        source: &BitbucketSource,
        already_imported: &HashSet<String>,
        now: i64,
    ) -> ExternalIssue {
        let external_id = self.external_id(source);
        let parts = [trim(&self.description).to_owned(), self.section()];
        let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        let body = parts.join("\n\n");
        ExternalIssue {
            already_imported: already_imported.contains(&external_id),
            external_id,
            external_source: ExternalSource::Bitbucket.into(),
            external_url: self.url,
            title: self.title,
            attachment_count: Number::new(extract_inline_image_urls(&body, now).len() as f64),
            body,
            labels: Vec::new(),
            assignee: self.author,
            state: if self.is_draft { "Draft" } else { "Open" }.to_owned(),
            state_category: ExternalIssueStateCategory::Open.into(),
            work_item_type: Some("Pull request".to_owned()),
            display_id: Some(format!("#{}", self.id)),
            priority: None,
            due_date: None,
            state_order: None,
            created_at: self.created_at,
            updated_at: self.updated_at,
            file_attachments: None,
        }
    }
}

fn named(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}
