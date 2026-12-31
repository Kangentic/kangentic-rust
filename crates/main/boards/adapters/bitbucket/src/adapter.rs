//! `BitbucketAdapter`

use async_trait::async_trait;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::adapter::{
    BoardAdapter, Downloads, FindImported, PreparedSource, PrerequisiteResult, SourceProject,
    Supported, look_up_imported,
};
use kangentic_boards_shared::shared::connect_messages::{
    not_connected_message, rejected_token_message,
};
use kangentic_boards_shared::shared::download_file::download_all_or_fail;
use kangentic_boards_shared::shared::mapping::extract_inline_image_urls;
use kangentic_boards_shared::shared::network_error::{is_no_answer_status, network_code};
use kangentic_boards_shared::shared::site_credential_store::Sites;
use kangentic_shared_domain::issue_links::{IssueLookupResult, ParsedIssueLink};
use kangentic_shared_domain::js::{encode_uri_component, trim};
use kangentic_shared_types::{
    BitbucketAuthStatus, BitbucketAuthStatusReason, BitbucketDeployment, BoardConnectPrefill,
    ExternalSource, ImportFetchInput, ImportFetchResult, IssueTracker, Number,
};

use super::accounts::{BITBUCKET, BitbucketAccounts, BitbucketCredential};
use super::client::{BitbucketClient, CLOUD_MAX_PAGE, DATA_CENTER_MAX_PAGE};
use super::mapper::PullRequest;
use super::source::{BitbucketSource, CLOUD_SITE, is_cloud};
use crate::answer::{filled, number};
use crate::service::{host_label, not_connected, server_label};
use crate::site_accounts::{Probe, credential_for_url};

pub(super) fn deployment_of(base: &str) -> BitbucketDeployment {
    if is_cloud(base) {
        BitbucketDeployment::Cloud
    } else {
        BitbucketDeployment::Datacenter
    }
}

/// `probeBitbucketServer`: whether there is a Bitbucket at this address.
pub(super) async fn probe(accounts: &BitbucketAccounts, base: &str) -> Result<Probe, BoardError> {
    if is_cloud(base) {
        return Ok(Probe::Served);
    }
    accounts.probe(base).await
}

/// `getAuthStatus`: whether the user is signed in to the Bitbucket that a link or a saved source names.
pub(super) async fn auth_status(
    accounts: &BitbucketAccounts,
    target: Option<&str>,
) -> Result<BitbucketAuthStatus, BoardError> {
    let credentials = accounts.load().await;
    let status = |connected: bool| BitbucketAuthStatus {
        connected,
        site: None,
        deployment: None,
        account: None,
        prefill: None,
        reason: (!connected).then_some(BitbucketAuthStatusReason::None),
    };
    let on_site =
        |status: BitbucketAuthStatus, site: &str, email: Option<String>| BitbucketAuthStatus {
            deployment: Some(deployment_of(site)),
            prefill: Some(BoardConnectPrefill {
                site: Some(server_label(site).to_owned()),
                email,
                ..BoardConnectPrefill::default()
            }),
            site: Some(site.to_owned()),
            ..status
        };
    let Some(target) = target.filter(|target| !trim(target).is_empty()) else {
        return Ok(status(!credentials.is_empty()));
    };
    let source = BitbucketSource::read(target)?;
    if let Some(credential) = credential_for_url(&credentials, &source.web_url()) {
        return Ok(BitbucketAuthStatus {
            account: Some(credential.account.clone()),
            ..on_site(status(true), &credential.site, credential.email.clone())
        });
    }
    let host = || host_label(&source.base);
    match probe(accounts, &source.base).await? {
        Probe::Served => Ok(on_site(status(false), &source.base, None)),
        Probe::Other => Err(BoardError::refusal(format!(
            "{} is not a Bitbucket server.",
            host()
        ))),
        Probe::Unreachable(_) => Err(BoardError::refusal(format!("Couldn't reach {}.", host()))),
    }
}

/// `BitbucketAdapter`
pub struct BitbucketAdapter {
    accounts: BitbucketAccounts,
}

impl BitbucketAdapter {
    /// An adapter over the app's sign-ins.
    #[must_use]
    pub const fn new(accounts: BitbucketAccounts) -> Self {
        Self { accounts }
    }

    async fn client_for(
        &self,
        credential: &BitbucketCredential,
    ) -> Result<BitbucketClient, BoardError> {
        let credential = self.accounts.fresh(credential.clone()).await?;
        Ok(BitbucketClient::new(&self.accounts, &credential))
    }

    /// `credentialFor`
    async fn client_of(&self, source: &BitbucketSource) -> Result<BitbucketClient, BoardError> {
        let credentials = self.accounts.load().await;
        let credential = credentials
            .get(&source.base)
            .or_else(|| credential_for_url(&credentials, &source.web_url()));
        self.client_for(credential.ok_or_else(|| not_connected(&source.base))?)
            .await
    }

    async fn prepare(&self, repository: &str) -> Result<PreparedSource, BoardError> {
        let source = BitbucketSource::decode(repository)?;
        let opened = async {
            self.client_of(&source)
                .await?
                .request(&source.route(), &[])
                .await
        };
        let name = source.full_name();
        opened.await.map_err(|error| {
            if BITBUCKET.has_status(&error, &[404]) {
                BoardError::refusal(format!("No repository {name} that this account can open."))
            } else {
                BITBUCKET.shown(error)
            }
        })?;
        Ok(PreparedSource {
            label: name,
            repository: Some(repository.to_owned()),
            scope_kind: None,
            host: (!is_cloud(&source.base)).then(|| server_label(&source.base).to_owned()),
        })
    }

    async fn page(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
    ) -> Result<ImportFetchResult, BoardError> {
        let source = BitbucketSource::decode(&input.repository)?;
        let client = self.client_of(&source).await?;
        let per_page = input.per_page.get().max(1.0);
        let (pull_requests, has_next_page) = if client.is_cloud() {
            cloud_page(&client, &source, input.page, per_page).await?
        } else {
            data_center_page(&client, &source, input.page.get(), per_page).await?
        };
        let ids = pull_requests
            .iter()
            .map(|pull_request| pull_request.external_id(&source));
        let already_imported =
            look_up_imported(find_already_imported, self.id(), ids.collect()).await?;
        let now = self.accounts.clock.now_ms();
        let issues: Vec<_> = pull_requests
            .into_iter()
            .map(|pull_request| pull_request.into_issue(&source, &already_imported, now))
            .collect();
        Ok(ImportFetchResult {
            total_count: Number::new(issues.len() as f64),
            issues,
            has_next_page,
        })
    }

    async fn look_up(&self, link: &ParsedIssueLink) -> Result<IssueLookupResult, BoardError> {
        let mut repository = link.repository.as_deref().unwrap_or_default().split('/');
        let mut part = || repository.next().filter(|part| !part.is_empty());
        let (IssueTracker::Bitbucket, true, Some(owner), Some(repo)) =
            (link.tracker, link.pull_request, part(), part())
        else {
            return Ok(IssueLookupResult::Unavailable);
        };
        let credentials = self.accounts.load().await;
        let Some(credential) = credential_for_url(&credentials, &link.url) else {
            return Ok(IssueLookupResult::Unavailable);
        };
        // The original asks a server of the user's own for a path of bitbucket.org too, which it does not have.
        let source = BitbucketSource {
            base: CLOUD_SITE.to_owned(),
            owner: owner.to_owned(),
            repo: repo.to_owned(),
        };
        let number = encode_uri_component(&link.issue_id);
        let route = format!("{}/pullrequests/{number}", source.route());
        let asked = async {
            self.client_for(credential)
                .await?
                .request(&route, &[])
                .await
        };
        match asked.await {
            Ok(answer) => Ok(filled(&answer.data["title"])
                .filter(|title| !trim(title).is_empty())
                .map_or(IssueLookupResult::Unavailable, |title| {
                    IssueLookupResult::Found {
                        title: title.to_owned(),
                    }
                })),
            Err(error) => match BITBUCKET.refusal(&error).map(|refusal| refusal.status) {
                Some(404) => Ok(IssueLookupResult::NotFound),
                Some(status) if is_no_answer_status(status) => Ok(IssueLookupResult::Unavailable),
                None if error.is_refusal() || network_code(&error).is_some() => {
                    Ok(IssueLookupResult::Unavailable)
                }
                _ => Err(error),
            },
        }
    }
}

type Page = (Vec<PullRequest>, bool);

/// `pullRequestsPage` at bitbucket.org.
async fn cloud_page(
    client: &BitbucketClient,
    source: &BitbucketSource,
    page: Number,
    per_page: f64,
) -> Result<Page, BoardError> {
    let query = [
        ("state", "OPEN".to_owned()),
        ("sort", "-updated_on".to_owned()),
        (
            "pagelen",
            Number::new(per_page.min(CLOUD_MAX_PAGE)).to_string(),
        ),
        ("page", page.to_string()),
    ];
    let path = format!("{}/pullrequests", source.route());
    let mut answer = client.request(&path, &query).await?.data;
    let web_url = source.web_url();
    let rows = client.values(&mut answer)?;
    let rows = rows
        .iter()
        .map(|raw| PullRequest::from_cloud(raw, &web_url));
    Ok((rows.collect::<Result<_, _>>()?, answer["next"].is_string()))
}

/// `pullRequestsPage` on a server of the user's own, which can answer with fewer than it was asked for.
async fn data_center_page(
    client: &BitbucketClient,
    source: &BitbucketSource,
    page: f64,
    per_page: f64,
) -> Result<Page, BoardError> {
    let limit = per_page.min(DATA_CENTER_MAX_PAGE);
    let path = format!("{}/pull-requests", source.route());
    let web_url = source.web_url();
    let mut pull_requests = Vec::new();
    let mut start = (page.max(1.0) - 1.0) * limit;
    let mut is_last_page = false;
    while (pull_requests.len() as f64) < limit && !is_last_page {
        let missing = limit - pull_requests.len() as f64;
        let query = [
            ("state", "OPEN".to_owned()),
            ("order", "NEWEST".to_owned()),
            ("limit", Number::new(missing).to_string()),
            ("start", Number::new(start).to_string()),
        ];
        let mut answer = client.request(&path, &query).await?.data;
        let rows = client.values(&mut answer)?;
        for raw in &rows {
            pull_requests.push(PullRequest::from_data_center(raw, &web_url)?);
        }
        let next = number(&answer["nextPageStart"]).map(Number::get);
        match next.filter(|next| *next > start && !rows.is_empty() && answer["isLastPage"] == false)
        {
            Some(next) => start = next,
            None => is_last_page = true,
        }
    }
    Ok((pull_requests, !is_last_page))
}

#[async_trait]
impl BoardAdapter for BitbucketAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::Bitbucket
    }

    fn display_name(&self) -> &'static str {
        "Bitbucket"
    }

    fn icon(&self) -> &'static str {
        "git-pull-request"
    }

    fn work_item_type_is_item_type(&self) -> bool {
        false
    }

    async fn check_prerequisites(
        &self,
        repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        let credentials: Sites<_> = self.accounts.load().await;
        let result = |message: Option<String>| PrerequisiteResult {
            cli_ok: true,
            auth_ok: message.is_none(),
            message,
        };
        let Some(repository) = repository.filter(|repository| !repository.is_empty()) else {
            let missing = credentials.is_empty();
            return Ok(result(
                missing.then(|| not_connected_message("Bitbucket").show()),
            ));
        };
        let source = BitbucketSource::decode(repository)?;
        let Some(credential) = credential_for_url(&credentials, &source.web_url()) else {
            let message = not_connected_message(server_label(&source.base));
            return Ok(result(Some(message.show())));
        };
        let user = match self.client_for(credential).await {
            Ok(client) => client.current_user().await,
            Err(error) => Err(error),
        };
        // Anything but a refusal shows when the pull requests are read.
        let refusal = user.err().filter(|error| BITBUCKET.is_auth_refusal(error));
        Ok(result(refusal.map(|error| {
            let said = BITBUCKET
                .refusal(&error)
                .and_then(|refusal| refusal.code.clone());
            said.unwrap_or_else(|| rejected_token_message("Bitbucket").show())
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
        let page = self.page(input, find_already_imported);
        page.await.map_err(|error| BITBUCKET.shown(error))
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        let images = extract_inline_image_urls(markdown_body, self.accounts.clock.now_ms());
        let images: Vec<_> = images
            .into_iter()
            .map(|image| (image.url, image.filename))
            .collect();
        download_all_or_fail(&*self.accounts.http, &images, &[]).await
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
