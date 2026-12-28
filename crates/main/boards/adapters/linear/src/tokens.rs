//! Trades codes and refresh tokens for tokens: `oauth-tokens.ts`.

use std::time::Duration;

use kangentic_shared_types::Secret;
use serde_json::Value;
use url::form_urlencoded;

use super::credential::LinearTokens;
use super::linear_error;
use crate::answer::{field_of, filled, text};
use crate::error::{BoardError, DefectKind};
use crate::js::to_iso_string;
use crate::outside::{Clock, Fetched, Http, HttpRequest, fetch};

const TOKEN_URL: &str = "https://api.linear.app/oauth/token";
const REVOKE_URL: &str = "https://api.linear.app/oauth/revoke";
/// Kangentic's own, registered with Linear. It is public.
pub(super) const CLIENT_ID: &str = "8168d3421eb40a88f70a27ecb44ba8fe";
const TOKEN_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// What Linear's documentation says, for an answer that does not.
const DOCUMENTED_ACCESS_TOKEN_LIFETIME_SECONDS: f64 = 24.0 * 60.0 * 60.0;

async fn post_form(
    http: &dyn Http,
    url: &str,
    form: &[(&str, &str)],
) -> Result<Fetched, BoardError> {
    let form = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();
    let request = HttpRequest::post(url, form)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json");
    fetch(http, request, TOKEN_REQUEST_TIMEOUT).await
}

fn read_tokens(answer: &Fetched, clock: &dyn Clock) -> Result<LinearTokens, BoardError> {
    let body = answer.json().unwrap_or(Value::Null);
    let tokens = body["access_token"]
        .as_str()
        .zip(body["refresh_token"].as_str());
    let Some((access_token, refresh_token)) = tokens.filter(|_| answer.is_ok()) else {
        let code = body["error"].as_str();
        let message = filled(&body["error_description"])
            .or(code.filter(|code| !code.is_empty()))
            .map_or_else(
                || format!("Linear token request failed ({})", answer.status),
                str::to_owned,
            );
        return Err(linear_error(message, answer.status, code, None));
    };
    let lifetime = body["expires_in"]
        .as_f64()
        .filter(|seconds| *seconds > 0.0)
        .unwrap_or(DOCUMENTED_ACCESS_TOKEN_LIFETIME_SECONDS);
    // The lifetime starts when the answer is here, not when it was asked for.
    let expires_at = to_iso_string((clock.now_ms() as f64 + lifetime * 1000.0) as i64);
    Ok(LinearTokens {
        access_token: Secret(access_token.to_owned()),
        refresh_token: Secret(refresh_token.to_owned()),
        expires_at: expires_at.ok_or_else(|| BoardError::Defect {
            kind: DefectKind::Range,
            message: "Invalid time value".to_owned(),
        })?,
    })
}

/// What a finished sign-in in the browser is traded with.
pub(super) struct AuthorizationCode<'call> {
    pub(super) code: &'call str,
    pub(super) code_verifier: &'call str,
    pub(super) redirect_uri: &'call str,
}

/// `exchangeAuthorizationCode`
pub(super) async fn exchange_authorization_code(
    http: &dyn Http,
    given: AuthorizationCode<'_>,
    clock: &dyn Clock,
) -> Result<LinearTokens, BoardError> {
    let form = [
        ("grant_type", "authorization_code"),
        ("code", given.code),
        ("redirect_uri", given.redirect_uri),
        ("client_id", CLIENT_ID),
        ("code_verifier", given.code_verifier),
    ];
    read_tokens(&post_form(http, TOKEN_URL, &form).await?, clock)
}

/// `refreshAccessToken`
pub(super) async fn refresh_access_token(
    http: &dyn Http,
    refresh_token: &Secret,
    clock: &dyn Clock,
) -> Result<LinearTokens, BoardError> {
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", &refresh_token.0),
        ("client_id", CLIENT_ID),
    ];
    read_tokens(&post_form(http, TOKEN_URL, &form).await?, clock)
}

/// `revokeToken`. A token Linear does not know is no failure.
pub(super) async fn revoke_token(http: &dyn Http, token: &Secret) -> Result<(), BoardError> {
    let answer = post_form(http, REVOKE_URL, &[("token", &token.0)]).await?;
    if answer.is_ok() || matches!(answer.status, 400 | 401) {
        return Ok(());
    }
    let message = format!("Linear token revoke failed ({})", answer.status);
    Err(linear_error(message, answer.status, None, None))
}

/// Who a sign-in belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinearViewer {
    pub(super) user_name: String,
    pub(super) organization_url_key: String,
}

impl LinearViewer {
    /// Reads what `LinearAccount::validate` answered, which can be nothing.
    pub(super) fn read(viewer: Option<&Value>) -> Result<Self, BoardError> {
        let display_name = field_of(viewer, "displayName")?.and_then(filled);
        let name = display_name.or(field_of(viewer, "name")?.and_then(Value::as_str));
        let url_key = field_of(field_of(viewer, "organization")?, "urlKey")?;
        Ok(Self {
            user_name: name.unwrap_or_default().to_owned(),
            organization_url_key: url_key.map(text).unwrap_or_default(),
        })
    }
}
