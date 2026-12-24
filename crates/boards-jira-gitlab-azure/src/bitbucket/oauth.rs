//! The sign-in in the browser, which only bitbucket.org has: `oauth.ts`. Bitbucket sends the browser to the
//! app's website, which seals the tokens for this computer and sends them on.

use std::sync::Arc;
use std::time::Duration;

use kangentic_boards_github_linear::error::BoardError;
use kangentic_boards_github_linear::outside::{Browser, Clock};
use kangentic_boards_github_linear::shared::loopback_sign_in::{
    LoopbackAnswer, LoopbackMessages, LoopbackPages, LoopbackPorts, LoopbackProvider, LoopbackSignInOptions,
};
use kangentic_boards_github_linear::shared::sealed_token::{
    BITBUCKET_SEAL_INFO, SealedCallback, SealedSignInKeys, read_sealed_callback,
};
use kangentic_i18n::t;
use kangentic_shared_domain::js::trim;
use url::Url;

use super::accounts::{BitbucketTokens, parse_token_answer};

const AUTHORIZE_URL: &str = "https://bitbucket.org/site/oauth2/authorize";
/// Kangentic's own, registered with Bitbucket. It is public.
const CLIENT_ID: &str = "SGZiw0JOqxDeLaJALpAkX7HIbCkUdvF0";
const CALLBACK_PATH: &str = "/bitbucket/callback";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

fn service_failed() -> String {
    t!("Kangentic's sign-in service failed.", context: "Bitbucket connect error")
}

/// `buildBitbucketAuthorizeUrl`
pub(super) fn authorize_url(state: &str) -> Result<String, BoardError> {
    let query = [
        ("client_id", CLIENT_ID),
        ("response_type", "code"),
        ("state", state),
    ];
    Url::parse_with_params(AUTHORIZE_URL, query)
        .map(String::from)
        .map_err(|_| BoardError::unexpected_shape("Invalid URL"))
}

/// `describeBitbucketSignInError`
pub(super) fn describe_error(code: String, description: Option<&str>) -> String {
    let description = trim(description.unwrap_or_default());
    if !description.is_empty() {
        return description.to_owned();
    }
    match code.as_str() {
        "access_denied" => t!("Bitbucket sign-in was declined.", context: "Bitbucket connect error"),
        "server_error" => service_failed(),
        _ => code,
    }
}

/// What the app makes of the browser's answer.
pub(super) fn answer_of(callback: SealedCallback, now: i64) -> LoopbackAnswer<BitbucketTokens> {
    match callback {
        SealedCallback::Ignore => LoopbackAnswer::Ignore,
        SealedCallback::Error { code, description } => {
            LoopbackAnswer::Error(describe_error(code, description.as_deref()))
        }
        SealedCallback::Unopened => LoopbackAnswer::Error(service_failed()),
        SealedCallback::Opened(plaintext) => match parse_token_answer(&plaintext.0, now) {
            Ok(Some(tokens)) => LoopbackAnswer::Done(tokens),
            Ok(None) => LoopbackAnswer::Error(t!(
                "Bitbucket's answer had no refresh token.",
                context: "Bitbucket connect error"
            )),
            // A bug of the original, kept: it throws here, and the sign-in waits until its time is up.
            Err(_) => LoopbackAnswer::Ignore,
        },
    }
}

/// What `signInWithBitbucket` waits for.
///
/// The original also answers for a build with no client id. The id is a constant here and there.
pub(super) fn sign_in_options(
    clock: Arc<dyn Clock>,
    browser: Arc<dyn Browser>,
) -> Result<LoopbackSignInOptions<BitbucketTokens, BitbucketTokens>, BoardError> {
    const LOG_PREFIX: &str = "[bitbucket/oauth]";
    let keys = Arc::new(SealedSignInKeys::create()?);
    let opening = keys.clone();
    Ok(LoopbackSignInOptions {
        provider: LoopbackProvider::Bitbucket,
        path: CALLBACK_PATH,
        ports: LoopbackPorts::Ephemeral,
        build_authorize_url: Box::new(move |port| authorize_url(&keys.state_for(port)?)),
        handle_callback: Box::new(move |query| {
            let callback = read_sealed_callback(query, &opening, BITBUCKET_SEAL_INFO, LOG_PREFIX);
            answer_of(callback, clock.now_ms())
        }),
        finish: Box::new(|tokens| Box::pin(async move { Ok(tokens) })),
        pages: LoopbackPages {
            done: t!(
                "You can close this tab and return to Kangentic.",
                context: "Bitbucket sign-in browser page"
            ),
            failed: t!(
                "Bitbucket sign-in did not finish. Return to Kangentic to try again.",
                context: "Bitbucket sign-in browser page"
            ),
        },
        messages: LoopbackMessages {
            no_free_port: t!(
                "No local port was free for the Bitbucket sign-in.",
                context: "Bitbucket connect error"
            ),
            timed_out: t!("Bitbucket sign-in timed out.", context: "Bitbucket connect error"),
            browser_not_opened: t!(
                "Could not open the browser for Bitbucket sign-in.",
                context: "Bitbucket connect error"
            ),
        },
        browser,
        time_limit: SIGN_IN_TIMEOUT,
        log_prefix: LOG_PREFIX,
    })
}
