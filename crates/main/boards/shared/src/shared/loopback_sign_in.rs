//! Signs in through the browser: opens a page, and waits on a port of this computer for its answer.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use futures_util::future::BoxFuture;
use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::header::{CACHE_CONTROL, CONNECTION, CONTENT_TYPE, HeaderValue, REFERRER_POLICY};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use url::Url;
use url::form_urlencoded;

use super::in_order::lock;
use super::sealed_token::LOWEST_SERVICE_PORT;
use crate::error::BoardError;
use crate::outside::Browser;

/// Where the browser finds the app.
pub const LOOPBACK_HOST: &str = "127.0.0.1";

/// A service with a sign-in in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoopbackProvider {
    /// Linear
    Linear,
    /// Jira
    Jira,
    /// Trello
    Trello,
    /// GitLab
    Gitlab,
    /// Bitbucket
    Bitbucket,
}

/// What came with the browser: `URLSearchParams`.
#[derive(Clone, PartialEq, Eq)]
pub struct CallbackQuery(Vec<(String, String)>);

impl CallbackQuery {
    fn of(url: &Url) -> Self {
        Self(
            form_urlencoded::parse(url.query().unwrap_or_default().as_bytes())
                .into_owned()
                .collect(),
        )
    }

    /// The first value with this name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(given, _)| given == name)
            .map(|(_, value)| value.as_str())
    }

    /// The query with these values, in this order.
    #[must_use]
    pub fn from_pairs(pairs: &[(&str, &str)]) -> Self {
        Self(
            pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        )
    }
}

/// What the app makes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopbackAnswer<T> {
    /// It is not for this sign-in, so the wait goes on.
    Ignore,
    /// What the sign-in goes on with.
    Done(T),
    /// The service said no.
    Error(String),
}

/// How a sign-in ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopbackSignInResult<R> {
    /// The user is signed in.
    Done(R),
    /// The user stopped it, or started another.
    Cancelled,
    /// It failed, with a text for the user.
    Failed(String),
}

/// Which ports may be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopbackPorts {
    /// The first free one of these, for a service that wants to know them beforehand.
    FirstFree(&'static [u16]),
    /// Any.
    Ephemeral,
}

/// What the browser shows at the end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopbackPages {
    /// After an answer that is good.
    pub done: String,
    /// After any other.
    pub failed: String,
}

/// What the user is told when it does not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopbackMessages {
    /// Every port is taken.
    pub no_free_port: String,
    /// Nobody came back.
    pub timed_out: String,
    /// There is no browser.
    pub browser_not_opened: String,
}

/// Reads what came with the browser.
pub type HandleCallback<T> = Box<dyn Fn(&CallbackQuery) -> LoopbackAnswer<T> + Send + Sync>;

/// One sign-in.
pub struct LoopbackSignInOptions<T, R> {
    /// The service. It has one sign-in at a time.
    pub provider: LoopbackProvider,
    /// The path the browser comes back to.
    pub path: &'static str,
    /// The ports.
    pub ports: LoopbackPorts,
    /// The page to open, for the port that was free.
    pub build_authorize_url: Box<dyn FnOnce(u16) -> Result<String, BoardError> + Send>,
    /// Reads what came back.
    pub handle_callback: HandleCallback<T>,
    /// Ends the sign-in. [`BoardError::SignInFailed`] is shown to the user, and any other failure is passed on.
    pub finish: Box<dyn FnOnce(T) -> BoxFuture<'static, Result<R, BoardError>> + Send>,
    /// What the browser shows.
    pub pages: LoopbackPages,
    /// What the user is told.
    pub messages: LoopbackMessages,
    /// The browser.
    pub browser: Arc<dyn Browser>,
    /// How long to wait for it.
    pub time_limit: Duration,
    /// What a log line starts with.
    pub log_prefix: &'static str,
}

enum Settled<T> {
    Done(T),
    Error(String),
    Cancelled,
}

/// Ends the wait. Only the first call counts.
struct Settle<T>(Mutex<Option<oneshot::Sender<Settled<T>>>>);

impl<T> Settle<T> {
    fn with(&self, outcome: Settled<T>) {
        if let Some(sender) = lock(&self.0).take() {
            // Nobody waits once the sign-in has ended.
            let _ = sender.send(outcome);
        }
    }
}

struct PendingSignIn {
    authorize_url: OnceLock<String>,
    browser: Arc<dyn Browser>,
    cancel: Box<dyn Fn() + Send + Sync>,
    cancelled: AtomicBool,
}

impl PendingSignIn {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

type PendingSignIns = Arc<Mutex<HashMap<LoopbackProvider, Arc<PendingSignIn>>>>;

/// The sign-ins that wait for a browser. The app has one of these, and its clones are the same.
#[derive(Clone, Default)]
pub struct LoopbackSignIns {
    pending: PendingSignIns,
}

/// Takes a sign-in off the list when it ends, unless another has taken its place.
struct Listed {
    pending: PendingSignIns,
    provider: LoopbackProvider,
    this: Arc<PendingSignIn>,
}

impl Drop for Listed {
    fn drop(&mut self) {
        let mut pending = lock(&self.pending);
        if pending
            .get(&self.provider)
            .is_some_and(|listed| Arc::ptr_eq(listed, &self.this))
        {
            pending.remove(&self.provider);
        }
    }
}

impl LoopbackSignIns {
    /// `runLoopbackSignIn`. A sign-in to the same service that still waits is cancelled, here and now, before
    /// the future is awaited.
    ///
    /// The future fails when the page's address cannot be built, or with what `finish` failed with.
    pub fn run<T: Send + 'static, R: Send + 'static>(
        &self,
        options: LoopbackSignInOptions<T, R>,
    ) -> impl Future<Output = Result<LoopbackSignInResult<R>, BoardError>> + Send + 'static {
        self.cancel(options.provider);
        let (sender, settled) = oneshot::channel();
        let settle = Arc::new(Settle(Mutex::new(Some(sender))));
        let cancel = settle.clone();
        let this = Arc::new(PendingSignIn {
            authorize_url: OnceLock::new(),
            browser: options.browser.clone(),
            cancel: Box::new(move || cancel.with(Settled::Cancelled)),
            cancelled: AtomicBool::new(false),
        });
        lock(&self.pending).insert(options.provider, this.clone());
        let listed = Listed {
            pending: self.pending.clone(),
            provider: options.provider,
            this,
        };
        async move { wait_for_browser(options, &settle, settled, &listed.this).await }
    }

    /// `reopenLoopbackSignIn`: opens the page of the waiting sign-in again. `false` when none waits.
    ///
    /// # Errors
    ///
    /// When there is no browser to open it.
    pub async fn reopen(&self, provider: LoopbackProvider) -> Result<bool, BoardError> {
        let pending = lock(&self.pending).get(&provider).cloned();
        let Some((pending, url)) = pending
            .as_ref()
            .and_then(|pending| Some((pending, pending.authorize_url.get()?)))
        else {
            return Ok(false);
        };
        pending.browser.open(url).await?;
        Ok(true)
    }

    /// `cancelLoopbackSignIn`
    pub fn cancel(&self, provider: LoopbackProvider) {
        let pending = lock(&self.pending).remove(&provider);
        if let Some(pending) = pending {
            pending.cancelled.store(true, Ordering::SeqCst);
            (pending.cancel)();
        }
    }
}

async fn wait_for_browser<T: Send + 'static, R>(
    options: LoopbackSignInOptions<T, R>,
    settle: &Arc<Settle<T>>,
    settled: oneshot::Receiver<Settled<T>>,
    this: &PendingSignIn,
) -> Result<LoopbackSignInResult<R>, BoardError> {
    let LoopbackSignInOptions {
        messages,
        browser,
        finish,
        ..
    } = options;
    let bound = bind(options.ports).await;
    if this.is_cancelled() {
        return Ok(LoopbackSignInResult::Cancelled);
    }
    let Some((listener, port)) = bound else {
        return Ok(LoopbackSignInResult::Failed(messages.no_free_port));
    };
    let authorize_url = (options.build_authorize_url)(port)?;
    let authorize_url = this.authorize_url.get_or_init(|| authorize_url);
    let page = Arc::new(CallbackPage {
        path: options.path,
        handle: options.handle_callback,
        pages: options.pages,
        settle: settle.clone(),
    });
    let sign_in = async {
        if let Err(error) = browser.open(authorize_url).await {
            let log_prefix = options.log_prefix;
            tracing::warn!(
                error = error.name(),
                "{log_prefix} could not open the browser"
            );
            return Ok(LoopbackSignInResult::Failed(messages.browser_not_opened));
        }
        let value = match settled.await {
            Ok(Settled::Done(value)) => value,
            Ok(Settled::Error(message)) => return Ok(LoopbackSignInResult::Failed(message)),
            Ok(Settled::Cancelled) | Err(_) => return Ok(LoopbackSignInResult::Cancelled),
        };
        match finish(value).await {
            Err(error) if !matches!(error, BoardError::SignInFailed(_)) => Err(error),
            _ if this.is_cancelled() => Ok(LoopbackSignInResult::Cancelled),
            Ok(value) => Ok(LoopbackSignInResult::Done(value)),
            Err(error) => Ok(LoopbackSignInResult::Failed(error.to_string())),
        }
    };
    let time_out = async {
        tokio::time::sleep(options.time_limit).await;
        settle.with(Settled::Error(messages.timed_out.clone()));
        std::future::pending::<Infallible>().await
    };
    // Leaving here drops the listener and every connection, which frees the port.
    tokio::select! {
        result = sign_in => result,
        never = accept_connections(listener, page) => match never {},
        never = time_out => match never {},
    }
}

async fn bind(ports: LoopbackPorts) -> Option<(TcpListener, u16)> {
    let listen = async |port: u16| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.ok();
    match ports {
        LoopbackPorts::Ephemeral => {
            let listener = listen(0).await?;
            let port = listener.local_addr().ok()?.port();
            (port >= LOWEST_SERVICE_PORT).then_some((listener, port))
        }
        LoopbackPorts::FirstFree(ports) => {
            for port in ports {
                if let Some(listener) = listen(*port).await {
                    return Some((listener, *port));
                }
            }
            None
        }
    }
}

struct CallbackPage<T> {
    path: &'static str,
    handle: HandleCallback<T>,
    pages: LoopbackPages,
    settle: Arc<Settle<T>>,
}

async fn accept_connections<T: Send + 'static>(
    listener: TcpListener,
    page: Arc<CallbackPage<T>>,
) -> Infallible {
    // Dropping the set ends the connections in it.
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    connections.spawn(serve_connection(stream, page.clone()));
                }
                Err(error) => {
                    // Too many open files, most likely. The next one may work.
                    tracing::warn!(%error, "a sign-in could not take a connection");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            Some(_) = connections.join_next() => {}
        }
    }
}

async fn serve_connection<T: Send + 'static>(stream: TcpStream, page: Arc<CallbackPage<T>>) {
    let outcome = Arc::new(Mutex::new(None));
    let service = service_fn(|request: Request<Incoming>| {
        let (response, settled) = page.answer(&request.uri().to_string());
        if settled.is_some() {
            *lock(&outcome) = settled;
        }
        async move { Ok::<_, Infallible>(response) }
    });
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .serve_connection(TokioIo::new(stream), service);
    if let Err(error) = connection.await {
        tracing::debug!(%error, "the browser's connection ended early");
    }
    // Only now, because the end of the sign-in ends this connection, and the browser needs its page first.
    let settled = lock(&outcome).take();
    if let Some(settled) = settled {
        page.settle.with(settled);
    }
}

impl<T> CallbackPage<T> {
    fn answer(&self, target: &str) -> (Response<Full<Bytes>>, Option<Settled<T>>) {
        let base = Url::parse(&format!("http://{LOOPBACK_HOST}"));
        let Ok(url) = base.and_then(|base| base.join(target)) else {
            return (empty(StatusCode::BAD_REQUEST), None);
        };
        if url.path() != self.path {
            return (empty(StatusCode::NOT_FOUND), None);
        }
        let LoopbackPages { done, failed } = &self.pages;
        match (self.handle)(&CallbackQuery::of(&url)) {
            LoopbackAnswer::Ignore => (html_page(StatusCode::BAD_REQUEST, failed), None),
            LoopbackAnswer::Error(message) => (
                html_page(StatusCode::OK, failed),
                Some(Settled::Error(message)),
            ),
            LoopbackAnswer::Done(value) => {
                (html_page(StatusCode::OK, done), Some(Settled::Done(value)))
            }
        }
    }
}

fn empty(status: StatusCode) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::default());
    *response.status_mut() = status;
    response
}

fn html_page(status: StatusCode, text: &str) -> Response<Full<Bytes>> {
    let text = escape_html(text);
    let body = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Kangentic</title></head>\
         <body style=\"font-family:system-ui,sans-serif;padding:48px;text-align:center\">\
         <p>{text}</p></body></html>"
    );
    let mut response = Response::new(Full::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    for (name, value) in [
        (CONTENT_TYPE, "text/html; charset=utf-8"),
        (CACHE_CONTROL, "no-store"),
        (REFERRER_POLICY, "no-referrer"),
        (CONNECTION, "close"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' | '<' | '>' | '"' | '\'' => {
                escaped.push_str(&format!("&#{};", u32::from(character)))
            }
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests;
