//! The sign-in in the browser: `oauth.ts`. Atlassian sends the browser to the app's website, which seals the
//! tokens for this computer and sends them on.

use std::sync::Arc;
use std::time::Duration;

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report;
use kangentic_boards_shared::error::{BoardError, NetworkFailure};
use kangentic_boards_shared::outside::{Browser, Http, HttpRequest, fetch};
use kangentic_boards_shared::shared::loopback_sign_in::{
    LoopbackAnswer, LoopbackMessages, LoopbackPages, LoopbackPorts, LoopbackProvider,
    LoopbackSignInOptions,
};
use kangentic_boards_shared::shared::sealed_token::{
    JIRA_SEAL_INFO, SealedCallback, SealedSignInKeys, read_sealed_callback,
};
use kangentic_i18n::{t, text};
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{JiraConnectMethod, JiraDeployment};
use url::Url;

use super::accounts::{JiraAccounts, JiraCredential, JiraTokens, parse_token_answer};
use super::client::{JiraClient, as_http_error, fetch_cloud_id, http_error};
use crate::answer::{field, filled, items};
use crate::js::to_iso_string;
use crate::service::{host_of, server_label};

const AUTHORIZE_URL: &str = "https://auth.atlassian.com/authorize";
const REDIRECT_URI: &str = "https://kangentic.com/oauth/jira/callback";
const CALLBACK_PATH: &str = "/jira/callback";
const ACCESSIBLE_RESOURCES_URL: &str = "https://api.atlassian.com/oauth/token/accessible-resources";
/// Kangentic's own, registered with Atlassian. It is public.
const CLIENT_ID: &str = "6by0AlZqoY87FxgNsUxKzOXHleygaerR";
const SCOPES: &str = "read:jira-work read:jira-user offline_access read:board-scope:jira-software read:board-scope.admin:jira-software read:issue-details:jira read:project:jira";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// `isNetworkFailure` of the error reports, which knows an error by its name, its code and its cause.
fn is_network_failure(error: &BoardError) -> bool {
    let cause = match error {
        BoardError::Network(NetworkFailure::Failed { code }) => Some(CaughtError {
            name: Some("Error".to_owned()),
            code: code.clone().map(ErrorCode::Text),
            ..CaughtError::default()
        }),
        _ => None,
    };
    let caught = |error: CaughtError, cause: Option<Caught>| {
        let facts = Facts {
            error,
            ..Facts::default()
        };
        Caught::new(facts, cause)
    };
    let cause = cause.map(|cause| caught(cause, None));
    handled_report::is_network_failure(&caught(error.caught(), cause))
}

fn atlassian_unavailable() -> String {
    t!("Atlassian didn't answer the sign-in.", context: "Jira connect error")
}

fn service_failed() -> String {
    t!("Kangentic's sign-in service failed.", context: "Jira connect error")
}

/// `buildJiraAuthorizeUrl`
pub(super) fn authorize_url(state: &str) -> Result<String, BoardError> {
    let query = [
        ("audience", "api.atlassian.com"),
        ("client_id", CLIENT_ID),
        ("scope", SCOPES),
        ("redirect_uri", REDIRECT_URI),
        ("state", state),
        ("response_type", "code"),
        ("prompt", "consent"),
    ];
    let url = Url::parse_with_params(AUTHORIZE_URL, query);
    url.map(String::from)
        .map_err(|_| BoardError::unexpected_shape("Invalid URL"))
}

/// `describeSignInError`
pub(super) fn describe_error(code: String, description: Option<&str>) -> String {
    let description = trim(description.unwrap_or_default());
    if !description.is_empty() {
        return description.to_owned();
    }
    match code.as_str() {
        "access_denied" => t!("Atlassian sign-in was declined.", context: "Jira connect error"),
        "temporarily_unavailable" => atlassian_unavailable(),
        "server_error" => service_failed(),
        _ => code,
    }
}

/// What the app makes of the browser's answer.
pub(super) fn answer_of(callback: SealedCallback, now: i64) -> LoopbackAnswer<JiraTokens> {
    match callback {
        SealedCallback::Ignore => LoopbackAnswer::Ignore,
        SealedCallback::Error { code, description } => {
            LoopbackAnswer::Error(describe_error(code, description.as_deref()))
        }
        SealedCallback::Unopened => LoopbackAnswer::Error(service_failed()),
        SealedCallback::Opened(plaintext) => match parse_token_answer(&plaintext.0, now) {
            Ok(Some(tokens)) => LoopbackAnswer::Done(tokens),
            Ok(None) => LoopbackAnswer::Error(t!(
                "Atlassian's answer had no refresh token.",
                context: "Jira connect error"
            )),
            // A bug of the original, kept: it throws here, and the sign-in waits until its time is up.
            Err(_) => LoopbackAnswer::Ignore,
        },
    }
}

/// `resolveCloudId`: Atlassian's id for the site, if the sign-in can open it.
pub(super) async fn resolve_cloud_id(
    http: &dyn Http,
    site: &str,
    tokens: &JiraTokens,
) -> Result<Option<String>, BoardError> {
    let request = HttpRequest::get(ACCESSIBLE_RESOURCES_URL)
        .header("Authorization", format!("Bearer {}", tokens.access_token.0))
        .header("accept", "application/json");
    let answer = fetch(http, request, REQUEST_TIMEOUT).await?;
    if !answer.is_ok() {
        let message = "accessible-resources refused the sign-in".to_owned();
        return Err(http_error(message, answer.status).into());
    }
    let answer = answer.json()?;
    let resources = items(&answer).iter();
    let resources: Vec<_> = resources
        .filter_map(|resource| Some((resource["id"].as_str()?, resource["url"].as_str()?)))
        .collect();
    let tenant = fetch_cloud_id(http, site).await.unwrap_or_default();
    if let Some(tenant) = tenant.filter(|tenant| resources.iter().any(|(id, _)| id == tenant)) {
        return Ok(Some(tenant));
    }
    let host = |url: &str| Url::parse(url).ok().map(|url| host_of(&url));
    let site = host(site);
    let mut on_site = resources
        .iter()
        .filter(|(_, url)| site.is_some() && host(url) == site);
    Ok(on_site.next().map(|(id, _)| (*id).to_owned()))
}

fn cannot_open(site: &str) -> BoardError {
    BoardError::SignInFailed(text!("This sign-in can't open {site}.", site = site).show())
}

/// `checkSignIn`
async fn check_sign_in(
    accounts: &JiraAccounts,
    site: &str,
    tokens: JiraTokens,
) -> Result<JiraCredential, BoardError> {
    let label = server_label(site);
    let cloud_id = resolve_cloud_id(&*accounts.http, site, &tokens).await?;
    let credential = JiraCredential {
        site: site.to_owned(),
        deployment: JiraDeployment::Cloud,
        method: JiraConnectMethod::Oauth,
        email: None,
        username: None,
        secret: tokens.access_token,
        refresh_token: Some(tokens.refresh_token),
        expires_at: Some(tokens.expires_at),
        cloud_id: Some(
            cloud_id
                .filter(|id| !id.is_empty())
                .ok_or_else(|| cannot_open(label))?,
        ),
        via_gateway: Some(true),
        account: String::new(),
        saved_at: to_iso_string(accounts.clock.now_ms()).unwrap_or_default(),
    };
    let client = JiraClient::for_new_sign_in(accounts.clone(), credential.clone());
    let myself = client.myself().await?;
    let account = filled(field(&myself, "emailAddress")?)
        .or_else(|| filled(&myself["displayName"]))
        .or_else(|| filled(&myself["name"]));
    Ok(JiraCredential {
        account: account.unwrap_or(label).to_owned(),
        ..credential
    })
}

/// `finish`: checks a sign-in, and puts what went wrong in words for the user.
pub(super) async fn finish(
    accounts: &JiraAccounts,
    site: &str,
    tokens: JiraTokens,
) -> Result<JiraCredential, BoardError> {
    let checked = check_sign_in(accounts, site, tokens).await;
    checked.map_err(
        |error| match as_http_error(&error).map(|error| error.status) {
            Some(401 | 403) => cannot_open(server_label(site)),
            Some(429 | 500..) => BoardError::SignInFailed(atlassian_unavailable()),
            None if is_network_failure(&error) => BoardError::SignInFailed(atlassian_unavailable()),
            _ => error,
        },
    )
}

/// What `signInWithAtlassian` waits for.
///
/// The original also answers for a build with no client id. The id is a constant here and there.
pub(super) fn sign_in_options(
    accounts: JiraAccounts,
    site: String,
    browser: Arc<dyn Browser>,
) -> Result<LoopbackSignInOptions<JiraTokens, JiraCredential>, BoardError> {
    const LOG_PREFIX: &str = "[jira/oauth]";
    let keys = Arc::new(SealedSignInKeys::create()?);
    let (opening, clock) = (keys.clone(), accounts.clock.clone());
    Ok(LoopbackSignInOptions {
        provider: LoopbackProvider::Jira,
        path: CALLBACK_PATH,
        ports: LoopbackPorts::Ephemeral,
        build_authorize_url: Box::new(move |port| authorize_url(&keys.state_for(port)?)),
        handle_callback: Box::new(move |query| {
            let callback = read_sealed_callback(query, &opening, JIRA_SEAL_INFO, LOG_PREFIX);
            answer_of(callback, clock.now_ms())
        }),
        finish: Box::new(move |tokens| {
            Box::pin(async move { finish(&accounts, &site, tokens).await })
        }),
        pages: LoopbackPages {
            done: t!(
                "You can close this tab and return to Kangentic.",
                context: "Jira sign-in browser page"
            ),
            failed: t!(
                "Atlassian sign-in did not finish. Return to Kangentic to try again.",
                context: "Jira sign-in browser page"
            ),
        },
        messages: LoopbackMessages {
            no_free_port: t!(
                "No local port was free for the Atlassian sign-in.",
                context: "Jira connect error"
            ),
            timed_out: t!("Atlassian sign-in timed out.", context: "Jira connect error"),
            browser_not_opened: t!(
                "Could not open the browser for Atlassian sign-in.",
                context: "Jira connect error"
            ),
        },
        browser,
        time_limit: SIGN_IN_TIMEOUT,
        log_prefix: LOG_PREFIX,
    })
}
