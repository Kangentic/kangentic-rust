//! What the services with a sign-in of their own have in common.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};
use kangentic_boards_github_linear::error::{BoardError, ServiceError};
use kangentic_boards_github_linear::shared::connect_messages::not_connected_message;
use kangentic_shared_domain::js::trim;
use regex::Regex;
use url::Url;

use crate::js::{lock, pattern};

/// The class whose name makes the screen open the connect dialog.
const SIGN_IN_REFUSED: &str = "SignInRefusedError";

/// `SignInRefusedError`: a refusal whose cause is the saved sign-in. Add Source opens the connect dialog for
/// this name.
///
/// [`BoardError`] has no kind for it, so it is a service's error with that name. Like every refusal it is
/// shown as it is and never reported, which [`is_sign_in_refused`] tells.
pub(crate) fn sign_in_refused(message: impl Into<String>) -> BoardError {
    ServiceError {
        name: SIGN_IN_REFUSED,
        message: message.into(),
        status: 401,
        code: None,
        retry_after_ms: None,
    }
    .into()
}

/// Whether a failure is a `SignInRefusedError`, which the original counts among the refusals.
#[must_use]
pub fn is_sign_in_refused(error: &BoardError) -> bool {
    error.name() == SIGN_IN_REFUSED
}

type Running<T> = Shared<BoxFuture<'static, Result<T, BoardError>>>;

/// Work that runs once at a time for each key, such as the renewal of a sign-in, whose token can be spent only
/// once. Callers that come while it runs get its result.
pub(crate) struct OnceAtATime<T>(Arc<Mutex<HashMap<String, Running<T>>>>);

impl<T> Clone for OnceAtATime<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for OnceAtATime<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

/// Lets the next one start, also when this one panicked.
struct Ends<T> {
    running: OnceAtATime<T>,
    key: String,
}

impl<T> Drop for Ends<T> {
    fn drop(&mut self) {
        let ended = lock(&self.running.0).remove(&self.key);
        // Only now, because its last clone can hold the result.
        drop(ended);
    }
}

impl<T: Clone + Send + Sync + 'static> OnceAtATime<T> {
    /// Runs the work, or waits for the same that runs already. It goes on when nobody waits for it any more.
    pub(crate) async fn run(
        &self,
        key: &str,
        work: impl Future<Output = Result<T, BoardError>> + Send + 'static,
    ) -> Result<T, BoardError> {
        let running = {
            let mut running = lock(&self.0);
            let start = || {
                let ends = Ends {
                    running: self.clone(),
                    key: key.to_owned(),
                };
                let work = tokio::spawn(async move {
                    let _ends = ends;
                    work.await
                });
                work.map(|ended| ended.unwrap_or_else(|error| Err(BoardError::Other(error.to_string()))))
                    .boxed()
                    .shared()
            };
            running.entry(key.to_owned()).or_insert_with(start).clone()
        };
        running.await
    }
}

/// Whether a text starts with `http://` or `https://`.
pub(crate) fn has_scheme(text: &str) -> bool {
    ["http://", "https://"].iter().any(|scheme| {
        text.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    })
}

/// `siteLabel` and `serverLabel`: an address as the user reads it.
pub(crate) fn server_label(base: &str) -> &str {
    const SCHEME: &str = "https://";
    match base.get(..SCHEME.len()) {
        Some(start) if start.eq_ignore_ascii_case(SCHEME) => &base[SCHEME.len()..],
        _ => base,
    }
}

/// The refusal for a server the user is not signed in to.
pub(crate) fn not_connected(base: &str) -> BoardError {
    BoardError::refusal(not_connected_message(server_label(base)).english())
}

/// What a page is remembered by. Adding nothing makes -0 the same page as 0.
pub(crate) fn page_key(page: f64) -> u64 {
    (page + 0.0).to_bits()
}

/// `toUrl`: a web address as the user typed it, with or without its scheme.
pub(crate) fn to_web_url(text: &str) -> Option<Url> {
    static SCHEME: LazyLock<Regex> = LazyLock::new(|| pattern("^(?i-u:[a-z][a-z0-9+.-]*)://"));
    let text = trim(text);
    if text.is_empty() {
        return None;
    }
    let url = if SCHEME.is_match(text) {
        Url::parse(text)
    } else {
        Url::parse(&format!("https://{text}"))
    };
    url.ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
}

/// `hostOf`: the server of an address, or the address when it is none.
pub(crate) fn host_label(base: &str) -> String {
    Url::parse(base).map_or_else(|_| base.to_owned(), |url| host_of(&url))
}

/// `new URL(url).host`: with the port, unless it is the scheme's own.
pub(crate) fn host_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    url.port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn callers_share_what_runs_and_it_goes_on_without_them() {
        let (once, runs) = (OnceAtATime::default(), Arc::new(AtomicU32::new(0)));
        let run = |key: &'static str| {
            let (once, runs) = (once.clone(), runs.clone());
            async move {
                let work = async move {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    Ok(runs.fetch_add(1, Ordering::SeqCst))
                };
                once.run(key, work).await
            }
        };
        assert_eq!(tokio::join!(run("a"), run("a")), (Ok(0), Ok(0)));
        assert_eq!(run("a").await, Ok(1));
        assert!(
            tokio::time::timeout(Duration::from_millis(10), run("a"))
                .await
                .is_err()
        );
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 3);
        assert_ne!(run("a").await, run("b").await);
    }
}
