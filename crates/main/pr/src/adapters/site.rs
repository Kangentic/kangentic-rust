//! What GitLab and Bitbucket share: a company can run a server of its own, the user signs in to each one, and
//! every answer comes over HTTP.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};
use kangentic_agent_common::clock::Clock;
use kangentic_boards_shared::error::{BoardError, ServiceError};
use kangentic_boards_shared::services::site_accounts::{
    SiteAccount, SiteAccounts, credential_for_url, host_name_of,
};
use kangentic_boards_shared::shared::network_error::network_code;
use kangentic_boards_shared::shared::unclassified_defect::{
    DefectReports, PrLookupCaller, PrReadProvider, PrReadRun, report_unclassified_defect,
};
use kangentic_git_core::Git;
use kangentic_shared_types::Number;
use serde_json::Value;
use tokio::sync::Semaphore;
use url::Url;

use crate::shared::errors::PrError;
use crate::shared::refused_sign_ins::{RefusedSignIns, SavedSignIn};
use crate::shared::remotes::Remotes;

const CONCURRENCY: usize = 3;
/// How long something that was read about a repository counts.
pub(super) const SEEN_TTL_MS: i64 = 5 * 60 * 1000;

/// What a connector for such a service works with.
pub struct SiteConnectorParts<Account: SiteAccount> {
    /// The servers the user is signed in to.
    pub accounts: SiteAccounts<Account>,
    /// Tells which commits a base branch already has.
    pub git: Git,
    /// The remotes of a repository.
    pub remotes: Arc<dyn Remotes>,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// Takes the failures that are the app's own fault.
    pub reports: Arc<dyn DefectReports>,
}

/// What is particular to one service.
pub(super) struct Provider {
    pub name: &'static str,
    pub reported_as: PrReadProvider,
    /// The service's own answer that something is wrong.
    pub refusal_of: fn(&BoardError) -> Option<&ServiceError>,
}

/// Where a repository is.
pub(super) struct Place {
    /// The server as the user reads it, with its port.
    pub host: String,
    /// The same without its port.
    pub host_name: String,
    pub web_url: String,
}

type Reading = Shared<BoxFuture<'static, Result<(), PrError>>>;

/// The repositories a sign-in could open lately, and the ones that are being asked for.
#[derive(Default)]
struct Repositories {
    seen_at: HashMap<String, i64>,
    readings: HashMap<String, Reading>,
}

/// The servers of one service.
pub(super) struct Site<Account: SiteAccount> {
    pub parts: SiteConnectorParts<Account>,
    pub provider: &'static Provider,
    turns: Semaphore,
    refused: RefusedSignIns,
    repositories: Arc<Mutex<Repositories>>,
}

fn saved<Account: SiteAccount>(account: &Account) -> SavedSignIn {
    SavedSignIn {
        site: account.site().to_owned(),
        saved_at: account.saved_at().to_owned(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `new URL(url).host`, which fails for an address such as one with a port that no server can have.
pub(super) fn host_of(url: &str) -> Result<String, BoardError> {
    let url = Url::parse(url).map_err(|_| BoardError::unexpected_shape("Invalid URL"))?;
    let host = url.host_str().unwrap_or_default();
    Ok(url
        .port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}")))
}

/// A member of a list or an answer the original reads into. That fails in JavaScript when it is nothing.
pub(super) fn present(value: &Value) -> Result<&Value, BoardError> {
    if value.is_null() {
        Err(BoardError::unexpected_shape("the answer has nothing in it"))
    } else {
        Ok(value)
    }
}

/// The number of a pull request in an answer.
pub(super) fn number_in(value: &Value) -> Option<Number> {
    value.as_f64().map(Number::new)
}

/// The number or the address of the pull request that was picked. The original goes on without one, which no
/// caller can use.
pub(super) fn needed<Part>(part: Option<Part>, name: &str) -> Result<Part, BoardError> {
    part.ok_or_else(|| BoardError::unexpected_shape(format!("the pull request has no {name}")))
}

/// The text of a field.
pub(super) fn text_in(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// The text of a field that has one with something in it.
pub(super) fn filled_in(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

/// The number after the prefix of a check's id. The connector made the id, so it is all digits.
pub(super) fn id_after(prefix: &str, id: &str) -> Option<u64> {
    const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
    let digits = id.strip_prefix(prefix)?;
    if !kangentic_shared_domain::js::is_digits(digits) {
        return None;
    }
    let number = digits.parse().ok()?;
    (1..=MAX_SAFE_INTEGER).contains(&number).then_some(number)
}

impl<Account: SiteAccount> Site<Account> {
    pub fn new(provider: &'static Provider, parts: SiteConnectorParts<Account>) -> Self {
        Self {
            parts,
            provider,
            turns: Semaphore::new(CONCURRENCY),
            refused: RefusedSignIns::default(),
            repositories: Arc::default(),
        }
    }

    pub fn now(&self) -> i64 {
        self.parts.clock.now_ms()
    }

    fn reconnect(&self) -> String {
        format!(
            "Reconnect {} in Backlog > Import Tasks.",
            self.provider.name
        )
    }

    /// `credentialForRemote`: the sign-in for an address, or else one on a server with the same name.
    pub async fn account_for(&self, url: &str, host_name: Option<&str>) -> Option<Account> {
        let accounts = self.parts.accounts.cached().await;
        let is_on_host = |account: &&Account| {
            host_name.is_some() && host_name_of(account.site()).as_deref() == host_name
        };
        credential_for_url(&accounts, url)
            .or_else(|| accounts.values().find(is_on_host))
            .cloned()
    }

    pub fn was_refused(&self, account: &Account) -> bool {
        self.refused.was_refused(&saved(account))
    }

    /// `signInMissingForUrl`: the service to sign in to before this pull request can be read.
    pub async fn sign_in_missing_for(&self, url: &str) -> Option<String> {
        let account = self.account_for(url, host_name_of(url).as_deref()).await;
        let is_usable = account.is_some_and(|account| !self.was_refused(&account));
        (!is_usable).then(|| self.provider.name.to_owned())
    }

    /// `viaGitLab` and `viaBitbucket`: asks with the sign-in for this repository, three at a time, and tells
    /// what a failure means for the user.
    pub async fn ask<T>(
        &self,
        place: &Place,
        stage: &'static str,
        caller: Option<PrLookupCaller>,
        operation: impl AsyncFnOnce(Account) -> Result<T, PrError>,
    ) -> Result<T, PrError> {
        // It only fails once it is closed, and nothing closes it.
        let _turn = self.turns.acquire().await.ok();
        let account = self
            .account_for(&place.web_url, Some(&place.host_name))
            .await;
        let account = account.ok_or_else(|| PrError::SignInRequired {
            host: place.host.clone(),
        })?;
        let mut sign_in = saved(&account);
        let answer = match self.parts.accounts.fresh(account).await {
            Ok(current) => {
                sign_in = saved(&current);
                operation(current).await
            }
            Err(error) => Err(error.into()),
        };
        match answer {
            Ok(answer) => {
                self.refused.note_answer(&sign_in, None);
                Ok(answer)
            }
            Err(PrError::Board(error)) => {
                if let Some(refusal) = (self.provider.refusal_of)(&error) {
                    self.refused.note_answer(&sign_in, Some(refusal.status));
                }
                Err(self.explained(error, place, stage, caller))
            }
            Err(error) => Err(error),
        }
    }

    fn explained(
        &self,
        error: BoardError,
        place: &Place,
        stage: &'static str,
        caller: Option<PrLookupCaller>,
    ) -> PrError {
        let (host, name) = (&place.host, self.provider.name);
        if let Some(code) = network_code(&error) {
            return PrError::Transient(format!("Couldn't reach {host} ({code})."));
        }
        let run = PrReadRun {
            caller,
            ran_for_ms: None,
        };
        if self.report_defect(&error, stage, run) {
            return PrError::Transient(format!(
                "{name} answered in a shape Kangentic could not read."
            ));
        }
        if let Some(refusal) = (self.provider.refusal_of)(&error) {
            return match refusal.status {
                401 => PrError::SignInRequired { host: host.clone() },
                403 => {
                    let said = refusal.code.clone();
                    let said = said.unwrap_or_else(|| format!("{name} refused this sign-in."));
                    PrError::Unavailable(format!("{said} {}", self.reconnect()))
                }
                408 | 429 | 500.. => PrError::Transient(refusal.message.clone()),
                _ => PrError::Unavailable(refusal.message.clone()),
            };
        }
        match error {
            BoardError::Refusal(message) => PrError::Transient(message),
            other => PrError::Board(other),
        }
    }

    fn report_defect(&self, error: &BoardError, stage: &str, run: PrReadRun) -> bool {
        let reports = &*self.parts.reports;
        report_unclassified_defect(reports, error, self.provider.reported_as, stage, None, run)
    }

    /// Whether the service itself said that there is no such thing.
    pub fn is_not_found(&self, error: &BoardError) -> bool {
        self.has_status(error, &[404])
    }

    pub fn has_status(&self, error: &BoardError, statuses: &[u16]) -> bool {
        (self.provider.refusal_of)(error).is_some_and(|refusal| statuses.contains(&refusal.status))
    }

    /// What the service said when it refused a new pull request, or else the failure itself.
    pub fn create_error(&self, error: BoardError) -> PrError {
        match (self.provider.refusal_of)(&error) {
            Some(refusal) if matches!(refusal.status, 400 | 409 | 422) => PrError::CreateRefused {
                output: refusal
                    .code
                    .clone()
                    .unwrap_or_else(|| refusal.message.clone()),
            },
            _ => error.into(),
        }
    }

    /// `ensureProjectVisible` and `ensureRepositoryVisible`: reads the repository once in a while, so that one
    /// this sign-in cannot open is never taken for one without the pull request. Everyone who asks at the same
    /// time waits for the same read. `named` is what the message calls the repository.
    pub async fn ensure_visible(
        &self,
        key: String,
        named: &str,
        host: &str,
        read: impl Future<Output = Result<(), BoardError>> + Send + 'static,
    ) -> Result<(), PrError> {
        let now = self.now();
        let reading = {
            let mut repositories = lock(&self.repositories);
            let seen_at = repositories.seen_at.get(&key);
            if seen_at.is_some_and(|seen_at| now - seen_at < SEEN_TTL_MS) {
                return Ok(());
            }
            if let Some(reading) = repositories.readings.get(&key) {
                reading.clone()
            } else {
                let missing = format!(
                    "No {named} on {host} that this {} sign-in can open. {}",
                    self.provider.name,
                    self.reconnect()
                );
                let (known, clock) = (
                    Arc::clone(&self.repositories),
                    Arc::clone(&self.parts.clock),
                );
                let (own_key, refusal_of) = (key.clone(), self.provider.refusal_of);
                let reading = async move {
                    let answer = read.await;
                    let mut known = lock(&known);
                    known.readings.remove(&own_key);
                    match answer {
                        Ok(()) => {
                            known.seen_at.insert(own_key, clock.now_ms());
                            Ok(())
                        }
                        Err(error)
                            if refusal_of(&error).is_some_and(|refusal| refusal.status == 404) =>
                        {
                            Err(PrError::Unavailable(missing))
                        }
                        Err(error) => Err(error.into()),
                    }
                };
                let reading = reading.boxed().shared();
                repositories.readings.insert(key, reading.clone());
                reading
            }
        };
        reading.await
    }
}
