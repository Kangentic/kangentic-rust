//! `GitLabAdapter`

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use async_trait::async_trait;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::adapter::{
    BoardAdapter, DownloadedAttachment, Downloads, FindImported, PreparedSource,
    PrerequisiteResult, SourceProject, Supported, look_up_imported,
};
use kangentic_boards_shared::shared::connect_messages::{
    not_connected_message, rejected_token_message,
};
use kangentic_boards_shared::shared::download_file::download_file;
use kangentic_boards_shared::shared::mapping::extract_inline_image_urls;
use kangentic_boards_shared::shared::network_error::{is_no_answer_status, network_code};
use kangentic_boards_shared::shared::site_credential_store::Sites;
use kangentic_shared_domain::issue_links::{IssueLookupResult, ParsedIssueLink};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    BoardConnectPrefill, ExternalSource, GitLabAuthStatus, GitLabAuthStatusReason,
    ImportFetchInput, ImportFetchResult, IssueTracker, Number,
};
use regex::Regex;

use super::accounts::{GITLAB, GitLabAccounts, GitLabCredential, with_known_scopes};
use super::client::{GitLabClient, Namespace};
use super::instance::{Instance, find};
use super::mapper::{GitLabPage, external_id, to_external_issue};
use super::source::{GitLabSource, is_gitlab_com, not_a_link};
use super::status::{board_for_source, label_lists_in_order};
use crate::downloads::run_downloads;
use crate::js::{ANY, lock, pattern};
use crate::service::{host_label, not_connected, server_label};
use crate::site_accounts::credential_for_url;

const MAX_PER_PAGE: f64 = 100.0;

fn prefill(site: &str) -> Option<BoardConnectPrefill> {
    Some(BoardConnectPrefill {
        site: Some(server_label(site).to_owned()),
        ..BoardConnectPrefill::default()
    })
}

fn cannot_open(path: &str) -> BoardError {
    BoardError::refusal(format!(
        "No project or group {path} that this account can open."
    ))
}

/// `getAuthStatus`: whether the user is signed in to the GitLab that a link or a saved source names.
pub(super) async fn auth_status(
    accounts: &GitLabAccounts,
    target: Option<&str>,
) -> Result<GitLabAuthStatus, BoardError> {
    let credentials = accounts.load().await;
    let status = |connected: bool| GitLabAuthStatus {
        connected,
        site: None,
        account: None,
        read_only: None,
        prefill: None,
        reason: (!connected).then_some(GitLabAuthStatusReason::None),
    };
    let Some(target) = target.filter(|target| !trim(target).is_empty()) else {
        return Ok(status(!credentials.is_empty()));
    };
    let source = GitLabSource::read(target)?;
    if let Some(credential) = credential_for_url(&credentials, &source.url()) {
        let described = with_known_scopes(accounts, credential.clone()).await?;
        return Ok(GitLabAuthStatus {
            site: Some(credential.site.clone()),
            account: Some(credential.account.clone()),
            read_only: Some(described.is_read_only()),
            prefill: prefill(&credential.site),
            ..status(true)
        });
    }
    let host = || host_label(&source.base);
    match find(accounts, &source.base, &source.path).await? {
        Instance::GitLab(base) => Ok(GitLabAuthStatus {
            prefill: prefill(&base),
            site: Some(base),
            ..status(false)
        }),
        Instance::Other => Err(BoardError::refusal(format!(
            "{} is not a GitLab instance.",
            host()
        ))),
        Instance::Unreachable(_) => Err(BoardError::refusal(format!("Couldn't reach {}.", host()))),
    }
}

/// `GitLabAdapter`. The app has one, which remembers what a source is between its pages.
pub struct GitLabAdapter {
    accounts: GitLabAccounts,
    namespaces: Mutex<HashMap<String, Namespace>>,
    label_lists: Mutex<HashMap<String, Vec<String>>>,
    project_ids: Mutex<HashMap<String, String>>,
}

impl GitLabAdapter {
    /// An adapter over the app's sign-ins.
    #[must_use]
    pub fn new(accounts: GitLabAccounts) -> Self {
        Self {
            accounts,
            namespaces: Mutex::default(),
            label_lists: Mutex::default(),
            project_ids: Mutex::default(),
        }
    }

    async fn client_for(&self, credential: &GitLabCredential) -> Result<GitLabClient, BoardError> {
        let credential = self.accounts.fresh(credential.clone()).await?;
        Ok(GitLabClient::new(&self.accounts, &credential))
    }

    async fn prepare(&self, repository: &str) -> Result<PreparedSource, BoardError> {
        let named = GitLabSource::decode(repository)?;
        let credentials = self.accounts.load().await;
        let url = named.url();
        let credential =
            credential_for_url(&credentials, &url).ok_or_else(|| not_connected(&named.base))?;
        // The server can be in a folder that the link's address has in its path.
        let path = url.get(credential.site.len() + 1..).unwrap_or_default();
        if path.is_empty() {
            return Err(not_a_link());
        }
        let client = self.client_for(credential).await?;
        let namespace = client.resolve_namespace(path).await;
        let namespace = namespace
            .map_err(|error| GITLAB.shown(error))?
            .ok_or_else(|| cannot_open(path))?;
        if let Some(board) = &named.board {
            client
                .check_board(&namespace, board)
                .await
                .map_err(|error| {
                    if GITLAB.has_status(&error, &[404]) {
                        BoardError::refusal(format!("No board {board} in {}.", namespace.full_path))
                    } else {
                        GITLAB.shown(error)
                    }
                })?;
        }
        let base = &credential.site;
        let source = GitLabSource {
            base: base.clone(),
            path: namespace.full_path.clone(),
            board: named.board,
        };
        Ok(PreparedSource {
            label: namespace.full_path,
            repository: Some(source.encode()),
            scope_kind: Some(namespace.kind),
            host: (!is_gitlab_com(base)).then(|| server_label(base).to_owned()),
        })
    }

    async fn page(
        &self,
        credential: &GitLabCredential,
        source: &GitLabSource,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
    ) -> Result<ImportFetchResult, BoardError> {
        let client = self.client_for(credential).await?;
        let is_first = input.page == 1.0;
        let namespace = self
            .namespace_for(&client, &input.repository, source, is_first)
            .await?;
        let label_lists = self
            .label_lists_for(&client, input, &namespace, source.board.as_deref())
            .await?;
        let per_page = Number::new(input.per_page.get().clamp(1.0, MAX_PER_PAGE));
        let since = input.since.as_deref();
        let (issues, has_next_page) = client
            .issues_page(&namespace, input.page, per_page, since)
            .await?;
        let ids = issues.iter().map(|issue| external_id(client.base(), issue));
        let already_imported =
            look_up_imported(find_already_imported, self.id(), ids.collect()).await?;
        let page = GitLabPage {
            base: client.base(),
            scope_kind: namespace.kind,
            label_lists: &label_lists,
            already_imported: &already_imported,
            now: self.accounts.clock.now_ms(),
        };
        let issues: Vec<_> = issues
            .iter()
            .map(|issue| to_external_issue(issue, &page))
            .collect();
        Ok(ImportFetchResult {
            total_count: Number::new(issues.len() as f64),
            issues,
            has_next_page,
        })
    }

    async fn namespace_for(
        &self,
        client: &GitLabClient,
        repository: &str,
        source: &GitLabSource,
        is_first: bool,
    ) -> Result<Namespace, BoardError> {
        let known = lock(&self.namespaces).get(repository).cloned();
        if let Some(known) = known.filter(|_| !is_first) {
            return Ok(known);
        }
        let namespace = client.resolve_namespace(&source.path).await?;
        let namespace = namespace.ok_or_else(|| cannot_open(&source.path))?;
        lock(&self.namespaces).insert(repository.to_owned(), namespace.clone());
        Ok(namespace)
    }

    /// The lists of the source's board. None when this account may not see boards.
    async fn label_lists_for(
        &self,
        client: &GitLabClient,
        input: &ImportFetchInput,
        namespace: &Namespace,
        board: Option<&str>,
    ) -> Result<Vec<String>, BoardError> {
        let known = lock(&self.label_lists).get(&input.repository).cloned();
        if let Some(known) = known.filter(|_| input.page != 1.0) {
            return Ok(known);
        }
        let lists = match client.boards(namespace).await {
            Err(error) if GITLAB.has_status(&error, &[403, 404]) => Vec::new(),
            boards => label_lists_in_order(board_for_source(&boards?, board)),
        };
        lock(&self.label_lists).insert(input.repository.clone(), lists.clone());
        Ok(lists)
    }

    async fn look_up(&self, link: &ParsedIssueLink) -> Result<IssueLookupResult, BoardError> {
        let project = link
            .repository
            .as_deref()
            .filter(|project| !project.is_empty());
        let (IssueTracker::Gitlab, Some(project)) = (link.tracker, project) else {
            return Ok(IssueLookupResult::Unavailable);
        };
        let credentials = self.accounts.load().await;
        let Some(credential) = credential_for_url(&credentials, &link.url) else {
            return Ok(IssueLookupResult::Unavailable);
        };
        let title = match self.client_for(credential).await {
            Ok(client) => {
                client
                    .title(project, link.pull_request, &link.issue_id)
                    .await
            }
            Err(error) => Err(error),
        };
        match title {
            Ok(Some(title)) => Ok(IssueLookupResult::Found { title }),
            Ok(None) => Ok(IssueLookupResult::NotFound),
            Err(error)
                if GITLAB
                    .refusal(&error)
                    .is_some_and(|refusal| is_no_answer_status(refusal.status))
                    || error.is_refusal()
                    || network_code(&error).is_some() =>
            {
                Ok(IssueLookupResult::Unavailable)
            }
            Err(error) => Err(error),
        }
    }

    /// Downloads one image. A file uploaded to GitLab comes through its API, which is where a token works.
    async fn download(
        &self,
        url: String,
        filename: String,
        credentials: &Sites<GitLabCredential>,
    ) -> Result<Option<DownloadedAttachment>, BoardError> {
        static UPLOAD: LazyLock<Regex> =
            LazyLock::new(|| pattern(&format!("^/({ANY}+)/uploads/([0-9a-f]{{16,}})/([^/?#]+)$")));
        let http = &*self.accounts.http;
        let credential = credential_for_url(credentials, &url);
        let upload = credential.and_then(|credential| {
            let found = UPLOAD.captures(url.get(credential.site.len()..)?)?;
            Some((credential, found))
        });
        let Some((credential, upload)) = upload else {
            return download_file(http, &url, &filename, &[]).await;
        };
        let project = async {
            let client = self.client_for(credential).await?;
            let id = self.project_id_for(&client, &upload[1]).await?;
            Ok::<_, BoardError>((client, id))
        };
        let (client, project_id) = match project.await {
            Ok(project) => project,
            Err(error) => {
                let error = error.name();
                tracing::warn!(
                    error,
                    "[gitlab/adapter] upload project unavailable; keeping the link"
                );
                return Ok(None);
            }
        };
        let (base, secret, file) = (client.base(), &upload[2], &upload[3]);
        let api_url = format!("{base}/api/v4/projects/{project_id}/uploads/{secret}/{file}");
        let file =
            download_file(http, &api_url, &filename, &client.authorization_headers()).await?;
        Ok(file.map(|file| DownloadedAttachment {
            source_url: url.clone(),
            ..file
        }))
    }

    async fn project_id_for(
        &self,
        client: &GitLabClient,
        path: &str,
    ) -> Result<String, BoardError> {
        let key = format!("{}|{path}", client.base());
        let known = lock(&self.project_ids).get(&key).cloned();
        if let Some(known) = known {
            return Ok(known);
        }
        let id = client.project_id(path).await?;
        lock(&self.project_ids).insert(key, id.clone());
        Ok(id)
    }
}

#[async_trait]
impl BoardAdapter for GitLabAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::Gitlab
    }

    fn display_name(&self) -> &'static str {
        "GitLab"
    }

    fn icon(&self) -> &'static str {
        "square-kanban"
    }

    fn work_item_type_is_item_type(&self) -> bool {
        true
    }

    async fn check_prerequisites(
        &self,
        repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        let credentials = self.accounts.load().await;
        let result = |message: Option<String>| PrerequisiteResult {
            cli_ok: true,
            auth_ok: message.is_none(),
            message,
        };
        let Some(repository) = repository.filter(|repository| !repository.is_empty()) else {
            let missing = credentials.is_empty();
            return Ok(result(
                missing.then(|| not_connected_message("GitLab").show()),
            ));
        };
        let source = GitLabSource::decode(repository)?;
        let Some(credential) = credential_for_url(&credentials, &source.url()) else {
            let message = not_connected_message(server_label(&source.base));
            return Ok(result(Some(message.show())));
        };
        let user = match self.client_for(credential).await {
            Ok(client) => client.current_user().await,
            Err(error) => Err(error),
        };
        // Anything but a refusal shows when the issues are read.
        let refusal = user.err().filter(|error| GITLAB.is_auth_refusal(error));
        Ok(result(refusal.map(|error| {
            let said = GITLAB
                .refusal(&error)
                .and_then(|refusal| refusal.code.clone());
            said.unwrap_or_else(|| rejected_token_message("GitLab").show())
        })))
    }

    fn prepare_source<'call>(
        &'call self,
        repository: &'call str,
        _project: Option<&'call SourceProject>,
    ) -> Supported<'call, PreparedSource> {
        Some(Box::pin(self.prepare(repository)))
    }

    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
        _project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError> {
        let source = GitLabSource::decode(&input.repository)?;
        let credentials = self.accounts.load().await;
        let credential = credentials
            .get(&source.base)
            .or_else(|| credential_for_url(&credentials, &source.url()))
            .ok_or_else(|| not_connected(&source.base))?;
        let page = self.page(credential, &source, input, find_already_imported);
        page.await.map_err(|error| GITLAB.shown(error))
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        let images = extract_inline_image_urls(markdown_body, self.accounts.clock.now_ms());
        if images.is_empty() {
            return Ok(Downloads::default());
        }
        let credentials = self.accounts.load().await;
        let downloads: Vec<_> = images
            .into_iter()
            .map(|image| self.download(image.url, image.filename, &credentials))
            .collect();
        run_downloads(downloads).await
    }

    fn keep_sign_in_alive(&self, now: Option<i64>) -> Supported<'_, ()> {
        Some(Box::pin(self.accounts.keep_alive(now)))
    }

    fn get_issue<'call>(
        &'call self,
        link: &'call ParsedIssueLink,
    ) -> Supported<'call, IssueLookupResult> {
        Some(Box::pin(self.look_up(link)))
    }
}
