//! The sign-in in the browser: `oauth.ts`. Trello sends the browser to the app's website, which seals the
//! token for this computer and sends it on.

use std::sync::Arc;
use std::time::Duration;

use kangentic_i18n::t;
use kangentic_shared_types::Secret;

use super::api::{API_KEY, authorize_url};
use super::client::TrelloClient;
use crate::answer::{filled, parse_json};
use crate::error::BoardError;
use crate::js::{is_space, trim};
use crate::outside::Browser;
use crate::shared::loopback_sign_in::{
    CallbackQuery, LoopbackAnswer, LoopbackMessages, LoopbackPages, LoopbackPorts,
    LoopbackProvider, LoopbackSignInOptions,
};
use crate::shared::sealed_token::{
    SealedCallback, SealedSignInKeys, TRELLO_SEAL_INFO, read_sealed_callback,
};

const CALLBACK_PATH: &str = "/trello/callback";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

fn return_page_failed() -> String {
    t!("Kangentic's sign-in page failed.", context: "Trello connect error")
}

/// `describeTrelloSignInError`
pub(super) fn describe_error(code: String, description: Option<&str>) -> String {
    let description = trim(description.unwrap_or_default());
    if !description.is_empty() {
        return description.to_owned();
    }
    match code.as_str() {
        "access_denied" => t!("Trello sign-in was declined.", context: "Trello connect error"),
        "invalid_request" | "server_error" => return_page_failed(),
        _ => code,
    }
}

/// `sealedToken`
pub(super) fn token_in(plaintext: &Secret) -> Option<Secret> {
    let sealed = parse_json(&plaintext.0).ok()?;
    let token = filled(&sealed["token"]).filter(|token| !token.contains(is_space))?;
    Some(Secret(token.to_owned()))
}

fn read_callback(query: &CallbackQuery, keys: &SealedSignInKeys) -> LoopbackAnswer<Secret> {
    let token = match read_sealed_callback(query, keys, TRELLO_SEAL_INFO, "[trello/oauth]") {
        SealedCallback::Ignore => return LoopbackAnswer::Ignore,
        SealedCallback::Error { code, description } => {
            return LoopbackAnswer::Error(describe_error(code, description.as_deref()));
        }
        SealedCallback::Unopened => None,
        SealedCallback::Opened(plaintext) => token_in(&plaintext),
    };
    token.map_or_else(
        || LoopbackAnswer::Error(return_page_failed()),
        LoopbackAnswer::Done,
    )
}

/// What `signInWithTrello` waits for.
///
/// The original also answers for a build with no key. The key is a constant here and there.
pub(super) fn sign_in_options(
    trello: Arc<TrelloClient>,
    browser: Arc<dyn Browser>,
) -> Result<LoopbackSignInOptions<Secret, Secret>, BoardError> {
    let keys = Arc::new(SealedSignInKeys::create()?);
    let opening = keys.clone();
    Ok(LoopbackSignInOptions {
        provider: LoopbackProvider::Trello,
        path: CALLBACK_PATH,
        ports: LoopbackPorts::Ephemeral,
        build_authorize_url: Box::new(move |port| {
            authorize_url(API_KEY, Some(&keys.state_for(port)?))
        }),
        handle_callback: Box::new(move |query| read_callback(query, &opening)),
        finish: Box::new(move |token| {
            Box::pin(async move {
                match trello.validate(&Secret(API_KEY.to_owned()), &token).await {
                    Ok(()) => Ok(token),
                    Err(BoardError::Service(error)) => Err(BoardError::SignInFailed(error.message)),
                    Err(error) => Err(error),
                }
            })
        }),
        pages: LoopbackPages {
            done: t!(
                "You can close this tab and return to Kangentic.",
                context: "Trello sign-in browser page"
            ),
            failed: t!(
                "Trello sign-in did not finish. Return to Kangentic to try again.",
                context: "Trello sign-in browser page"
            ),
        },
        messages: LoopbackMessages {
            no_free_port: t!(
                "No local port was free for the Trello sign-in.",
                context: "Trello connect error"
            ),
            timed_out: t!("Trello sign-in timed out.", context: "Trello connect error"),
            browser_not_opened: t!(
                "Could not open the browser for Trello sign-in.",
                context: "Trello connect error"
            ),
        },
        browser,
        time_limit: SIGN_IN_TIMEOUT,
        log_prefix: "[trello/oauth]",
    })
}
