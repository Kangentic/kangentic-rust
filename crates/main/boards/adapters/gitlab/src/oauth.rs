//! The sign-in in the browser, which only gitlab.com has: `oauth.ts`.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::Browser;
use kangentic_boards_shared::shared::loopback_sign_in::{
    LOOPBACK_HOST, LoopbackAnswer, LoopbackMessages, LoopbackPages, LoopbackPorts,
    LoopbackProvider, LoopbackSignInOptions,
};
use kangentic_boards_shared::shared::pkce::{PkcePair, create_pkce_pair};
use kangentic_i18n::t;
use kangentic_shared_types::Secret;
use url::Url;

use super::accounts::{CLIENT_ID, GitLabAccounts, GitLabTokens, SCOPE, exchange_code};

const AUTHORIZE_URL: &str = "https://gitlab.com/oauth/authorize";
const REDIRECT_PATH: &str = "/callback";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// `buildGitLabAuthorizeUrl`
pub(super) fn authorize_url(
    redirect_uri: &str,
    challenge: &str,
    state: &str,
) -> Result<String, BoardError> {
    let query = [
        ("client_id", CLIENT_ID),
        ("redirect_uri", redirect_uri),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ];
    Url::parse_with_params(AUTHORIZE_URL, query)
        .map(String::from)
        .map_err(|_| BoardError::unexpected_shape("Invalid URL"))
}

/// What the browser brought, from the page's own query.
pub(super) fn read_callback<'query>(
    get: impl Fn(&str) -> Option<&'query str>,
    state: &str,
) -> LoopbackAnswer<Secret> {
    let filled = |name: &str| get(name).filter(|value| !value.is_empty());
    if get("state") != Some(state) {
        return LoopbackAnswer::Ignore;
    }
    if let Some(error) = filled("error") {
        return LoopbackAnswer::Error(filled("error_description").unwrap_or(error).to_owned());
    }
    filled("code").map_or(LoopbackAnswer::Ignore, |code| {
        LoopbackAnswer::Done(Secret(code.to_owned()))
    })
}

/// A text nobody can guess, so that only the page that was opened can answer.
fn random_state() -> Result<String, BoardError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| BoardError::Other(error.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// What `signInWithGitLab` waits for.
///
/// The original also answers for a build with no client id. The id is a constant here and there.
pub(super) fn sign_in_options(
    accounts: GitLabAccounts,
    browser: Arc<dyn Browser>,
) -> Result<LoopbackSignInOptions<Secret, GitLabTokens>, BoardError> {
    let PkcePair {
        verifier,
        challenge,
    } = create_pkce_pair()?;
    let state = random_state()?;
    let expected_state = state.clone();
    let redirect_uri = Arc::new(OnceLock::new());
    let used_redirect_uri = redirect_uri.clone();
    Ok(LoopbackSignInOptions {
        provider: LoopbackProvider::Gitlab,
        path: REDIRECT_PATH,
        ports: LoopbackPorts::Ephemeral,
        build_authorize_url: Box::new(move |port| {
            let redirect_uri = redirect_uri
                .get_or_init(|| format!("http://{LOOPBACK_HOST}:{port}{REDIRECT_PATH}"));
            authorize_url(redirect_uri, &challenge, &state)
        }),
        handle_callback: Box::new(move |query| {
            read_callback(|name| query.get(name), &expected_state)
        }),
        finish: Box::new(move |Secret(code)| {
            Box::pin(async move {
                let redirect_uri = used_redirect_uri.get().map_or("", String::as_str);
                exchange_code(&accounts, &code, &verifier, redirect_uri).await
            })
        }),
        pages: LoopbackPages {
            done: t!(
                "You can close this tab and return to Kangentic.",
                context: "GitLab sign-in browser page"
            ),
            failed: t!(
                "GitLab sign-in did not finish. Return to Kangentic to try again.",
                context: "GitLab sign-in browser page"
            ),
        },
        messages: LoopbackMessages {
            no_free_port: t!(
                "No local port was free for GitLab sign-in.",
                context: "GitLab connect error"
            ),
            timed_out: t!("GitLab sign-in timed out.", context: "GitLab connect error"),
            browser_not_opened: t!(
                "Could not open the browser for GitLab sign-in.",
                context: "GitLab connect error"
            ),
        },
        browser,
        time_limit: SIGN_IN_TIMEOUT,
        log_prefix: "[gitlab/oauth]",
    })
}
