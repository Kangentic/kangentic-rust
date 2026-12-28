//! The saved sign-ins, and the renewal of those made in the browser: `credential-store.ts` and
//! `oauth-tokens.ts`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_boards_shared::error::{BoardError, ServiceError};
use kangentic_boards_shared::outside::{Clock, Fetched, Http, HttpRequest, fetch};
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use kangentic_boards_shared::shared::sign_in_renewal::is_sign_in_renewal_due;
use kangentic_boards_shared::shared::site_credential_store::{
    SiteCredential, SiteCredentialStore, Sites,
};
use kangentic_shared_domain::js::parse_date;
use kangentic_shared_types::{JiraConnectMethod, JiraDeployment, Secret};
use serde::{Deserialize as _, Serialize};
use serde_json::{Value, json};

use crate::answer::{filled, parse_json, text};
use crate::js::{invalid_time, lock, to_iso_string};
use crate::service::OnceAtATime;

const REFRESH_URL: &str = "https://kangentic.com/oauth/jira/refresh";
const REFRESH_TIMEOUT: Duration = Duration::from_secs(30);
/// A token is renewed this long before it runs out.
const REFRESH_MARGIN_MS: i64 = 5 * 60_000;
const REFRESH_REJECTED: &str = "JiraRefreshRejectedError";
const REFRESH_UNAVAILABLE: &str = "JiraRefreshUnavailableError";

/// `JiraSiteCredential`: a sign-in to one Jira, in the same file and form as the Electron app's.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JiraCredential {
    /// The address of the Jira.
    pub site: String,
    /// Atlassian's own, or a server of somebody else.
    pub deployment: JiraDeployment,
    /// How the user signed in.
    pub method: JiraConnectMethod,
    /// Goes with an API token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Goes with a password.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// The token or password.
    pub secret: Secret,
    /// Buys the next token of a sign-in in the browser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<Secret>,
    /// When the token runs out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    /// Atlassian's id for the site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud_id: Option<String>,
    /// Whether requests go to Atlassian's gateway, not to the site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via_gateway: Option<bool>,
    /// Who this is.
    pub account: String,
    /// When it was saved.
    pub saved_at: String,
}

impl SiteCredential for JiraCredential {
    fn site(&self) -> &str {
        &self.site
    }

    /// `isCredential`
    fn from_stored(stored: &Value) -> Option<Self> {
        let known = |key: &str| filled(&stored[key]).map(str::to_owned);
        let credential = Self {
            site: known("site")?,
            deployment: JiraDeployment::deserialize(&stored["deployment"]).ok()?,
            method: JiraConnectMethod::deserialize(&stored["method"]).ok()?,
            email: known("email"),
            username: known("username"),
            secret: Secret(known("secret")?),
            refresh_token: known("refreshToken").map(Secret),
            expires_at: stored["expiresAt"].as_str().map(str::to_owned),
            cloud_id: known("cloudId"),
            via_gateway: stored["viaGateway"].as_bool(),
            account: text(&stored["account"]),
            saved_at: text(&stored["savedAt"]),
        };
        let is_whole = credential.method != JiraConnectMethod::Oauth
            || (credential.refresh_token.is_some()
                && credential.expires_at.is_some()
                && credential.cloud_id.is_some());
        is_whole.then_some(credential)
    }
}

/// `holdsGrant`
fn holds_grant(credential: Option<&JiraCredential>, refresh_token: Option<&Secret>) -> bool {
    credential.is_some_and(|credential| {
        credential.method == JiraConnectMethod::Oauth
            && credential.refresh_token.as_ref() == refresh_token
    })
}

/// `JiraTokenSet`
#[derive(Debug, Clone, PartialEq)]
pub(super) struct JiraTokens {
    pub(super) access_token: Secret,
    pub(super) refresh_token: Secret,
    pub(super) expires_at: String,
}

/// `parseAtlassianTokenAnswer`: `None` for an answer without tokens. As in the original, a lifetime past the
/// last date there is fails with an error of its own.
pub(super) fn parse_token_answer(text: &str, now: i64) -> Result<Option<JiraTokens>, BoardError> {
    let answer = parse_json(text).unwrap_or_default();
    let lifetime = answer["expires_in"]
        .as_f64()
        .filter(|seconds| *seconds > 0.0);
    let (Some(access_token), Some(refresh_token), Some(lifetime)) = (
        filled(&answer["access_token"]),
        filled(&answer["refresh_token"]),
        lifetime,
    ) else {
        return Ok(None);
    };
    Ok(Some(JiraTokens {
        access_token: Secret(access_token.to_owned()),
        refresh_token: Secret(refresh_token.to_owned()),
        expires_at: to_iso_string((now as f64 + lifetime * 1000.0) as i64)
            .ok_or_else(invalid_time)?,
    }))
}

/// `oauthErrorCode`: Atlassian's code, when it is one.
fn oauth_error_code(text: &str) -> Option<String> {
    let body = parse_json(text).ok()?;
    let code = filled(&body["error"])?;
    let is_code = code.len() <= 64
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_');
    is_code.then(|| code.to_owned())
}

/// `JiraRefreshUnavailableError`: the renewal got no answer it can use. The status is 0 when there was none.
fn refresh_unavailable(status: u16) -> BoardError {
    ServiceError {
        name: REFRESH_UNAVAILABLE,
        message: "Couldn't renew the Atlassian sign-in.".to_owned(),
        status,
        code: None,
        retry_after_ms: None,
    }
    .into()
}

pub(super) fn is_refresh_rejected(error: &BoardError) -> bool {
    error.name() == REFRESH_REJECTED
}

pub(super) fn is_refresh_unavailable(error: &BoardError) -> bool {
    error.name() == REFRESH_UNAVAILABLE
}

/// `refreshJiraTokens`: trades a refresh token for a new pair.
async fn refresh_tokens(
    http: &dyn Http,
    refresh_token: Option<&Secret>,
    now: impl Fn() -> i64,
) -> Result<JiraTokens, BoardError> {
    let refresh_token = refresh_token.map_or("", |token| token.0.as_str());
    let request = HttpRequest::post(
        REFRESH_URL,
        json!({ "refresh_token": refresh_token }).to_string(),
    )
    .header("content-type", "application/json")
    .header("accept", "application/json");
    let read = |answer: Fetched| Ok((answer.status, answer.is_ok(), answer.text()?));
    let answer = fetch(http, request, REFRESH_TIMEOUT).await.and_then(read);
    let (status, is_ok, text) = answer.map_err(|error| {
        tracing::debug!(
            error = error.name(),
            "the renewal of a Jira sign-in got no answer"
        );
        refresh_unavailable(0)
    })?;
    if is_ok {
        return parse_token_answer(&text, now())?.ok_or_else(|| refresh_unavailable(status));
    }
    if matches!(status, 408 | 429 | 500..) {
        return Err(refresh_unavailable(status));
    }
    Err(ServiceError {
        name: REFRESH_REJECTED,
        message: "Atlassian refused the saved sign-in.".to_owned(),
        status,
        code: oauth_error_code(&text),
        retry_after_ms: None,
    }
    .into())
}

/// A renewed sign-in that could not be saved. The token it was bought with is spent.
#[derive(Clone)]
struct UnsavedRenewal {
    renewed: JiraCredential,
    stored_refresh_token: Option<Secret>,
}

/// Every Jira the user is signed in to. The app has one of these, and its clones are the same.
#[derive(Clone)]
pub struct JiraAccounts {
    pub(super) http: Arc<dyn Http>,
    pub(super) clock: Arc<dyn Clock>,
    store: SiteCredentialStore<JiraCredential>,
    renewals: OnceAtATime<JiraCredential>,
    unsaved: Arc<Mutex<HashMap<String, UnsavedRenewal>>>,
}

impl JiraAccounts {
    /// The sign-ins saved on this computer.
    #[must_use]
    pub fn new(parts: &ServiceParts) -> Self {
        let file = parts.secret_file(
            "jira-credentials.json",
            "jira_credential",
            "[jira/credential-store]",
            "credentials",
        );
        Self {
            http: parts.http.clone(),
            clock: parts.clock.clone(),
            store: SiteCredentialStore::new(file, parts.clock.clone()),
            renewals: OnceAtATime::default(),
            unsaved: Arc::default(),
        }
    }

    /// `loadJiraCredentials`
    pub async fn load(&self) -> Sites<JiraCredential> {
        self.store.load().await
    }

    async fn stored(&self, site: &str) -> Option<JiraCredential> {
        self.load().await.shift_remove(site)
    }

    /// `saveJiraCredential`
    pub(super) async fn save(&self, credential: JiraCredential) -> Result<(), BoardError> {
        self.store.save(credential).await
    }

    /// `freshJiraCredential`: the sign-in, renewed when it is about to run out, or always with `force`. `now` is
    /// the clock's time when it is not given.
    pub(super) async fn fresh(
        &self,
        credential: JiraCredential,
        force: bool,
        now: Option<i64>,
    ) -> Result<JiraCredential, BoardError> {
        if credential.method != JiraConnectMethod::Oauth
            || (!force && !self.needs_refresh(&credential, now))
        {
            return Ok(credential);
        }
        let (accounts, site) = (self.clone(), credential.site.clone());
        let renewal = async move { accounts.renew(credential, now).await };
        self.renewals.run(&site, renewal).await
    }

    fn now(&self, given: Option<i64>) -> i64 {
        given.unwrap_or_else(|| self.clock.now_ms())
    }

    fn needs_refresh(&self, credential: &JiraCredential, now: Option<i64>) -> bool {
        let expires_at = credential.expires_at.as_deref();
        expires_at
            .and_then(|expires_at| parse_date(expires_at, &self.clock.zone()))
            .is_none_or(|expires_at| expires_at - self.now(now) <= REFRESH_MARGIN_MS)
    }

    async fn renew(
        &self,
        credential: JiraCredential,
        now: Option<i64>,
    ) -> Result<JiraCredential, BoardError> {
        let site = credential.site.clone();
        let stored = self.stored(&site).await;
        let unsaved = lock(&self.unsaved).get(&site).cloned();
        let live = match unsaved {
            Some(unsaved)
                if holds_grant(stored.as_ref(), unsaved.stored_refresh_token.as_ref()) =>
            {
                Some(unsaved.renewed)
            }
            _ => stored.clone(),
        };
        let is_oauth = |credential: &JiraCredential| credential.method == JiraConnectMethod::Oauth;
        let live = live.filter(is_oauth);
        if let Some(live) = &live
            && live.refresh_token != credential.refresh_token
            && !self.needs_refresh(live, now)
        {
            return Ok(live.clone());
        }
        let current = live.unwrap_or(credential);
        let stored_refresh_token = match stored.filter(is_oauth) {
            Some(stored) => stored.refresh_token,
            None => current.refresh_token.clone(),
        };
        let tokens = refresh_tokens(&*self.http, current.refresh_token.as_ref(), || {
            self.now(now)
        })
        .await?;
        let renewed = JiraCredential {
            secret: tokens.access_token,
            refresh_token: Some(tokens.refresh_token),
            expires_at: Some(tokens.expires_at),
            saved_at: to_iso_string(self.now(now)).unwrap_or_default(),
            ..current
        };
        let latest = self.stored(&site).await;
        if latest.is_some() && !holds_grant(latest.as_ref(), stored_refresh_token.as_ref()) {
            // The user has signed in again meanwhile.
            lock(&self.unsaved).remove(&site);
            return Ok(renewed);
        }
        if let Err(error) = self.save(renewed.clone()).await {
            let unsaved = UnsavedRenewal {
                renewed,
                stored_refresh_token,
            };
            lock(&self.unsaved).insert(site, unsaved);
            return Err(error);
        }
        lock(&self.unsaved).remove(&site);
        Ok(renewed)
    }

    /// `keepJiraSignInsAlive`: renews every sign-in in the browser that is a week old. One that cannot be
    /// renewed is left as it is.
    pub(super) async fn keep_alive(&self, now: Option<i64>) -> Result<(), BoardError> {
        let mut unexpected = Ok(());
        for credential in self.load().await.into_values() {
            if credential.method != JiraConnectMethod::Oauth
                || !is_sign_in_renewal_due(&credential.saved_at, self.now(now))
            {
                continue;
            }
            match self.fresh(credential, true, now).await {
                Err(error) if !is_refresh_rejected(&error) && !is_refresh_unavailable(&error) => {
                    unexpected = unexpected.and(Err(error));
                }
                _ => {}
            }
        }
        unexpected
    }
}
