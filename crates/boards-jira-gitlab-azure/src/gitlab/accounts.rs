//! The saved sign-ins, their renewal and what they may do: `credential-store.ts`, `oauth-tokens.ts`,
//! `fresh-credential.ts`, `credential-scopes.ts` and `gitlab-error.ts`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use indexmap::IndexSet;
use kangentic_boards_github_linear::error::{BoardError, DefectKind};
use kangentic_boards_github_linear::outside::{Clock, Http, HttpRequest, fetch};
use kangentic_boards_github_linear::shared::network_error::network_code;
use kangentic_boards_github_linear::shared::service_parts::ServiceParts;
use kangentic_boards_github_linear::shared::site_credential_store::SiteCredential;
use kangentic_shared_domain::js::is_space;
use kangentic_shared_types::Secret;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::form_urlencoded;

use super::client::GitLabClient;
use crate::answer::{filled, joined, shown, strings, text};
use crate::js::{lock, to_iso_string};
use crate::service::OnceAtATime;
use crate::site_accounts::{SiteAccount, SiteAccounts, host_name_of};
use crate::site_service::{REQUEST_TIMEOUT, SiteService};

const TOKEN_URL: &str = "https://gitlab.com/oauth/token";
/// Kangentic's own, registered with GitLab. It is public.
pub(super) const CLIENT_ID: &str = "1e2a6e0a14da5d8c8eaeff00263fa26fa8243ba1580d5653d38bd6ad83607e50";
/// Lets a token do everything the app does.
pub(super) const SCOPE: &str = "api";
/// `GITLAB_REFRESH_REDIRECT_URI`. GitLab takes any port of this computer.
const REFRESH_REDIRECT_URI: &str = "http://127.0.0.1/callback";
const DEFAULT_LIFETIME_SECONDS: f64 = 7200.0;
/// How long a failed read of the scopes is left alone.
const SCOPES_RETRY_AFTER_MS: i64 = 5 * 60_000;

/// GitLab, as every board on servers of the user's own is asked.
pub(super) static GITLAB: SiteService = SiteService {
    name: "GitLab",
    error: "GitLabHttpError",
    message_in,
    probe_path: "/api/v4/version",
    probe_statuses: &[200, 401],
    is_probe_answer: |status, page| {
        if status == 401 {
            page["message"]
                .as_str()
                .is_some_and(|message| message.contains("401"))
        } else {
            page["version"].is_string()
        }
    },
};

/// `gitLabMessageFrom`: what GitLab says is wrong, in any of its shapes.
pub(super) fn message_in(body: &Value) -> Option<String> {
    let said = |key: &str| filled(&body[key]).map(str::to_owned);
    if let Some(description) = said("error_description").or_else(|| said("message")) {
        return Some(description);
    }
    let lines: Vec<String> = match &body["message"] {
        Value::Array(lines) => lines.iter().filter_map(filled).map(str::to_owned).collect(),
        Value::Object(fields) => {
            let line = |(field, value): (&String, &Value)| match value {
                Value::Array(values) => format!("{field} {}", joined(values, ", ")),
                value => format!("{field} {}", shown(value)),
            };
            fields.iter().map(line).collect()
        }
        _ => Vec::new(),
    };
    if lines.is_empty() {
        said("error")
    } else {
        Some(lines.join("; "))
    }
}

/// How the user signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitLabMethod {
    /// With a token from GitLab's settings.
    Token,
    /// In the browser.
    Oauth,
}

/// `GitLabCredential`: a sign-in to one GitLab, in the same file and form as the Electron app's.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitLabCredential {
    /// The address of the server.
    pub site: String,
    /// How the user signed in.
    pub method: GitLabMethod,
    /// The token.
    pub secret: Secret,
    /// Buys the next token of a sign-in in the browser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<Secret>,
    /// When the token runs out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    /// Who this is.
    pub account: String,
    /// When it was saved.
    pub saved_at: String,
    /// What the token may do, once GitLab has said so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scopes: Option<Vec<String>>,
}

impl GitLabCredential {
    /// `isReadOnlyGitLabCredential`: whether GitLab said the token may not change anything.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        let scopes = self.scopes.as_ref();
        scopes.is_some_and(|scopes| !scopes.iter().any(|scope| scope == SCOPE))
    }
}

impl SiteCredential for GitLabCredential {
    fn site(&self) -> &str {
        &self.site
    }

    /// `isCredential`
    fn from_stored(stored: &Value) -> Option<Self> {
        let known = |key: &str| filled(&stored[key]).map(str::to_owned);
        Some(Self {
            site: known("site")?,
            method: GitLabMethod::deserialize(&stored["method"]).ok()?,
            secret: Secret(known("secret")?),
            refresh_token: known("refreshToken").map(Secret),
            expires_at: known("expiresAt"),
            account: text(&stored["account"]),
            saved_at: text(&stored["savedAt"]),
            scopes: strings(&stored["scopes"]),
        })
    }
}

impl SiteAccount for GitLabCredential {
    const SERVICE: &'static SiteService = &GITLAB;
    type Memory = ScopesMemory;

    fn renewal(&self) -> Option<(&Secret, &str)> {
        if self.method != GitLabMethod::Oauth {
            return None;
        }
        Some((self.refresh_token.as_ref()?, self.expires_at.as_deref()?))
    }

    fn saved_at(&self) -> &str {
        &self.saved_at
    }

    async fn renew(self, accounts: &GitLabAccounts, _now: i64) -> Result<Self, BoardError> {
        let refresh_token = self.refresh_token.as_ref().map_or("", |token| token.0.as_str());
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("redirect_uri", REFRESH_REDIRECT_URI),
            ("client_id", CLIENT_ID),
        ];
        let tokens = post_form(&*accounts.http, &*accounts.clock, &form).await;
        let tokens = tokens.map_err(|error| match GITLAB.refusal(&error) {
            Some(refusal) if matches!(refusal.status, 400 | 401) => {
                GITLAB.http_error(401, refusal.code.clone(), None)
            }
            _ => error,
        })?;
        Ok(Self {
            secret: tokens.access_token,
            refresh_token: Some(tokens.refresh_token),
            expires_at: Some(tokens.expires_at),
            scopes: tokens.scopes.or(self.scopes),
            saved_at: to_iso_string(accounts.clock.now_ms()).unwrap_or_default(),
            ..self
        })
    }

    fn is_expected_failure(error: &BoardError) -> bool {
        GITLAB.is_auth_refusal(error)
    }
}

/// `GitLabTokenSet`
#[derive(Debug, Clone, PartialEq)]
pub(super) struct GitLabTokens {
    pub(super) access_token: Secret,
    pub(super) refresh_token: Secret,
    pub(super) expires_at: String,
    pub(super) scopes: Option<Vec<String>>,
}

/// `postTokenForm`
async fn post_form(
    http: &dyn Http,
    clock: &dyn Clock,
    form: &[(&str, &str)],
) -> Result<GitLabTokens, BoardError> {
    let form = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();
    let request = HttpRequest::post(TOKEN_URL, form)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json");
    let answer = fetch(http, request, REQUEST_TIMEOUT).await?;
    let body = answer.json().unwrap_or_default();
    let known = |key: &str| body[key].as_str().map(str::to_owned);
    let (Some(access_token), Some(refresh_token), true) =
        (known("access_token"), known("refresh_token"), answer.is_ok())
    else {
        let said = known("error_description").or_else(|| known("error"));
        return Err(GITLAB.http_error(answer.status, said, None));
    };
    let lifetime = body["expires_in"].as_f64().filter(|seconds| *seconds > 0.0);
    let lifetime = lifetime.unwrap_or(DEFAULT_LIFETIME_SECONDS) * 1000.0;
    let expires_at = to_iso_string((clock.now_ms() as f64 + lifetime) as i64);
    let scopes = body["scope"].as_str().unwrap_or_default().split(is_space);
    let scopes: Vec<_> = scopes
        .filter(|scope| !scope.is_empty())
        .map(str::to_owned)
        .collect();
    Ok(GitLabTokens {
        access_token: Secret(access_token),
        refresh_token: Secret(refresh_token),
        expires_at: expires_at.ok_or_else(|| BoardError::Defect {
            kind: DefectKind::Range,
            message: "Invalid time value".to_owned(),
        })?,
        scopes: Some(scopes).filter(|scopes| !scopes.is_empty()),
    })
}

/// `exchangeGitLabAuthorizationCode`: trades what the browser brought for tokens.
pub(super) async fn exchange_code(
    accounts: &GitLabAccounts,
    code: &str,
    code_verifier: &str,
    redirect_uri: &str,
) -> Result<GitLabTokens, BoardError> {
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("client_id", CLIENT_ID),
        ("code_verifier", code_verifier),
    ];
    post_form(&*accounts.http, &*accounts.clock, &form).await
}

enum AskedScopes {
    /// GitLab answered. `None` when it cannot tell.
    Answered(Option<Vec<String>>),
    Failed {
        at: i64,
    },
}

/// What GitLab said about the tokens that were saved without their scopes.
#[derive(Clone, Default)]
pub struct ScopesMemory {
    asked: Arc<Mutex<HashMap<String, AskedScopes>>>,
    asking: OnceAtATime<GitLabCredential>,
}

/// Every GitLab the user is signed in to.
pub type GitLabAccounts = SiteAccounts<GitLabCredential>;

/// `isExpectedScopesFailure`
pub(super) fn is_expected_scopes_failure(error: &BoardError) -> bool {
    GITLAB.refusal(error).is_some() || error.is_refusal() || network_code(error).is_some()
}

impl GitLabAccounts {
    /// The sign-ins saved on this computer.
    #[must_use]
    pub fn new(parts: &ServiceParts) -> Self {
        let file = parts.secret_file(
            "gitlab-credentials.json",
            "gitlab_credential",
            "[gitlab/credential-store]",
            "credentials",
        );
        Self::over(parts, file)
    }

    /// `connectedGitLabHosts`: the names of the servers, as far as they are known without reading the file.
    #[must_use]
    pub fn connected_hosts(&self) -> IndexSet<String> {
        let sites = self.connected_sites();
        sites.iter().filter_map(|site| host_name_of(site)).collect()
    }

    /// `withKnownScopes`: the sign-in with what it may do. GitLab is asked once for a sign-in that was saved
    /// without it, and again after a while when it did not answer.
    ///
    /// # Errors
    ///
    /// When the answer makes no sense, or the scopes cannot be saved.
    pub async fn with_known_scopes(
        &self,
        credential: GitLabCredential,
    ) -> Result<GitLabCredential, BoardError> {
        let key = format!("{}\0{}", credential.site, credential.secret.0);
        if let Some(known) = self.known_scopes(&credential, &key) {
            return Ok(known);
        }
        let (accounts, asked) = (self.clone(), key.clone());
        let asking = async move {
            // Another one can have ended since the look above.
            match accounts.known_scopes(&credential, &asked) {
                Some(known) => Ok(known),
                None => accounts.ask_scopes(credential, asked).await,
            }
        };
        self.memory.asking.run(&key, asking).await
    }

    /// The sign-in as it is known now. `None` when GitLab has to be asked.
    fn known_scopes(&self, credential: &GitLabCredential, key: &str) -> Option<GitLabCredential> {
        if credential.scopes.is_some() {
            return Some(credential.clone());
        }
        match lock(&self.memory.asked).get(key)? {
            AskedScopes::Answered(scopes) => Some(GitLabCredential {
                scopes: scopes.clone(),
                ..credential.clone()
            }),
            AskedScopes::Failed { at } => {
                let is_recent = self.clock.now_ms() - at < SCOPES_RETRY_AFTER_MS;
                is_recent.then(|| credential.clone())
            }
        }
    }

    async fn ask_scopes(
        &self,
        credential: GitLabCredential,
        key: String,
    ) -> Result<GitLabCredential, BoardError> {
        let client = GitLabClient::new(self, &credential);
        let scopes = match client.token_scopes(credential.method).await {
            Ok(scopes) => scopes,
            Err(error) if is_expected_scopes_failure(&error) => {
                tracing::warn!(error = error.name(), "[gitlab/scopes] token scopes unavailable");
                let at = self.clock.now_ms();
                lock(&self.memory.asked).insert(key, AskedScopes::Failed { at });
                return Ok(credential);
            }
            Err(error) => return Err(error),
        };
        lock(&self.memory.asked).insert(key, AskedScopes::Answered(scopes.clone()));
        if scopes.is_none() {
            return Ok(credential);
        }
        // The user can have signed in again meanwhile, or the token was renewed.
        let stored = self.load().await.shift_remove(&credential.site);
        if let Some(stored) = stored.filter(|stored| stored.secret == credential.secret) {
            let scopes = scopes.clone();
            self.save(GitLabCredential { scopes, ..stored }).await?;
        }
        Ok(GitLabCredential { scopes, ..credential })
    }
}
