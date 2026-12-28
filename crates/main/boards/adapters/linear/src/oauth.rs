//! The sign-in in the browser: `oauth.ts`.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use kangentic_i18n::t;
use kangentic_shared_types::Secret;
use url::Url;

use super::client::LinearAccount;
use super::credential::LinearTokens;
use super::tokens::{AuthorizationCode, CLIENT_ID, exchange_authorization_code};
use crate::error::BoardError;
use crate::js::encode_base64_url;
use crate::outside::{Browser, random_bytes};
use crate::shared::loopback_sign_in::{
    CallbackQuery, LOOPBACK_HOST, LoopbackAnswer, LoopbackMessages, LoopbackPages, LoopbackPorts,
    LoopbackProvider, LoopbackSignInOptions,
};
use crate::shared::pkce::{PkcePair, create_pkce_pair};

const AUTHORIZE_URL: &str = "https://linear.app/oauth/authorize";
/// Linear only comes back to an address it knows beforehand.
const REDIRECT_PORTS: &[u16] = &[37421, 37422, 37423];
const REDIRECT_PATH: &str = "/callback";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

fn redirect_uri_for(port: u16) -> String {
    format!("http://{LOOPBACK_HOST}:{port}{REDIRECT_PATH}")
}

/// `buildAuthorizeUrl`
pub(super) fn build_authorize_url(
    redirect_uri: &str,
    challenge: &str,
    state: &str,
) -> Result<String, BoardError> {
    let parameters = [
        ("client_id", CLIENT_ID),
        ("redirect_uri", redirect_uri),
        ("response_type", "code"),
        ("scope", "read"),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("prompt", "consent"),
    ];
    Url::parse_with_params(AUTHORIZE_URL, parameters)
        .map(String::from)
        .map_err(|error| BoardError::Other(error.to_string()))
}

fn read_callback(query: &CallbackQuery, state: &str) -> LoopbackAnswer<Secret> {
    let filled = |name: &str| query.get(name).filter(|value| !value.is_empty());
    if query.get("state") != Some(state) {
        return LoopbackAnswer::Ignore;
    }
    if let Some(error) = filled("error") {
        return LoopbackAnswer::Error(filled("error_description").unwrap_or(error).to_owned());
    }
    filled("code").map_or(LoopbackAnswer::Ignore, |code| {
        LoopbackAnswer::Done(Secret(code.to_owned()))
    })
}

/// What `signInWithBrowser` waits for.
///
/// The original also answers for a build with no client id. The id is a constant here and there.
pub(super) fn sign_in_options(
    account: LinearAccount,
    browser: Arc<dyn Browser>,
) -> Result<LoopbackSignInOptions<Secret, LinearTokens>, BoardError> {
    let PkcePair {
        verifier,
        challenge,
    } = create_pkce_pair()?;
    let state = encode_base64_url(&random_bytes::<16>()?);
    let expected_state = state.clone();
    let redirect_uri = Arc::new(OnceLock::new());
    let used_redirect_uri = redirect_uri.clone();
    Ok(LoopbackSignInOptions {
        provider: LoopbackProvider::Linear,
        path: REDIRECT_PATH,
        ports: LoopbackPorts::FirstFree(REDIRECT_PORTS),
        build_authorize_url: Box::new(move |port| {
            let redirect_uri = redirect_uri.get_or_init(|| redirect_uri_for(port));
            build_authorize_url(redirect_uri, &challenge, &state)
        }),
        handle_callback: Box::new(move |query| read_callback(query, &expected_state)),
        finish: Box::new(move |Secret(code)| {
            Box::pin(async move {
                let given = AuthorizationCode {
                    code: &code,
                    code_verifier: &verifier,
                    redirect_uri: used_redirect_uri.get().map_or("", String::as_str),
                };
                exchange_authorization_code(&*account.http, given, &*account.clock).await
            })
        }),
        pages: LoopbackPages {
            done: t!(
                "You can close this tab and return to Kangentic.",
                context: "Linear sign-in browser page"
            ),
            failed: t!(
                "Linear sign-in did not finish. Return to Kangentic to try again.",
                context: "Linear sign-in browser page"
            ),
        },
        messages: LoopbackMessages {
            no_free_port: t!(
                "Another program is using the Linear sign-in ports.",
                context: "Linear connect error"
            ),
            timed_out: t!("Linear sign-in timed out.", context: "Linear connect error"),
            browser_not_opened: t!(
                "Could not open the browser for Linear sign-in.",
                context: "Linear connect error"
            ),
        },
        browser,
        time_limit: SIGN_IN_TIMEOUT,
        log_prefix: "[linear/oauth]",
    })
}
