//! `AzureDevOpsAdapter`, and the links to a project or a sprint.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::adapter::{
    BoardAdapter, Downloads, FindImported, PrerequisiteResult, SourceProject, Supported,
    look_up_imported,
};
use kangentic_boards_shared::shared::mapping::extract_inline_image_urls;
use kangentic_boards_shared::shared::source_store::SourceUrlParser;
use kangentic_shared_domain::issue_links::{IssueLookupResult, ParsedIssueLink};
use kangentic_shared_domain::js::{SPACE, decode_uri_component};
use kangentic_shared_types::{
    ExternalSource, FileAttachmentRef, ImportExecuteInputIssue, ImportFetchInput,
    ImportFetchResult, IssueTracker, Number,
};
use regex::Regex;
use url::Url;

use super::client::AzureDevOpsClient;
use super::wiql::WorkItemQuery;
use crate::answer::{field, id_text};
use crate::downloads::{Wanted, download_each};
use crate::js::{ANY, pattern, to_number};

/// Reads a link to a project or one of its sprints.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser { parse, build_label };

fn decode(text: &str) -> Result<String, BoardError> {
    decode_uri_component(text).ok_or_else(|| BoardError::Other("URI malformed".to_owned()))
}

/// `parseAzureDevOpsUrl`: `organization/project`, and `::iteration` for a sprint.
fn parse(url: &str) -> Result<String, BoardError> {
    static MODERN: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"https?://dev\.azure\.com/([^/{SPACE}]+)/([^/{SPACE}]+)(/{ANY}*)?"
        ))
    });
    static LEGACY: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"https?://([^.]+)\.visualstudio\.com/([^/{SPACE}]+)(/{ANY}*)?"
        ))
    });
    let link = MODERN
        .captures(url)
        .or_else(|| LEGACY.captures(url))
        .ok_or_else(|| {
            BoardError::refusal(
                "Invalid Azure DevOps URL. Expected format: https://dev.azure.com/org/project",
            )
        })?;
    let (organization, project) = (decode(&link[1])?, decode(&link[2])?);
    let iteration = iteration_of(link.get(3).map_or("", |path| path.as_str()))?;
    Ok(match iteration {
        Some(iteration) => format!("{organization}/{project}::{iteration}"),
        None => format!("{organization}/{project}"),
    })
}

/// `extractIterationPath`
fn iteration_of(path: &str) -> Result<Option<String>, BoardError> {
    static SPRINT: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"^/_sprints/(?:taskboard|backlog|capacity)/[^/]+/({ANY}+)"
        ))
    });
    let Some(sprint) = SPRINT.captures(path) else {
        return Ok(None);
    };
    let mut parts = sprint[1]
        .split('/')
        .map(decode)
        .collect::<Result<Vec<_>, _>>()?;
    parts.retain(|part| !part.is_empty());
    Ok(Some(parts.join("\\")).filter(|iteration| !iteration.is_empty()))
}

/// `buildAzureDevOpsLabel`
fn build_label(repository: &str) -> String {
    let mut parts = repository.split("::");
    let (Some(place), Some(iteration)) = (parts.next(), parts.next()) else {
        return repository.to_owned();
    };
    let project = place.split('/').nth(1).unwrap_or(place);
    let iteration = iteration.replace('\\', "/");
    let inside = iteration
        .strip_prefix(project)
        .and_then(|rest| rest.strip_prefix('/'));
    format!("{project} / {}", inside.unwrap_or(&iteration))
}

/// `isAzureDevOpsAuthedDownloadUrl`: whether this address gets the user's token.
pub(super) fn is_authed_download_url(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    let is_azures = host == "dev.azure.com"
        || host
            .strip_suffix(".visualstudio.com")
            .is_some_and(|organization| !organization.is_empty());
    url.scheme() == "https" && is_azures
}

/// What a source's `organization/project::iteration` names.
struct Place<'repository> {
    organization: &'repository str,
    project: &'repository str,
    iteration: Option<&'repository str>,
}

impl<'repository> Place<'repository> {
    fn of(repository: &'repository str) -> Option<Self> {
        let mut parts = repository.split("::");
        let mut names = parts.next()?.split('/');
        let mut name = || names.next().filter(|name| !name.is_empty());
        Some(Self {
            organization: name()?,
            project: name()?,
            iteration: parts.next(),
        })
    }
}

/// `AzureDevOpsAdapter`
pub struct AzureDevOpsAdapter {
    azure: Arc<AzureDevOpsClient>,
}

impl AzureDevOpsAdapter {
    /// An adapter over this client. The original gives pull requests a client of their own.
    #[must_use]
    pub const fn new(azure: Arc<AzureDevOpsClient>) -> Self {
        Self { azure }
    }

    /// Downloads files, with the token for those Azure DevOps keeps.
    async fn download(
        &self,
        files: impl Iterator<Item = (String, String)> + Send,
    ) -> Result<Downloads, BoardError> {
        let files: Vec<_> = files.collect();
        let headers = if files.iter().any(|(url, _)| is_authed_download_url(url)) {
            let token = self.azure.access_token().await?;
            vec![("Authorization".to_owned(), format!("Bearer {token}"))]
        } else {
            Vec::new()
        };
        let wanted = files.into_iter().map(|(url, filename)| Wanted {
            headers: if is_authed_download_url(&url) {
                headers.clone()
            } else {
                Vec::new()
            },
            url,
            filename,
        });
        let wanted: Vec<_> = wanted.collect();
        Ok(download_each(&*self.azure.parts.http, &wanted).await)
    }

    async fn hydrate(
        &self,
        repository: &str,
        mut issues: Vec<ImportExecuteInputIssue>,
    ) -> Vec<ImportExecuteInputIssue> {
        let Some(place) = Place::of(repository) else {
            return issues;
        };
        let id_of = |issue: &ImportExecuteInputIssue| {
            let id = to_number(&issue.external_id).filter(|id| id.is_finite())?;
            Some(Number::new(id).to_string())
        };
        let ids: Vec<String> = issues.iter().filter_map(id_of).collect();
        let sections = self
            .azure
            .fetch_comment_sections(place.organization, place.project, &ids)
            .await;
        for issue in &mut issues {
            let Some(section) = id_of(issue).and_then(|id| sections.get(&id)) else {
                continue;
            };
            if !issue.body.is_empty() {
                issue.body.push_str("\n\n");
            }
            issue.body.push_str(section);
        }
        issues
    }
}

#[async_trait]
impl BoardAdapter for AzureDevOpsAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::AzureDevops
    }

    fn display_name(&self) -> &'static str {
        "Azure DevOps"
    }

    fn icon(&self) -> &'static str {
        "cloud"
    }

    fn work_item_type_is_item_type(&self) -> bool {
        true
    }

    async fn check_prerequisites(
        &self,
        _repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        Ok(self.azure.check_prerequisites().await)
    }

    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
        _project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError> {
        let place = Place::of(&input.repository).ok_or_else(|| {
            BoardError::refusal(format!(
                "Invalid Azure DevOps reference: {}. Expected format: org/project",
                input.repository
            ))
        })?;
        let query = WorkItemQuery {
            project: place.project,
            state: input.state,
            search: input.search_query.as_deref(),
            iteration: place.iteration,
            changed_since: input.since.as_deref(),
        };
        let work_items = self
            .azure
            .fetch_work_items(place.organization, &query)
            .await?;
        let mut ids = Vec::with_capacity(work_items.len());
        for item in work_items.iter() {
            ids.push(id_text(field(item, "id")?));
        }
        let already_imported = look_up_imported(find_already_imported, self.id(), ids).await?;
        let relations = self
            .azure
            .fetch_relations(place.organization, place.project, &work_items)
            .await?;
        let issues = self.azure.to_external_issues(
            &work_items,
            (place.organization, place.project),
            &already_imported,
            &relations,
        );
        Ok(ImportFetchResult {
            total_count: Number::new(work_items.len() as f64),
            issues,
            has_next_page: false,
        })
    }

    fn hydrate_for_import<'call>(
        &'call self,
        repository: &'call str,
        issues: Vec<ImportExecuteInputIssue>,
    ) -> Supported<'call, Vec<ImportExecuteInputIssue>> {
        Some(Box::pin(async move {
            Ok(self.hydrate(repository, issues).await)
        }))
    }

    fn list_external_ids<'call>(
        &'call self,
        _source: ExternalSource,
        repository: &'call str,
        _project: Option<&'call SourceProject>,
    ) -> Supported<'call, Vec<String>> {
        Some(Box::pin(async move {
            let place = Place::of(repository).ok_or_else(|| {
                BoardError::refusal(format!(
                    "Malformed Azure DevOps repository reference: {repository}"
                ))
            })?;
            let query = WorkItemQuery {
                project: place.project,
                iteration: place.iteration,
                ..WorkItemQuery::default()
            };
            self.azure
                .fetch_work_item_ids(place.organization, &query)
                .await
        }))
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        let images = extract_inline_image_urls(markdown_body, self.azure.parts.clock.now_ms());
        self.download(images.into_iter().map(|image| (image.url, image.filename)))
            .await
    }

    fn download_file_attachments<'call>(
        &'call self,
        attachments: &'call [FileAttachmentRef],
    ) -> Supported<'call, Downloads> {
        let files = attachments
            .iter()
            .map(|file| (file.url.clone(), file.filename.clone()));
        Some(Box::pin(self.download(files)))
    }

    fn get_issue<'call>(
        &'call self,
        link: &'call ParsedIssueLink,
    ) -> Supported<'call, IssueLookupResult> {
        Some(Box::pin(async {
            let organization = link.repository.as_deref().unwrap_or_default();
            let organization = organization.split('/').next().unwrap_or_default();
            if link.tracker != IssueTracker::Azuredevops || organization.is_empty() {
                return Ok(IssueLookupResult::Unavailable);
            }
            let title = if link.pull_request {
                self.azure
                    .view_pull_request_title(organization, &link.issue_id)
                    .await
            } else {
                self.azure
                    .view_work_item_title(organization, &link.issue_id)
                    .await
            };
            match title {
                Ok(Some(title)) => Ok(IssueLookupResult::Found { title }),
                Ok(None) => Ok(IssueLookupResult::NotFound),
                Err(BoardError::CliUnavailable { .. } | BoardError::CliTransient { .. }) => {
                    Ok(IssueLookupResult::Unavailable)
                }
                Err(error) => Err(error),
            }
        }))
    }
}
