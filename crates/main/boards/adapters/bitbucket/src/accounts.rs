//! The saved sign-ins and their renewal: `credential-store.ts`, `oauth-tokens.ts`, `fresh-credential.ts`,
//! `instance.ts` and `bitbucket-error.ts`.

use indexmap::IndexMap;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::{Http, HttpRequest, fetch};
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use kangentic_boards_shared::shared::site_credential_store::SiteCredential;
use kangentic_shared_types::Secret;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::answer::{filled, items, joined, parse_json, shown, text};
use crate::js::{invalid_time, to_iso_string};
use crate::site_accounts::{SiteAccount, SiteAccounts, host_name_of};
use crate::site_service::{REQUEST_TIMEOUT, SiteService};

/// The app's website, which has the client secret.
const REFRESH_URL: &str = "https://kangentic.com/oauth/bitbucket/refresh";
const DEFAULT_LIFETIME_SECONDS: f64 = 3600.0;

/// Bitbucket, as every board on servers of the user's own is asked.
pub(super) static BITBUCKET: SiteService = SiteService {
    name: "Bitbucket",
    error: "BitbucketHttpError",
    message_in,
    probe_path: "/rest/api/1.0/application-properties",
    probe_statuses: &[200],
    is_probe_answer: |_, page| {
        let name = page["displayName"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase();
        page["version"].is_string() && (name.contains("bitbucket") || name.contains("stash"))
    },
};

/// `bitbucketMessageFrom`: what Bitbucket says is wrong, in any of its shapes.
pub(super) fn message_in(body: &Value) -> Option<String> {
    let said = |value: &Value| filled(value).map(str::to_owned);
    if let Some(description) = said(&body["error_description"]) {
        return Some(description);
    }
    // bitbucket.org
    let error = &body["error"];
    let mut parts: Vec<_> = [said(&error["message"]), said(&error["detail"])]
        .into_iter()
        .flatten()
        .collect();
    let line = |field: &str, value: &Value| match value {
        Value::Array(values) => format!("{field}: {}", joined(values, ", ")),
        value => format!("{field}: {}", shown(value)),
    };
    match &error["fields"] {
        Value::Object(fields) => {
            parts.extend(fields.iter().map(|(field, value)| line(field, value)))
        }
        Value::Array(values) => {
            let lines = values.iter().enumerate();
            parts.extend(lines.map(|(index, value)| line(&index.to_string(), value)));
        }
        _ => {}
    }
    if !parts.is_empty() {
        return Some(parts.join(" "));
    }
    // A server of the user's own.
    let lines: Vec<_> = items(&body["errors"])
        .iter()
        .filter_map(|error| filled(&error["message"]))
        .collect();
    if !lines.is_empty() {
        return Some(lines.join("; "));
    }
    said(&body["message"]).or_else(|| said(error))
}

/// How the user signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BitbucketMethod {
    /// With an email address and a token, at bitbucket.org.
    ApiToken,
    /// With a token of the user's own server.
    HttpToken,
    /// In the browser.
    Oauth,
}

/// `BitbucketCredential`: a sign-in to one Bitbucket, in the same file and form as the Electron app's.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BitbucketCredential {
    /// The address of the server.
    pub site: String,
    /// How the user signed in.
    pub method: BitbucketMethod,
    /// The token.
    pub secret: Secret,
    /// The address that goes with the token of bitbucket.org.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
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
}

impl SiteCredential for BitbucketCredential {
    fn site(&self) -> &str {
        &self.site
    }

    /// `isCredential`
    fn from_stored(stored: &Value) -> Option<Self> {
        let known = |key: &str| filled(&stored[key]).map(str::to_owned);
        let (method, email) = (
            BitbucketMethod::deserialize(&stored["method"]).ok()?,
            known("email"),
        );
        if method == BitbucketMethod::ApiToken && email.is_none() {
            return None;
        }
        Some(Self {
            site: known("site")?,
            method,
            secret: Secret(known("secret")?),
            email,
            refresh_token: known("refreshToken").map(Secret),
            expires_at: known("expiresAt"),
            account: text(&stored["account"]),
            saved_at: text(&stored["savedAt"]),
        })
    }
}

impl SiteAccount for BitbucketCredential {
    const SERVICE: &'static SiteService = &BITBUCKET;
    type Memory = ();

    fn renewal(&self) -> Option<(&Secret, &str)> {
        if self.method != BitbucketMethod::Oauth {
            return None;
        }
        Some((self.refresh_token.as_ref()?, self.expires_at.as_deref()?))
    }

    fn saved_at(&self) -> &str {
        &self.saved_at
    }

    async fn renew(self, accounts: &BitbucketAccounts, now: i64) -> Result<Self, BoardError> {
        let refresh_token = self
            .refresh_token
            .as_ref()
            .map_or("", |token| token.0.as_str());
        let tokens = refresh_tokens(&*accounts.http, refresh_token, now).await?;
        Ok(Self {
            secret: tokens.access_token,
            refresh_token: Some(tokens.refresh_token),
            expires_at: Some(tokens.expires_at),
            saved_at: to_iso_string(now).unwrap_or_default(),
            ..self
        })
    }

    fn is_expected_failure(error: &BoardError) -> bool {
        BITBUCKET.refusal(error).is_some()
    }
}

/// `BitbucketTokenSet`
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BitbucketTokens {
    pub(super) access_token: Secret,
    pub(super) refresh_token: Secret,
    pub(super) expires_at: String,
}

/// `parseBitbucketTokenAnswer`: `None` for an answer without tokens. As in the original, a lifetime past the
/// last date there is fails with an error of its own.
pub(super) fn parse_token_answer(
    answer: &str,
    now: i64,
) -> Result<Option<BitbucketTokens>, BoardError> {
    let answer = parse_json(answer).unwrap_or_default();
    let token = |key: &str| filled(&answer[key]).map(|token| Secret(token.to_owned()));
    let (Some(access_token), Some(refresh_token)) = (token("access_token"), token("refresh_token"))
    else {
        return Ok(None);
    };
    let lifetime = answer["expires_in"]
        .as_f64()
        .filter(|seconds| *seconds > 0.0);
    let lifetime = lifetime.unwrap_or(DEFAULT_LIFETIME_SECONDS) * 1000.0;
    Ok(Some(BitbucketTokens {
        access_token,
        refresh_token,
        expires_at: to_iso_string((now as f64 + lifetime) as i64).ok_or_else(invalid_time)?,
    }))
}

/// `refreshBitbucketTokens`
async fn refresh_tokens(
    http: &dyn Http,
    refresh_token: &str,
    now: i64,
) -> Result<BitbucketTokens, BoardError> {
    let body = json!({ "refresh_token": refresh_token }).to_string();
    let request = HttpRequest::post(REFRESH_URL, body)
        .header("content-type", "application/json")
        .header("accept", "application/json");
    let answer = fetch(http, request, REQUEST_TIMEOUT).await?;
    let body = answer.text()?;
    if answer.is_ok() {
        let tokens = parse_token_answer(&body, now)?;
        return tokens.ok_or_else(|| BITBUCKET.http_error(502, None, None));
    }
    let said = parse_json(&body).ok().and_then(|body| message_in(&body));
    // Any other refusal means that the sign-in is over.
    let status = match answer.status {
        status @ (408 | 429 | 500..) => status,
        _ => 401,
    };
    Err(BITBUCKET.http_error(status, said, None))
}

/// Every Bitbucket the user is signed in to.
pub type BitbucketAccounts = SiteAccounts<BitbucketCredential>;

/// The sign-ins saved on this computer.
#[must_use]
pub fn bitbucket_accounts(parts: &ServiceParts) -> BitbucketAccounts {
    let file = parts.secret_file(
        "bitbucket-credentials.json",
        "bitbucket_credential",
        "[bitbucket/credential-store]",
        "credentials",
    );
    BitbucketAccounts::over(parts, file)
}

/// `connectedBitbucketSites`: the address of the server for each name of one, as far as they are known
/// without reading the file. The first of two with one name.
#[must_use]
pub fn connected_by_host(accounts: &BitbucketAccounts) -> IndexMap<String, String> {
    let mut by_host = IndexMap::new();
    for site in accounts.connected_sites() {
        if let Some(host) = host_name_of(&site).filter(|host| !host.is_empty()) {
            by_host.entry(host).or_insert(site);
        }
    }
    by_host
}
