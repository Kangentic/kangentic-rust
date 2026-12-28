//! What the app asks of a board, whichever service it is on.

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use kangentic_shared_types::{
    ExternalSource, FileAttachmentRef, ImportCheckCliResult, ImportExecuteInputIssue,
    ImportFetchInput, ImportFetchResult, ImportSourceScopeKind,
};

use super::in_order::blocking;
use crate::error::BoardError;
use kangentic_shared_domain::issue_links::ParsedIssueLink;

/// A file that was downloaded for a task.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedAttachment {
    /// The name to save it under.
    pub filename: String,
    /// Its bytes as base64.
    pub data: String,
    /// Its media type, from its name.
    pub media_type: String,
    /// Its size.
    pub size_bytes: usize,
    /// Where it came from.
    pub source_url: String,
}

/// The files of an issue, as far as they could be downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Downloads {
    /// Those that were.
    pub attachments: Vec<DownloadedAttachment>,
    /// How many were not.
    pub skipped_count: usize,
}

/// A source the user added, completed with what the service knows about it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreparedSource {
    /// Its name in the list.
    pub label: String,
    /// What it covers, when that differs from what was typed.
    pub repository: Option<String>,
    /// Which kind of thing it is, for a service with more than one.
    pub scope_kind: Option<ImportSourceScopeKind>,
    /// The server it is on, when that is not the service's own.
    pub host: Option<String>,
}

/// The project a source belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceProject {
    /// Its folder.
    pub path: String,
}

/// Whether a board can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterStatus {
    /// It can.
    Stable,
    /// It is only listed.
    Stub,
}

/// Whether a board is set up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrerequisiteResult {
    /// Whether the program it needs is there.
    pub cli_ok: bool,
    /// Whether the user is signed in.
    pub auth_ok: bool,
    /// What to do about it.
    pub message: Option<String>,
}

/// `prerequisiteToCheckCli`
impl From<PrerequisiteResult> for ImportCheckCliResult {
    fn from(result: PrerequisiteResult) -> Self {
        Self {
            available: result.cli_ok,
            authenticated: result.auth_ok,
            error: result.message,
        }
    }
}

/// What a lookup of one linked issue found.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum IssueLookupResult {
    /// The issue, with its title.
    Found {
        /// The title.
        title: String,
    },
    /// The service says there is no such issue, or not for this user.
    NotFound,
    /// The service could not be asked.
    Unavailable,
}

/// Which of these ids of a source are on the board or in the backlog already. It reads the database, so a
/// board asks through [`look_up_imported`].
pub type FindImported =
    Arc<dyn Fn(ExternalSource, &[String]) -> Result<HashSet<String>, BoardError> + Send + Sync>;

/// Asks which of these ids are here already, on a thread that may wait.
///
/// # Errors
///
/// When the database cannot be read.
pub async fn look_up_imported(
    find: FindImported,
    source: ExternalSource,
    ids: Vec<String>,
) -> Result<HashSet<String>, BoardError> {
    blocking(move || find(source, &ids)).await?
}

/// What a board answers when it can do something. `None` when it cannot, which is not the same as an
/// answer with nothing in it. Asking costs nothing: the work starts when the future is awaited.
pub type Supported<'call, T> = Option<BoxFuture<'call, Result<T, BoardError>>>;

/// One service issues are imported from.
///
/// The original also declares `authenticate`, `listProjects`, `listIssues` and `pushUpdates`. No board has
/// them and nothing calls them, so they are not here.
#[async_trait]
pub trait BoardAdapter: Send + Sync {
    /// Which service it is.
    fn id(&self) -> ExternalSource;

    /// Its name.
    fn display_name(&self) -> &'static str;

    /// The name of its icon.
    fn icon(&self) -> &'static str;

    /// Whether it can be used.
    fn status(&self) -> AdapterStatus {
        AdapterStatus::Stable
    }

    /// Whether what it calls a work item's type is what the app calls an item's type.
    fn work_item_type_is_item_type(&self) -> bool {
        false
    }

    /// Whether the service is set up.
    async fn check_prerequisites(
        &self,
        repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError>;

    /// The same, for the import dialog.
    async fn check_cli(
        &self,
        repository: Option<&str>,
        _project: Option<&SourceProject>,
    ) -> Result<ImportCheckCliResult, BoardError> {
        Ok(self.check_prerequisites(repository).await?.into())
    }

    /// Completes a source the user is adding.
    fn prepare_source<'call>(
        &'call self,
        _repository: &'call str,
        _project: Option<&'call SourceProject>,
    ) -> Supported<'call, PreparedSource> {
        None
    }

    /// One page of issues.
    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
        project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError>;

    /// Completes the issues the user picked, with what is too slow to fetch for a whole list.
    fn hydrate_for_import<'call>(
        &'call self,
        _repository: &'call str,
        _issues: Vec<ImportExecuteInputIssue>,
    ) -> Supported<'call, Vec<ImportExecuteInputIssue>> {
        None
    }

    /// The ids of everything the source has now, so that what is gone can be dropped.
    fn list_external_ids<'call>(
        &'call self,
        _source: ExternalSource,
        _repository: &'call str,
        _project: Option<&'call SourceProject>,
    ) -> Supported<'call, Vec<String>> {
        None
    }

    /// The images an issue's text shows.
    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError>;

    /// The files attached to an issue.
    fn download_file_attachments<'call>(
        &'call self,
        _attachments: &'call [FileAttachmentRef],
    ) -> Supported<'call, Downloads> {
        None
    }

    /// The name the service has for a source.
    fn resolve_label<'call>(
        &'call self,
        _repository: &'call str,
    ) -> Supported<'call, Option<String>> {
        None
    }

    /// Renews a sign-in that would run out. `now` is the clock's time when it is not given.
    fn keep_sign_in_alive(&self, _now: Option<i64>) -> Supported<'_, ()> {
        None
    }

    /// Looks up one linked issue.
    fn get_issue<'call>(
        &'call self,
        _link: &'call ParsedIssueLink,
    ) -> Supported<'call, IssueLookupResult> {
        None
    }
}
