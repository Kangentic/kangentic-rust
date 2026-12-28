//! `AsanaAdapter`, and the links to a project.

use std::sync::LazyLock;

use async_trait::async_trait;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::adapter::{
    BoardAdapter, Downloads, FindImported, PrerequisiteResult, SourceProject, Supported,
    look_up_imported,
};
use kangentic_boards_shared::shared::source_store::SourceUrlParser;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    ExternalSource, FileAttachmentRef, ImportFetchInput, ImportFetchResult, Number,
};
use regex::Regex;
use serde_json::Value;

use super::client::{AsanaClient, NOT_CONNECTED};
use super::mapper::map_tasks;
use crate::answer::{filled, number, text};
use crate::js::pattern;

/// Reads a link to a project.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse,
    build_label: |project| format!("Asana project {project}"),
};

/// `parseAsanaUrl`: the project's number.
fn parse(url: &str) -> Result<String, BoardError> {
    static LEGACY: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"https?://app\.asana\.com/0/([0-9]+)(?:/|\?|$)"));
    static NEWER: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"https?://app\.asana\.com/1/[0-9]+/project/([0-9]+)(?:/|\?|$)"));
    LEGACY
        .captures(url)
        .or_else(|| NEWER.captures(url))
        .map(|project| project[1].to_owned())
        .ok_or_else(|| {
            BoardError::refusal(
                "Invalid Asana project URL. Expected format: https://app.asana.com/0/<project_id>/list",
            )
        })
}

fn file_of(attachment: &Value) -> Option<FileAttachmentRef> {
    let id = text(&attachment["gid"]);
    Some(FileAttachmentRef {
        url: filled(&attachment["download_url"])?.to_owned(),
        filename: attachment["name"].as_str().unwrap_or(&id).to_owned(),
        size_bytes: number(&attachment["size"]).unwrap_or(Number::ZERO),
        external_ref: Some(id),
    })
}

/// `AsanaAdapter`
pub struct AsanaAdapter {
    pub(super) asana: AsanaClient,
}

impl AsanaAdapter {
    /// An adapter with a client of its own.
    #[must_use]
    pub const fn new(asana: AsanaClient) -> Self {
        Self { asana }
    }
}

#[async_trait]
impl BoardAdapter for AsanaAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::Asana
    }

    fn display_name(&self) -> &'static str {
        "Asana"
    }

    fn icon(&self) -> &'static str {
        "kanban-square"
    }

    async fn check_prerequisites(
        &self,
        _repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        let message = if self.asana.credential().await.is_none() {
            Some(NOT_CONNECTED.show())
        } else {
            self.asana
                .check()
                .await
                .err()
                .map(|error| error.to_string())
        };
        Ok(PrerequisiteResult {
            cli_ok: true,
            auth_ok: message.is_none(),
            message,
        })
    }

    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
        _project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError> {
        let page = self.asana.list_tasks(input).await?;
        // They include the images in the text, which Asana keeps as files of the task.
        let attachments = self.asana.attachments_of(&page.tasks).await?;
        let ids: Vec<String> = page.tasks.iter().map(|task| text(&task["gid"])).collect();
        let already_imported = look_up_imported(find_already_imported, self.id(), ids).await?;
        let mut issues = map_tasks(&page.tasks, &already_imported, self.asana.now_ms());
        for issue in &mut issues {
            let files = attachments.get(&issue.external_id).into_iter().flatten();
            let files: Vec<FileAttachmentRef> = files.filter_map(file_of).collect();
            issue.file_attachments = Some(files).filter(|files| !files.is_empty());
        }
        Ok(ImportFetchResult {
            total_count: Number::new(issues.len() as f64),
            issues,
            has_next_page: page.has_next_page,
        })
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        self.asana.download_images(markdown_body).await
    }

    fn download_file_attachments<'call>(
        &'call self,
        attachments: &'call [FileAttachmentRef],
    ) -> Supported<'call, Downloads> {
        Some(Box::pin(self.asana.download_files(attachments)))
    }

    fn resolve_label<'call>(
        &'call self,
        repository: &'call str,
    ) -> Supported<'call, Option<String>> {
        Some(Box::pin(async {
            let project = self
                .asana
                .project(repository)
                .await
                .unwrap_or_else(|error| {
                    tracing::warn!(error = error.name(), "[asana/adapter] resolveLabel failed");
                    None
                });
            Ok(project
                .and_then(|project| Some(trim(project["name"].as_str()?).to_owned()))
                .filter(|name| !name.is_empty()))
        }))
    }
}
