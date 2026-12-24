//! The saved sign-ins of a service that runs on many servers: what is known of them without reading the file,
//! and the renewal of those made in the browser.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};
use indexmap::IndexSet;
use kangentic_boards_github_linear::error::BoardError;
use kangentic_boards_github_linear::outside::{Clock, Http};
use kangentic_boards_github_linear::shared::encrypted_secret_file::EncryptedSecretFile;
use kangentic_boards_github_linear::shared::service_parts::ServiceParts;
use kangentic_boards_github_linear::shared::sign_in_renewal::is_sign_in_renewal_due;
use kangentic_boards_github_linear::shared::site_credential_store::{
    SiteCredential, SiteCredentialStore, Sites,
};
use kangentic_shared_domain::js::{length, parse_date};
use kangentic_shared_types::Secret;
use url::Url;

use crate::js::lock;
use crate::service::OnceAtATime;
use crate::site_service::SiteService;

/// A token is renewed this long before it runs out.
const REFRESH_MARGIN_MS: i64 = 5 * 60_000;

/// A sign-in to one server of a service.
pub trait SiteAccount: SiteCredential {
    /// The service.
    const SERVICE: &'static SiteService;
    /// What else is remembered of the sign-ins. Its clones are the same.
    type Memory: Clone + Default + Send + Sync + 'static;

    /// What buys the next token, and when this one runs out. `None` for a token the user made.
    fn renewal(&self) -> Option<(&Secret, &str)>;

    /// When it was saved.
    fn saved_at(&self) -> &str;

    /// Trades the refresh token for a new pair. `now` is when the renewal began.
    fn renew(
        self,
        accounts: &SiteAccounts<Self>,
        now: i64,
    ) -> impl Future<Output = Result<Self, BoardError>> + Send;

    /// Whether a sign-in nobody uses may fail to be renewed like this without a report.
    fn is_expected_failure(error: &BoardError) -> bool;
}

type Loading<Account> = Shared<BoxFuture<'static, Arc<Sites<Account>>>>;

/// What is known without reading the file.
struct Known<Account> {
    /// The last read, and its number.
    read: Option<(u64, Loading<Account>)>,
    reads: u64,
    /// The servers, those connected first before the others.
    sites: IndexSet<String>,
}

/// A renewal that is done. The token it was bought with is spent.
struct Renewed<Account> {
    spent: Secret,
    renewed: Account,
}

/// Every server the user is signed in to. The app has one of these for each service, and its clones are the
/// same.
#[derive(Clone)]
pub struct SiteAccounts<Account: SiteAccount> {
    pub(crate) http: Arc<dyn Http>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) memory: Account::Memory,
    store: SiteCredentialStore<Account>,
    known: Arc<Mutex<Known<Account>>>,
    renewals: OnceAtATime<Account>,
    renewed: Arc<Mutex<HashMap<String, Renewed<Account>>>>,
    /// Whether a server runs the service, for each that said so.
    served: Arc<Mutex<HashMap<String, bool>>>,
}

/// What a server turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Probe {
    Served,
    Other,
    /// Nobody answered, with the reason.
    Unreachable(String),
}

/// `credentialForUrl`: the sign-in for an address, of the server with the longest address when one is inside
/// another.
#[must_use]
pub fn credential_for_url<'sites, Account: SiteAccount>(
    sites: &'sites Sites<Account>,
    url: &str,
) -> Option<&'sites Account> {
    let url = url.to_lowercase();
    let is_under = |account: &&Account| {
        let rest = url.strip_prefix(&account.site().to_lowercase());
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    // The last of the longest from behind is the first.
    let matching = sites.values().rev().filter(is_under);
    matching.max_by_key(|account| length(account.site()))
}

/// `hostNameOf`: the name of a server, without its port.
#[must_use]
pub fn host_name_of(site: &str) -> Option<String> {
    let url = Url::parse(site).ok()?;
    Some(url.host_str().unwrap_or_default().to_lowercase())
}

impl<Account: SiteAccount> SiteAccounts<Account> {
    pub(crate) fn over(parts: &ServiceParts, file: EncryptedSecretFile) -> Self {
        let known = Known {
            read: None,
            reads: 0,
            sites: IndexSet::new(),
        };
        Self {
            http: parts.http.clone(),
            clock: parts.clock.clone(),
            memory: Account::Memory::default(),
            store: SiteCredentialStore::new(file, parts.clock.clone()),
            known: Arc::new(Mutex::new(known)),
            renewals: OnceAtATime::default(),
            renewed: Arc::default(),
            served: Arc::default(),
        }
    }

    /// Every sign-in, read from the file.
    pub async fn load(&self) -> Sites<Account> {
        self.store.load().await
    }

    /// Every sign-in, read from the file only when nobody has since the last save.
    pub async fn cached(&self) -> Arc<Sites<Account>> {
        let read = {
            let mut known = lock(&self.known);
            if let Some((_, read)) = &known.read {
                read.clone()
            } else {
                known.reads += 1;
                let number = known.reads;
                let accounts = self.clone();
                let read = tokio::spawn(async move { accounts.read(number).await });
                let read = read.map(Result::unwrap_or_default).boxed().shared();
                known.read = Some((number, read.clone()));
                read
            }
        };
        read.await
    }

    async fn read(&self, number: u64) -> Arc<Sites<Account>> {
        let sites = Arc::new(self.load().await);
        let mut known = lock(&self.known);
        // One that was forgotten meanwhile can lack what was saved since, so it only adds.
        if known.read.as_ref().is_some_and(|(last, _)| *last == number) {
            known.sites.clear();
        }
        let loaded = sites.values().map(|account| account.site().to_owned());
        known.sites.extend(loaded);
        sites
    }

    /// Reads the file ahead, so that [`Self::connected_sites`] knows the servers.
    pub async fn warm(&self) {
        self.cached().await;
    }

    /// Reads the file again the next time.
    pub fn forget(&self) {
        lock(&self.known).read = None;
    }

    /// The servers, as far as they are known without reading the file.
    #[must_use]
    pub fn connected_sites(&self) -> IndexSet<String> {
        lock(&self.known).sites.clone()
    }

    /// Saves a sign-in. It is saved to the end, also when nobody waits for it any more.
    ///
    /// # Errors
    ///
    /// When it cannot be encrypted, or a file that cannot be read cannot be kept.
    pub async fn save(&self, account: Account) -> Result<(), BoardError> {
        let (accounts, site) = (self.clone(), account.site().to_owned());
        let save = self.store.save(account);
        let saved = tokio::spawn(async move {
            let saved = save.await;
            let mut known = lock(&accounts.known);
            if saved.is_ok() {
                known.sites.insert(site);
            }
            known.read = None;
            saved
        });
        saved
            .await
            .unwrap_or_else(|error| Err(BoardError::Other(error.to_string())))
    }

    /// The sign-in, renewed when it is about to run out.
    ///
    /// # Errors
    ///
    /// When the service refuses to renew it or does not answer, or the renewed one cannot be saved.
    pub async fn fresh(&self, account: Account) -> Result<Account, BoardError> {
        self.fresh_at(account, false, self.clock.now_ms()).await
    }

    /// The same at this time, and always with `force`.
    pub(crate) async fn fresh_at(
        &self,
        account: Account,
        force: bool,
        now: i64,
    ) -> Result<Account, BoardError> {
        let Some((refresh_token, expires_at)) = account.renewal() else {
            return Ok(account);
        };
        let expires_at = parse_date(expires_at, &self.clock.zone());
        if !force && expires_at.is_some_and(|expires_at| expires_at - now > REFRESH_MARGIN_MS) {
            return Ok(account);
        }
        let (site, spent) = (account.site().to_owned(), refresh_token.clone());
        if let Some(renewed) = self.renewed_with(&site, &spent) {
            return Ok(renewed);
        }
        let (accounts, key) = (self.clone(), site.clone());
        let renewal = async move {
            // Another one can have ended since the look above.
            if let Some(renewed) = accounts.renewed_with(&site, &spent) {
                return Ok(renewed);
            }
            let renewed = account.renew(&accounts, now).await?;
            // Before the save. The token is spent, so a caller that still has it gets this one even when the
            // save fails.
            let last = Renewed {
                spent,
                renewed: renewed.clone(),
            };
            lock(&accounts.renewed).insert(site, last);
            accounts.save(renewed.clone()).await?;
            Ok(renewed)
        };
        self.renewals.run(&key, renewal).await
    }

    /// The sign-in that the last renewal on this server bought with this token.
    fn renewed_with(&self, site: &str, refresh_token: &Secret) -> Option<Account> {
        let renewed = lock(&self.renewed);
        let last = renewed.get(site).filter(|last| last.spent == *refresh_token);
        last.map(|last| last.renewed.clone())
    }

    /// `keepSignInAlive`: renews every sign-in in the browser that is a week old. The others are still renewed
    /// after one that fails.
    pub(crate) async fn keep_alive(&self, now: Option<i64>) -> Result<(), BoardError> {
        let now = now.unwrap_or_else(|| self.clock.now_ms());
        let mut unexpected = Ok(());
        for account in self.load().await.into_values() {
            if account.renewal().is_none() || !is_sign_in_renewal_due(account.saved_at(), now) {
                continue;
            }
            match self.fresh_at(account, true, now).await {
                Err(error) if !Account::is_expected_failure(&error) => {
                    unexpected = unexpected.and(Err(error));
                }
                _ => {}
            }
        }
        unexpected
    }

    /// Whether the server at this address runs the service.
    pub(crate) async fn probe(&self, base: &str) -> Result<Probe, BoardError> {
        use kangentic_boards_github_linear::shared::network_error::network_code;

        let known = lock(&self.served).get(base).copied();
        let is_served = match known {
            Some(is_served) => is_served,
            None => match Account::SERVICE.probe(&*self.http, base).await {
                Ok((is_served, is_lasting)) => {
                    if is_lasting {
                        lock(&self.served).insert(base.to_owned(), is_served);
                    }
                    is_served
                }
                Err(error) => match network_code(&error) {
                    Some(code) => return Ok(Probe::Unreachable(code.to_owned())),
                    None => return Err(error),
                },
            },
        };
        Ok(if is_served { Probe::Served } else { Probe::Other })
    }
}
