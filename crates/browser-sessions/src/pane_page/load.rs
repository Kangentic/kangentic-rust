//! One load of a page, from the request to its end, with the words Electron's `loadURL` fails with.

use std::pin::pin;
use std::time::Duration;

use kangentic_browser_driver::CommandError;
use kangentic_browser_pane::{NavigationError, PaneError};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{sleep, timeout};

/// How long the browser's own name for a failure waits for the event that belongs to it. A server that wants
/// a password ends the first page too, and only the event tells the two apart.
const FAILURE_EVENT_WAIT: Duration = Duration::from_secs(1);
/// How long a load that was given up waits for the one that took its place. Electron names the new address
/// then. With no other, as for a download or an empty answer (204), it only says that the load failed.
const NEWER_LOAD_WAIT: Duration = Duration::from_millis(250);
const GIVEN_UP: &str = "ERR_ABORTED";
/// Electron cuts the address in its message here.
const MAX_MESSAGE_URL: usize = 2048;

/// What a load hears of the page. Redirects are left out, and so is the end of a navigation that lost to a
/// newer one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LoadStep {
    Started { url: String },
    Finished { error: Option<NavigationError> },
}

/// What the browser said to the request itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Asked {
    /// A new document is on its way.
    Loading,
    /// Only the part after `#` changed.
    SameDocument,
    /// `net::ERR_CONNECTION_REFUSED` and the like.
    Failed(String),
}

impl Asked {
    /// Reads the answer to `Page.navigate`.
    pub(super) fn read(answer: &Value) -> Self {
        let text = |name| {
            answer
                .get(name)
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
        };
        match (text("errorText"), text("loaderId")) {
            (Some(error), _) => Self::Failed(error.to_owned()),
            (None, Some(_)) => Self::Loading,
            (None, None) => Self::SameDocument,
        }
    }
}

/// Chromium's numbers for the failures a page load ends with.
const ERROR_CODES: [(&str, i32); 45] = [
    ("ERR_FAILED", -2),
    ("ERR_ABORTED", -3),
    ("ERR_FILE_NOT_FOUND", -6),
    ("ERR_TIMED_OUT", -7),
    ("ERR_ACCESS_DENIED", -10),
    ("ERR_BLOCKED_BY_CLIENT", -20),
    ("ERR_NETWORK_CHANGED", -21),
    ("ERR_BLOCKED_BY_ADMINISTRATOR", -22),
    ("ERR_BLOCKED_BY_RESPONSE", -27),
    ("ERR_CONNECTION_CLOSED", -100),
    ("ERR_CONNECTION_RESET", -101),
    ("ERR_CONNECTION_REFUSED", -102),
    ("ERR_CONNECTION_ABORTED", -103),
    ("ERR_CONNECTION_FAILED", -104),
    ("ERR_NAME_NOT_RESOLVED", -105),
    ("ERR_INTERNET_DISCONNECTED", -106),
    ("ERR_SSL_PROTOCOL_ERROR", -107),
    ("ERR_ADDRESS_INVALID", -108),
    ("ERR_ADDRESS_UNREACHABLE", -109),
    ("ERR_SSL_VERSION_OR_CIPHER_MISMATCH", -113),
    ("ERR_CONNECTION_TIMED_OUT", -118),
    ("ERR_PROXY_CONNECTION_FAILED", -130),
    ("ERR_NAME_RESOLUTION_FAILED", -137),
    ("ERR_NETWORK_ACCESS_DENIED", -138),
    ("ERR_CERT_COMMON_NAME_INVALID", -200),
    ("ERR_CERT_DATE_INVALID", -201),
    ("ERR_CERT_AUTHORITY_INVALID", -202),
    ("ERR_CERT_REVOKED", -206),
    ("ERR_CERT_INVALID", -207),
    ("ERR_CERT_WEAK_SIGNATURE_ALGORITHM", -208),
    ("ERR_INVALID_URL", -300),
    ("ERR_DISALLOWED_URL_SCHEME", -301),
    ("ERR_UNKNOWN_URL_SCHEME", -302),
    ("ERR_TOO_MANY_REDIRECTS", -310),
    ("ERR_UNSAFE_REDIRECT", -311),
    ("ERR_UNSAFE_PORT", -312),
    ("ERR_INVALID_RESPONSE", -320),
    ("ERR_EMPTY_RESPONSE", -324),
    ("ERR_RESPONSE_HEADERS_TOO_BIG", -325),
    ("ERR_HTTP2_PROTOCOL_ERROR", -337),
    ("ERR_INVALID_AUTH_CREDENTIALS", -338),
    ("ERR_CONTENT_LENGTH_MISMATCH", -354),
    ("ERR_INCOMPLETE_CHUNKED_ENCODING", -355),
    ("ERR_QUIC_PROTOCOL_ERROR", -356),
    ("ERR_HTTP_RESPONSE_CODE_FAILURE", -379),
];

/// `ERR_CONNECTION_REFUSED (-102) loading 'http://localhost:3000/'`. A name with no number here goes without.
fn failure(error: &str, url: &str) -> CommandError {
    let name = error.strip_prefix("net::").unwrap_or(error);
    let code = ERROR_CODES.iter().find(|(known, _)| *known == name);
    let code = code.map_or_else(String::new, |(_, code)| format!(" ({code})"));
    let url: String = url.chars().take(MAX_MESSAGE_URL).collect();
    CommandError::new(format!("{name}{code} loading '{url}'"))
}

/// What Electron says when a page went away while it loaded.
pub(super) fn page_gone(url: &str) -> CommandError {
    failure("ERR_FAILED", url)
}

/// The nearest name for a failure when the browser gave none.
const fn name_of(error: NavigationError) -> &'static str {
    match error {
        NavigationError::Canceled => GIVEN_UP,
        NavigationError::HostNotFound => "ERR_NAME_NOT_RESOLVED",
        NavigationError::CannotConnect => "ERR_CONNECTION_REFUSED",
        NavigationError::ConnectionLost => "ERR_CONNECTION_RESET",
        NavigationError::TimedOut => "ERR_TIMED_OUT",
        NavigationError::BadCertificate => "ERR_CERT_INVALID",
        NavigationError::SignInRequired => "ERR_INVALID_AUTH_CREDENTIALS",
        NavigationError::Other => "ERR_FAILED",
    }
}

/// Follows a load to its end. `steps` holds everything the page did since just before the request, and closes
/// with the page. The first navigation that starts is taken for this one, as Electron does.
pub(super) async fn follow_load(
    url: String,
    asked: impl Future<Output = Result<Asked, PaneError>>,
    mut steps: UnboundedReceiver<LoadStep>,
) -> Result<(), CommandError> {
    let mut asked = pin!(asked);
    let mut is_answered = false;
    let mut has_started = false;
    // The server wants a password. Its page about that comes as a navigation of its own.
    let mut is_refused_by_server = false;
    let mut named: Option<String> = None;
    let mut ended: Option<NavigationError> = None;
    let mut waited = pin!(sleep(Duration::MAX));
    loop {
        tokio::select! {
            biased;
            step = steps.recv() => match step {
                None => return Err(page_gone(&url)),
                Some(LoadStep::Started { url }) => {
                    if has_started {
                        return Err(failure(GIVEN_UP, &url));
                    }
                    has_started = true;
                }
                // The end of what the page was doing before.
                Some(LoadStep::Finished { .. }) if !has_started => {}
                Some(LoadStep::Finished { error: None }) => return Ok(()),
                Some(LoadStep::Finished { error: Some(NavigationError::SignInRequired) }) => {
                    has_started = false;
                    is_refused_by_server = true;
                }
                Some(LoadStep::Finished { error: Some(error) }) => ended = Some(error),
            },
            answer = &mut asked, if !is_answered => {
                is_answered = true;
                match answer {
                    Ok(Asked::Loading) => {}
                    Ok(Asked::SameDocument) => return Ok(()),
                    Ok(Asked::Failed(name)) => {
                        waited.set(sleep(FAILURE_EVENT_WAIT));
                        named = Some(name);
                    }
                    Err(PaneError::Closed | PaneError::BrowserCrashed) => {
                        // The page says so itself a moment later. Whoever loads it then finds it gone.
                        let _ = timeout(FAILURE_EVENT_WAIT, async { while steps.recv().await.is_some() {} }).await;
                        return Err(page_gone(&url));
                    }
                    // The browser reads no address in it.
                    Err(PaneError::Command { message, .. }) if message.contains("invalid URL") => {
                        return Err(failure("ERR_INVALID_URL", &url));
                    }
                    Err(error) => return Err(CommandError::new(error.to_string())),
                }
            }
            () = &mut waited, if named.is_some() && !is_refused_by_server => {
                let name = named.as_deref().map(|name| name.strip_prefix("net::").unwrap_or(name));
                let name = name.filter(|name| *name != GIVEN_UP).unwrap_or("ERR_FAILED");
                return Err(failure(name, &url));
            }
        }
        if is_answered && let Some(error) = ended.take() {
            let name = named.take().filter(|_| !is_refused_by_server);
            let name = name.unwrap_or_else(|| name_of(error).to_owned());
            if !name.ends_with(GIVEN_UP) {
                return Err(failure(&name, &url));
            }
            is_refused_by_server = false;
            named = Some(name);
            waited.set(sleep(NEWER_LOAD_WAIT));
        }
    }
}
