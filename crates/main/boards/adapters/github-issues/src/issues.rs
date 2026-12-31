//! The issues of a repository.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use fancy_regex::Regex;
use kangentic_shared_types::{
    ExternalSource, ImportFetchInput, ImportFetchResult, IssueTracker, Number,
};
use url::Url;

use super::client::{GitHubClient, IssueQuery};
use crate::error::BoardError;
use crate::js::SPACE;
use crate::shared::adapter::{
    BoardAdapter, Downloads, FindImported, PrerequisiteResult, SourceProject, Supported,
    look_up_imported,
};
use crate::shared::source_store::SourceUrlParser;
use kangentic_shared_domain::issue_links::{IssueLookupResult, ParsedIssueLink};

/// Reads a link to a repository.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse,
    build_label: str::to_owned,
};

/// `parseGitHubIssuesUrl`: `owner/name`
fn parse(url: &str) -> Result<String, BoardError> {
    static REPOSITORY: LazyLock<Regex> = LazyLock::new(|| {
        #[expect(clippy::expect_used, reason = "the pattern is a constant, and the tests use it")]
        Regex::new(&format!(
            r"https?://github\.com/(?!orgs/)(?!users/)([^/{SPACE}]+/[^/{SPACE}]+?)(?:/(?:issues|pulls|wiki|actions)?)?(?:\?[^\n\r\u{{2028}}\u{{2029}}]*)?$"
        ))
        .expect("a pattern in the source is valid")
    });
    let link = REPOSITORY.captures(url).ok().flatten();
    let repository = link.as_ref().and_then(|link| link.get(1));
    repository
        .map(|repository| repository.as_str().to_owned())
        .ok_or_else(|| {
            BoardError::refusal(
                "Invalid GitHub repository URL. Expected format: https://github.com/owner/repo",
            )
        })
}

/// `GitHubIssuesAdapter`
pub struct GitHubIssuesAdapter {
    github: Arc<GitHubClient>,
}

impl GitHubIssuesAdapter {
    /// An adapter over this client.
    #[must_use]
    pub const fn new(github: Arc<GitHubClient>) -> Self {
        Self { github }
    }

    async fn look_up(&self, link: &ParsedIssueLink) -> Result<IssueLookupResult, BoardError> {
        let repository = link.repository.as_deref().filter(|name| !name.is_empty());
        let (IssueTracker::Github, Some(repository)) = (link.tracker, repository) else {
            return Ok(IssueLookupResult::Unavailable);
        };
        let url = Url::parse(&link.url).map_err(|_| BoardError::unexpected_shape("Invalid URL"))?;
        let repository = match url.host_str().unwrap_or_default() {
            "github.com" => repository.to_owned(),
            host => format!("{host}/{repository}"),
        };
        match self.github.view_issue(&repository, &link.issue_id).await {
            Ok(Some(title)) => Ok(IssueLookupResult::Found { title }),
            Ok(None) => Ok(IssueLookupResult::NotFound),
            Err(BoardError::CliUnavailable { .. } | BoardError::CliTransient { .. }) => {
                Ok(IssueLookupResult::Unavailable)
            }
            Err(error) => Err(error),
        }
    }
}

#[async_trait]
impl BoardAdapter for GitHubIssuesAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::GithubIssues
    }

    fn display_name(&self) -> &'static str {
        "GitHub Issues"
    }

    fn icon(&self) -> &'static str {
        "github"
    }

    async fn check_prerequisites(
        &self,
        _repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        Ok(self.github.check_prerequisites().await)
    }

    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
        _project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError> {
        let query = IssueQuery {
            repository: &input.repository,
            page: input.page,
            per_page: input.per_page,
            search: input.search_query.as_deref(),
            state: input.state.map(|state| state.as_str()),
            since: input.since.as_deref(),
        };
        let (issues, has_next_page) = self.github.fetch_issues(query).await?;
        let ids: Vec<String> = issues.iter().map(|issue| issue.number.clone()).collect();
        let already_imported = look_up_imported(find_already_imported, self.id(), ids).await?;
        let issues = self.github.to_external_issues(issues, &already_imported);
        Ok(ImportFetchResult {
            total_count: Number::new(issues.len() as f64),
            issues,
            has_next_page,
        })
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        Ok(self.github.download_inline_images(markdown_body).await)
    }

    fn get_issue<'call>(
        &'call self,
        link: &'call ParsedIssueLink,
    ) -> Supported<'call, IssueLookupResult> {
        Some(Box::pin(self.look_up(link)))
    }
}
