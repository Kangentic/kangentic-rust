//! The items of a GitHub project.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use kangentic_shared_types::{ExternalSource, ImportFetchInput, ImportFetchResult, Number};
use regex::Regex;

use super::client::GitHubClient;
use crate::error::BoardError;
use crate::js::{SPACE, parse_int, pattern};
use crate::shared::adapter::{
    BoardAdapter, Downloads, FindImported, PrerequisiteResult, SourceProject, look_up_imported,
};
use crate::shared::source_store::SourceUrlParser;

/// Reads a link to a project.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse,
    build_label: str::to_owned,
};

/// `parseGitHubProjectsUrl`: `owner/number`
fn parse(url: &str) -> Result<String, BoardError> {
    static PROJECT: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"https?://github\.com/(?:orgs|users)/([^/{SPACE}]+)/projects/([0-9]+)"
        ))
    });
    PROJECT
        .captures(url)
        .map(|link| format!("{}/{}", &link[1], &link[2]))
        .ok_or_else(|| {
            BoardError::refusal(
                "Invalid GitHub Projects URL. Expected format: https://github.com/orgs/owner/projects/1",
            )
        })
}

/// `GitHubProjectsAdapter`
pub struct GitHubProjectsAdapter {
    github: Arc<GitHubClient>,
}

impl GitHubProjectsAdapter {
    /// An adapter over this client.
    #[must_use]
    pub const fn new(github: Arc<GitHubClient>) -> Self {
        Self { github }
    }
}

#[async_trait]
impl BoardAdapter for GitHubProjectsAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::GithubProjects
    }

    fn display_name(&self) -> &'static str {
        "GitHub Projects"
    }

    fn icon(&self) -> &'static str {
        "kanban-square"
    }

    async fn check_prerequisites(
        &self,
        _repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        let checked = self.github.check_prerequisites().await;
        if !checked.auth_ok {
            return Ok(checked);
        }
        let message = self.github.project_scope_problem().await;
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
        let mut parts = input.repository.split('/');
        let owner = parts.next().filter(|owner| !owner.is_empty());
        let number = parts.next().and_then(parse_int);
        let (Some(owner), Some(number)) = (owner, number) else {
            return Err(BoardError::refusal(format!(
                "Invalid project reference: {}. Expected format: owner/number",
                input.repository
            )));
        };
        let items = self
            .github
            .fetch_project_items(owner, Number::new(number))
            .await?;
        let ids: Vec<String> = items.iter().map(|item| item.id.clone()).collect();
        let already_imported = look_up_imported(find_already_imported, self.id(), ids).await?;
        let issues = self
            .github
            .to_external_project_items(items, &already_imported);
        Ok(ImportFetchResult {
            total_count: Number::new(issues.len() as f64),
            issues,
            has_next_page: false,
        })
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        Ok(self.github.download_inline_images(markdown_body).await)
    }
}
