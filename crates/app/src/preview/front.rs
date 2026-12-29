//! The server that the window of a preview takes its page from. It stands in front of `dx`, which takes minutes to its first
//! page and builds all of it again at every start.
//!
//! - It serves a page from a folder: the one an earlier preview kept, or the one `dx` has just built.
//! - It has the page's socket for live updates from the first moment. A page loads itself again whenever that socket comes
//!   back, so it is never dropped, whatever happens to `dx` behind it.
//! - It lets a page speak with `dx` only when that has built the very same page. `dx` 0.7.10 never asks which page it
//!   patches, and a patch for another one breaks it. A page that is not the newest any more is told to load again.
//!
//! What `dx` says goes to the supervisor too, so it knows what is on the screen.

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use futures_util::{SinkExt, StreamExt};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Bytes, Frame, Incoming};
use hyper::header::{
    ACCEPT, CACHE_CONTROL, CONNECTION, CONTENT_LENGTH, CONTENT_TYPE, COOKIE, HeaderMap,
    SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SET_COOKIE, UPGRADE,
};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tokio_util::io::ReaderStream;

use super::markup::Uncompiled;

/// Where a page of `dioxus` looks for live updates.
const UPDATES: &str = "/_dioxus";
/// Where the page says that a patch is in (`screen/developer.rs`).
pub const SHOWN: &str = "/_kangentic/shown";
/// Where the page asks what a restart would bring (`screen/developer.rs`): `kangentic:main-stale-query` and `kangentic:main-stale` of
/// `scripts/dev.js`. It names the list that it knows after the `?`, and the answer comes once there is another one.
pub const STALE: &str = "/_kangentic/stale";

/// After this a question gets the same list once more. A browser gives up on one that has no answer for minutes.
const SAYS_IT_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 50 });

/// Which page a window has loaded. Every window gets it with the page itself.
const COOKIE_NAME: &str = "kangentic-page";

/// `DevserverMsg::FullReloadCommand`, as `dx` writes it.
const LOAD_AGAIN: &str = "\"FullReloadCommand\"";
/// `DevserverMsg::Shutdown`. The page would only write an error about it.
const SHUTDOWN: &str = "\"Shutdown\"";

const TRY_AGAIN: Duration = Duration::from_millis(100);

/// A whole page, ready to be served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The same for the same bytes, and for no others.
    pub id: String,
    pub folder: PathBuf,
}

/// What the builder of the page says.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    /// The page is being built, or a patch for it.
    Building,
    /// The whole page is there. It can be another one than the last. A patch does not say this.
    Built,
    Failed,
    /// Markup is on its way to the page, which shows it at once.
    Markup,
    /// The same with styles and pictures alone. Tailwind writes those after most saves of code too.
    Styles,
    /// The last patch, once more for a window that has just opened.
    PatchAgain,
    /// New code is on its way to the page, which says when it has it.
    Patch,
    /// The page runs the new code.
    Shown,
}

/// `dx`, once it has built `page`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Builder {
    address: SocketAddr,
    page: String,
}

/// Patches that would take markup from the page (`markup.rs`).
#[derive(Default)]
struct LeftOut {
    /// The one that is built now is of that kind.
    is_next: bool,
    /// The file of the last one. A window can hear of it after the next build has begun.
    last: Option<String>,
}

impl LeftOut {
    fn has(&self, said: &str) -> bool {
        if !self.is_next && self.last.is_none() {
            return false;
        }
        let patch = patch_in(said);
        patch.is_some_and(|patch| self.is_next || self.last == Some(patch))
    }
}

struct Shared {
    page: watch::Sender<Option<Page>>,
    builder: watch::Sender<Option<Builder>>,
    tell: Sender<(Heard, SystemTime)>,
    /// How many windows run each page.
    windows: Mutex<HashMap<String, usize>>,
    left_out: Mutex<LeftOut>,
    /// What waits for the restart, by the names in the original's message.
    stale: watch::Sender<Vec<String>>,
    /// How often somebody has asked for that. One window does, so only its last question waits for an answer.
    asked_stale: watch::Sender<u64>,
}

impl Shared {
    /// A number in it is never half written.
    fn windows(&self) -> MutexGuard<'_, HashMap<String, usize>> {
        self.windows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Nothing waits while it is held.
    fn left_out(&self) -> MutexGuard<'_, LeftOut> {
        self.left_out.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fails once the supervisor is on its way out, and then nobody has to know.
    fn tell(&self, heard: Heard) {
        drop(self.tell.send((heard, SystemTime::now())));
    }
}

pub struct Front {
    shared: Arc<Shared>,
    /// Hears the builder that runs now.
    follows: Option<tauri::async_runtime::JoinHandle<()>>,
}

impl Front {
    /// Serves on a port that is held already, so no other preview gets it in between.
    pub fn start(listener: TcpListener, tell: Sender<(Heard, SystemTime)>) -> io::Result<Self> {
        listener.set_nonblocking(true)?;
        let shared = Arc::new(Shared {
            page: watch::Sender::new(None),
            builder: watch::Sender::new(None),
            tell,
            windows: Mutex::default(),
            left_out: Mutex::default(),
            stale: watch::Sender::default(),
            asked_stale: watch::Sender::default(),
        });
        let serving = Arc::clone(&shared);
        tauri::async_runtime::spawn(async move {
            if let Ok(listener) = tokio::net::TcpListener::from_std(listener) {
                serve(listener, serving).await;
            }
        });
        Ok(Self {
            shared,
            follows: None,
        })
    }

    /// Serves this page from now on. A window with another one loads again.
    pub fn show(&self, page: Page) {
        self.shared.page.send_replace(Some(page));
    }

    pub fn shows(&self) -> Option<Page> {
        self.shared.page.borrow().clone()
    }

    /// Whether some window runs the page that is served now.
    pub fn is_on_screen(&self) -> bool {
        let newest = self
            .shared
            .page
            .borrow()
            .as_ref()
            .map(|page| page.id.clone());
        newest.is_some_and(|newest| {
            self.shared
                .windows()
                .get(&newest)
                .is_some_and(|open| *open > 0)
        })
    }

    /// Hears a builder that has just been started, in place of the one before it. With a checkout it is asked to compile the
    /// markup that it only sent.
    pub fn follow(&mut self, address: SocketAddr, compiles: Option<PathBuf>) {
        self.leave();
        *self.shared.left_out() = LeftOut::default();
        let shared = Arc::clone(&self.shared);
        self.follows = Some(tauri::async_runtime::spawn(async move {
            hear(&shared, address, compiles.map(Uncompiled::new)).await;
        }));
    }

    /// The builder has this page, so it can patch the windows that show it.
    pub fn join(&self, address: SocketAddr, page: String) {
        self.shared
            .builder
            .send_replace(Some(Builder { address, page }));
    }

    /// The builder has another page than the windows, and goes on. They get nothing from it.
    pub fn part(&self) {
        self.shared.builder.send_replace(None);
    }

    /// Tells every page that asks.
    pub fn say_stale(&self, names: &[&str]) {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        self.shared.stale.send_if_modified(|said| {
            let is_other = *said != names;
            *said = names;
            is_other
        });
    }

    /// The builder ends. The windows stay as they are.
    pub fn leave(&mut self) {
        self.shared.builder.send_replace(None);
        if let Some(follows) = self.follows.take() {
            follows.abort();
        }
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        self.leave();
    }
}

async fn serve(listener: tokio::net::TcpListener, shared: Arc<Shared>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // Too many files are open, which passes.
            tokio::time::sleep(TRY_AGAIN).await;
            continue;
        };
        // Without it a small answer only leaves later.
        let _ = stream.set_nodelay(true);
        let shared = Arc::clone(&shared);
        tauri::async_runtime::spawn(async move {
            let answer = service_fn(move |request| answer(request, Arc::clone(&shared)));
            // Fails when a window closes in the middle of an answer.
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), answer)
                .with_upgrades()
                .await;
        });
    }
}

type Body = BoxBody<Bytes, io::Error>;

async fn answer(
    mut request: Request<Incoming>,
    shared: Arc<Shared>,
) -> Result<Response<Body>, hyper::http::Error> {
    let path = request.uri().path().to_owned();
    if path == SHOWN && request.method() == Method::POST {
        shared.tell(Heard::Shown);
        return empty(StatusCode::NO_CONTENT);
    }
    if path == STALE {
        let known = request.uri().query().map(str::to_owned);
        return stale_answer(&shared, known.as_deref()).await;
    }
    if path.trim_end_matches('/') == UPDATES {
        let Some(key) = request.headers().get(SEC_WEBSOCKET_KEY) else {
            return empty(StatusCode::BAD_REQUEST);
        };
        let accept = derive_accept_key(key.as_bytes());
        let has = page_of_window(request.headers());
        let upgraded = hyper::upgrade::on(&mut request);
        tauri::async_runtime::spawn(async move {
            if let Ok(upgraded) = upgraded.await {
                let socket = TokioIo::new(upgraded);
                let socket =
                    WebSocketStream::from_raw_socket(socket, Role::Server, Some(any_size())).await;
                keep_up_to_date(socket, has, &shared).await;
            }
        });
        return Response::builder()
            .status(StatusCode::SWITCHING_PROTOCOLS)
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "websocket")
            .header(SEC_WEBSOCKET_ACCEPT, accept)
            .body(nothing());
    }
    let page = shared.page.borrow().clone();
    let Some(page) = page else {
        return empty(StatusCode::SERVICE_UNAVAILABLE);
    };
    let wants_page = request.headers().get(ACCEPT).is_some_and(|accepted| {
        accepted
            .to_str()
            .is_ok_and(|accepted| accepted.contains("text/html"))
    });
    file_answer(&page, &path, wants_page).await
}

/// The list, once it is another one than the page knows, or after a while. A page that knows none gets it at once.
async fn stale_answer(
    shared: &Shared,
    known: Option<&str>,
) -> Result<Response<Body>, hyper::http::Error> {
    // A page that asks again after live updates would hold one connection after the other, and a browser has six.
    shared.asked_stale.send_modify(|asked| *asked += 1);
    let (mut said, mut later) = (shared.stale.subscribe(), shared.asked_stale.subscribe());
    let names = tokio::select! {
        names = said.wait_for(|names| known != Some(names.join(",").as_str())) => {
            names.map(|names| names.clone())
        }
        () = tokio::time::sleep(SAYS_IT_AGAIN) => Ok(shared.stale.borrow().clone()),
        _ = later.changed() => return empty(StatusCode::CONFLICT),
    };
    let Ok(names) = names else {
        return empty(StatusCode::SERVICE_UNAVAILABLE);
    };
    let text = serde_json::json!({ "bundles": names }).to_string();
    Response::builder()
        .header(CONTENT_TYPE, "application/json")
        .header(CACHE_CONTROL, "no-store")
        .body(
            Full::new(Bytes::from(text))
                .map_err(|never| match never {})
                .boxed(),
        )
}

/// A file of the page. An address of a screen has none, and gets the page itself.
async fn file_answer(
    page: &Page,
    path: &str,
    wants_page: bool,
) -> Result<Response<Body>, hyper::http::Error> {
    const START: &str = "index.html";
    let Some(name) = inside(path) else {
        return empty(StatusCode::NOT_FOUND);
    };
    let name = if name.as_os_str().is_empty() {
        PathBuf::from(START)
    } else {
        name
    };
    let opened = match tokio::fs::File::open(page.folder.join(&name)).await {
        Ok(file) => Some((file, name)),
        Err(_) if wants_page => {
            let start = tokio::fs::File::open(page.folder.join(START)).await;
            start.ok().map(|file| (file, PathBuf::from(START)))
        }
        Err(_) => None,
    };
    let Some((file, name)) = opened else {
        return empty(StatusCode::NOT_FOUND);
    };
    let Ok(about) = file.metadata().await else {
        return empty(StatusCode::NOT_FOUND);
    };
    if !about.is_file() {
        return empty(StatusCode::NOT_FOUND);
    }
    let mut response = Response::builder()
        .header(CONTENT_TYPE, content_type(&name))
        .header(CONTENT_LENGTH, about.len())
        // The next page has the same names.
        .header(CACHE_CONTROL, "no-cache");
    if name == Path::new(START) {
        response = response.header(
            SET_COOKIE,
            format!(
                "{COOKIE_NAME}={}; Path=/; HttpOnly; SameSite=Strict",
                page.id
            ),
        );
    }
    let parts = ReaderStream::with_capacity(file, 256 * 1024).map(|part| part.map(Frame::data));
    response.body(BodyExt::boxed(StreamBody::new(parts)))
}

/// The path of a file below the folder. `None` for one that would leave it.
fn inside(path: &str) -> Option<PathBuf> {
    let path = PathBuf::from(path.trim_start_matches('/'));
    path.components()
        .all(|part| matches!(part, Component::Normal(_)))
        .then_some(path)
}

fn content_type(name: &Path) -> &'static str {
    match name
        .extension()
        .and_then(|end| end.to_str())
        .unwrap_or_default()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        // Without it the browser compiles only after the last byte.
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}

fn empty(status: StatusCode) -> Result<Response<Body>, hyper::http::Error> {
    Response::builder().status(status).body(nothing())
}

fn nothing() -> Body {
    Full::default().map_err(|never| match never {}).boxed()
}

fn page_of_window(headers: &HeaderMap) -> Option<String> {
    let cookies = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|all| all.to_str().ok());
    let mut each = cookies.flat_map(|all| all.split(';'));
    each.find_map(|cookie| {
        let (name, value) = cookie.trim().split_once('=')?;
        (name == COOKIE_NAME).then(|| value.to_owned())
    })
}

/// The table of a patch names every function of the page.
fn any_size() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(None)
        .max_frame_size(None)
}

async fn socket_of(address: SocketAddr) -> Option<WebSocketStream<TcpStream>> {
    let stream = TcpStream::connect(address).await.ok()?;
    let address = format!("ws://{address}{UPDATES}");
    let opened =
        tokio_tungstenite::client_async_with_config(address, stream, Some(any_size())).await;
    opened.ok().map(|(socket, _)| socket)
}

/// Counts a window for as long as it runs this page.
struct Runs<'a>(&'a Shared, String);

impl<'a> Runs<'a> {
    fn new(shared: &'a Shared, page: String) -> Self {
        *shared.windows().entry(page.clone()).or_default() += 1;
        Self(shared, page)
    }
}

impl Drop for Runs<'_> {
    fn drop(&mut self) {
        if let Some(open) = self.0.windows().get_mut(&self.1) {
            *open = open.saturating_sub(1);
        }
    }
}

/// The socket of one window, until the window closes or has to load again.
async fn keep_up_to_date<S>(mut window: WebSocketStream<S>, has: Option<String>, shared: &Shared)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let _runs = has.clone().map(|page| Runs::new(shared, page));
    let (mut pages, mut builders) = (shared.page.subscribe(), shared.builder.subscribe());
    loop {
        let newest = pages
            .borrow_and_update()
            .as_ref()
            .map(|page| page.id.clone());
        if newest != has {
            // The window ends this socket when it does.
            let _ = window.send(Message::text(LOAD_AGAIN)).await;
            while let Some(Ok(_)) = window.next().await {}
            return;
        }
        let builder = builders.borrow_and_update().clone();
        let mut behind = match builder.filter(|builder| Some(&builder.page) == has.as_ref()) {
            Some(builder) => socket_of(builder.address).await,
            None => None,
        };
        let is_missing = behind.is_none()
            && builders.borrow().as_ref().map(|builder| &builder.page) == has.as_ref();
        loop {
            tokio::select! {
                said = window.next() => match said {
                    Some(Ok(message)) if !message.is_close() => {
                        // What the page writes to its console, for the log of `dx`.
                        if let Some(socket) = &mut behind
                            && socket.send(message).await.is_err()
                        {
                            break;
                        }
                    }
                    _ => return,
                },
                said = of(&mut behind) => match said {
                    Some(Ok(Message::Text(text))) => {
                        let is_for_the_front = [LOAD_AGAIN, SHUTDOWN].contains(&text.as_str())
                            || shared.left_out().has(&text);
                        if !is_for_the_front && window.send(Message::Text(text)).await.is_err() {
                            return;
                        }
                    }
                    Some(Ok(_)) => {}
                    // It ended. The next one has another address, or it is tried again.
                    _ => {
                        tokio::time::sleep(TRY_AGAIN).await;
                        break;
                    }
                },
                changed = pages.changed() => if changed.is_err() { return } else { break },
                changed = builders.changed() => if changed.is_err() { return } else { break },
                () = tokio::time::sleep(TRY_AGAIN), if is_missing => break,
            }
        }
    }
}

/// Waits for ever where there is no socket.
async fn of(
    socket: &mut Option<WebSocketStream<TcpStream>>,
) -> Option<Result<Message, tokio_tungstenite::tungstenite::Error>> {
    match socket {
        Some(socket) => socket.next().await,
        None => std::future::pending().await,
    }
}

/// Tells the supervisor what `dx` says to every page, for as long as this is followed. It listens before its first build.
async fn hear(shared: &Shared, address: SocketAddr, mut uncompiled: Option<Uncompiled>) {
    loop {
        if let Some(mut socket) = socket_of(address).await {
            loop {
                let again = uncompiled.as_ref().and_then(Uncompiled::asks_again_at);
                let message = tokio::select! {
                    message = socket.next() => message,
                    () = at(again) => {
                        uncompiled.iter_mut().for_each(Uncompiled::ask_again);
                        continue;
                    }
                };
                let Some(Ok(message)) = message else { break };
                if let Message::Text(text) = message
                    && let Some(heard) = of_update(&text)
                    && uncompiled
                        .as_mut()
                        .is_none_or(|all| goes_on(shared, all, &heard, &text))
                {
                    shared.tell(heard);
                }
            }
        }
        tokio::time::sleep(TRY_AGAIN).await;
    }
}

/// Waits for ever where there is no time.
async fn at(time: Option<tokio::time::Instant>) {
    match time {
        Some(time) => tokio::time::sleep_until(time).await,
        None => std::future::pending().await,
    }
}

/// Whether the windows get this, and the supervisor hears of it.
fn goes_on(shared: &Shared, uncompiled: &mut Uncompiled, heard: &Heard, said: &str) -> bool {
    let goes_on = uncompiled.hears(heard, markup_in(said));
    let mut left_out = shared.left_out();
    left_out.is_next = uncompiled.leaves_out();
    if !goes_on {
        left_out.last = patch_in(said);
    } else if *heard == Heard::Patch {
        left_out.last = None;
    }
    goes_on
}

/// The parts of `DevserverMsg` that say what changes on the screen.
#[derive(Deserialize)]
enum Update {
    HotReload(Changes),
    HotPatchStart,
    FullReloadStart,
    FullReloadFailed,
    FullReloadCommand,
    Shutdown,
}

#[derive(Deserialize)]
struct Changes {
    #[serde(default)]
    templates: Vec<Template>,
    /// How long it took. `dx` leaves it out of what it only repeats.
    #[serde(default)]
    ms_elapsed: u64,
    /// Hundreds of thousands of numbers that only the page needs.
    jump_table: Option<Table>,
}

#[derive(Deserialize)]
struct Template {
    key: Option<Key>,
}

#[derive(Deserialize)]
struct Key {
    /// By its path in the checkout.
    file: String,
}

#[derive(Deserialize)]
struct Table {
    #[serde(default)]
    lib: PathBuf,
}

fn changes_in(said: &str) -> Option<Changes> {
    match serde_json::from_str(said).ok()? {
        Update::HotReload(changes) => Some(changes),
        _ => None,
    }
}

/// The files whose markup this has.
fn markup_in(said: &str) -> Vec<String> {
    let templates = changes_in(said).map(|changes| changes.templates);
    let keys = templates
        .into_iter()
        .flatten()
        .filter_map(|template| template.key);
    keys.map(|key| key.file).collect()
}

/// The name of the patch's file. `dx` names it in more than one way.
fn patch_in(said: &str) -> Option<String> {
    let table = changes_in(said)?.jump_table?;
    let name = table.lib.file_name().unwrap_or_default();
    Some(name.to_string_lossy().into_owned())
}

fn of_update(said: &str) -> Option<Heard> {
    match serde_json::from_str(said).ok()? {
        Update::HotReload(changes) => {
            Some(match (changes.jump_table, changes.templates.is_empty()) {
                (Some(_), _) if changes.ms_elapsed == 0 => Heard::PatchAgain,
                (Some(_), _) => Heard::Patch,
                (None, false) => Heard::Markup,
                (None, true) => Heard::Styles,
            })
        }
        Update::HotPatchStart | Update::FullReloadStart => Some(Heard::Building),
        Update::FullReloadFailed => Some(Heard::Failed),
        Update::FullReloadCommand => Some(Heard::Built),
        Update::Shutdown => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::net::Ipv4Addr;
    use std::sync::mpsc::{Receiver, channel};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(10);

    fn here() -> TcpListener {
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()
    }

    fn page(folder: &Path, id: &str) -> Page {
        let folder = folder.join(id);
        fs::create_dir_all(folder.join("wasm")).unwrap();
        fs::write(folder.join("index.html"), format!("page {id}")).unwrap();
        fs::write(folder.join("wasm").join("app.wasm"), id).unwrap();
        Page {
            id: id.to_owned(),
            folder,
        }
    }

    async fn get(address: SocketAddr, path: &str, accept: &str) -> String {
        let mut stream = TcpStream::connect(address).await.unwrap();
        let asked = format!(
            "GET {path} HTTP/1.1\r\nHost: here\r\nAccept: {accept}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(asked.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        answer
    }

    /// A window that has loaded this page.
    async fn window(address: SocketAddr, id: &str) -> WebSocketStream<TcpStream> {
        let stream = TcpStream::connect(address).await.unwrap();
        let request = Request::builder()
            .uri(format!("ws://{address}{UPDATES}?build_id=0"))
            .header("Host", address.to_string())
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header(SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
            .header(COOKIE, format!("other=1; {COOKIE_NAME}={id}"))
            .body(())
            .unwrap();
        tokio_tungstenite::client_async(request, stream)
            .await
            .unwrap()
            .0
    }

    async fn next(window: &mut WebSocketStream<TcpStream>) -> Option<String> {
        let said = tokio::time::timeout(PATIENCE, window.next())
            .await
            .expect("it said nothing");
        said.and_then(Result::ok)
            .map(|message| message.to_text().unwrap().to_owned())
    }

    async fn says_nothing(window: &mut WebSocketStream<TcpStream>) {
        let said = tokio::time::timeout(Duration::from_millis(300), window.next()).await;
        assert!(said.is_err(), "{said:?}");
    }

    /// Stands in for `dx`: whoever connects for updates hears `first`, and then what the test sends.
    fn dx(first: &'static str) -> (SocketAddr, watch::Sender<String>) {
        let listener = here();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let (say, said) = watch::channel(String::new());
        tauri::async_runtime::spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            while let Ok((stream, _)) = listener.accept().await {
                let mut said = said.clone();
                tauri::async_runtime::spawn(async move {
                    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    let _ = socket.send(Message::text(first)).await;
                    while said.changed().await.is_ok() {
                        let text = said.borrow().clone();
                        if socket.send(Message::text(text)).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (address, say)
    }

    fn started() -> (Front, SocketAddr, Receiver<(Heard, SystemTime)>) {
        let listener = here();
        let address = listener.local_addr().unwrap();
        let (tell, heard) = channel();
        (Front::start(listener, tell).unwrap(), address, heard)
    }

    fn play_out(test: impl Future<Output = ()>) {
        tauri::async_runtime::block_on(test);
    }

    #[test]
    fn serves_the_page_and_nothing_beside_it() {
        play_out(async {
            let folder = tempfile::tempdir().unwrap();
            fs::write(folder.path().join("secret"), "secret").unwrap();
            let (front, address, _heard) = started();
            assert!(get(address, "/", "*/*").await.starts_with("HTTP/1.1 503"));
            front.show(page(folder.path(), "one"));
            let start = get(address, "/", "text/html").await;
            assert!(
                start.ends_with("page one") && start.contains("kangentic-page=one;"),
                "{start}"
            );
            let code = get(address, "/wasm/app.wasm?x=1", "*/*").await;
            assert!(
                code.ends_with("\r\none") && code.contains("application/wasm"),
                "{code}"
            );
            assert!(
                !code.contains("set-cookie"),
                "only the page itself says which one it is"
            );
            assert!(
                get(address, "/a/screen", "text/html")
                    .await
                    .ends_with("page one")
            );
            for path in ["/gone.js", "/../secret", "/wasm/../../secret", "/wasm"] {
                assert!(
                    get(address, path, "*/*").await.starts_with("HTTP/1.1 404"),
                    "{path}"
                );
            }
        });
    }

    #[test]
    fn a_window_is_patched_only_by_a_builder_of_its_own_page() {
        play_out(async {
            let folder = tempfile::tempdir().unwrap();
            let (mut front, address, _heard) = started();
            front.show(page(folder.path(), "one"));
            let mut window = window(address, "one").await;
            says_nothing(&mut window).await;
            let (other, _say) = dx("\"HotPatchStart\"");
            front.join(other, "two".to_owned());
            says_nothing(&mut window).await;
            let (own, say) = dx("\"HotPatchStart\"");
            front.join(own, "one".to_owned());
            assert_eq!(
                next(&mut window).await.as_deref(),
                Some("\"HotPatchStart\"")
            );
            // These two are for the front, which knows better.
            say.send_replace(LOAD_AGAIN.to_owned());
            says_nothing(&mut window).await;
            say.send_replace("\"patch\"".to_owned());
            assert_eq!(next(&mut window).await.as_deref(), Some("\"patch\""));
            // Another builder, as after a change of a `Cargo.toml`. The window keeps its socket.
            front.leave();
            says_nothing(&mut window).await;
            let (again, _say) = dx("\"again\"");
            front.join(again, "one".to_owned());
            assert_eq!(next(&mut window).await.as_deref(), Some("\"again\""));
        });
    }

    /// The first question gets the list as it is, also when it is empty, and each later one the next list.
    #[test]
    fn a_page_hears_what_waits_for_the_restart() {
        play_out(async {
            let (front, address, _heard) = started();
            let ask = |path: &'static str| tokio::spawn(get(address, path, "*/*"));
            assert!(ask(STALE).await.unwrap().ends_with(r#"{"bundles":[]}"#));
            let waits = ask("/_kangentic/stale?");
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(!waits.is_finished());
            front.say_stale(&["main"]);
            assert!(waits.await.unwrap().ends_with(r#"{"bundles":["main"]}"#));
            // One that asks late hears it too, and one that knows it waits.
            assert!(ask(STALE).await.unwrap().contains("main"));
            let waits = ask("/_kangentic/stale?main");
            tokio::time::sleep(Duration::from_millis(200)).await;
            front.say_stale(&["main"]);
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(!waits.is_finished(), "it knows that");
            // The page asks again, and nobody reads the answer to what it asked before.
            let last = ask("/_kangentic/stale?main");
            assert!(waits.await.unwrap().contains("409"));
            front.say_stale(&[]);
            assert!(last.await.unwrap().ends_with(r#"{"bundles":[]}"#));
            // Before the browser gives up on it.
            let same = ask("/_kangentic/stale?").await.unwrap();
            assert!(same.ends_with(r#"{"bundles":[]}"#));
        });
    }

    #[test]
    fn a_window_with_an_earlier_page_loads_again() {
        play_out(async {
            let folder = tempfile::tempdir().unwrap();
            let (front, address, _heard) = started();
            front.show(page(folder.path(), "one"));
            let mut open = window(address, "one").await;
            says_nothing(&mut open).await;
            front.show(page(folder.path(), "two"));
            assert_eq!(next(&mut open).await.as_deref(), Some(LOAD_AGAIN));
            assert!(!front.is_on_screen());
            // It had loaded the page before the new one came, and connects only now.
            let mut late = window(address, "one").await;
            assert_eq!(next(&mut late).await.as_deref(), Some(LOAD_AGAIN));
            let mut new = window(address, "two").await;
            says_nothing(&mut new).await;
            assert!(front.is_on_screen());
            drop(new);
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!front.is_on_screen(), "the window is closed");
        });
    }

    #[test]
    fn the_supervisor_hears_the_builder_and_the_page() {
        play_out(async {
            let (mut front, address, heard) = started();
            let (builder, say) = dx("\"HotPatchStart\"");
            front.follow(builder, None);
            let next = || heard.recv_timeout(PATIENCE).unwrap().0;
            assert_eq!(next(), Heard::Building);
            say.send_replace(
                r#"{"HotReload":{"templates":[{}],"assets":[],"jump_table":null}}"#.to_owned(),
            );
            assert_eq!(next(), Heard::Markup);
            let mut stream = TcpStream::connect(address).await.unwrap();
            let asked = format!("POST {SHOWN} HTTP/1.1\r\nHost: here\r\nContent-Length: 0\r\n\r\n");
            stream.write_all(asked.as_bytes()).await.unwrap();
            assert_eq!(next(), Heard::Shown);
        });
    }

    /// A merge of code comes after one of markup. The window never gets the patch without that markup.
    #[test]
    fn a_window_keeps_its_markup_through_a_patch_for_something_else() {
        const MARKUP: &str = r#"{"HotReload":{"templates":[{"key":{"file":"crates/board/src/lane.rs","line":3},"template":{}}],"assets":[],"jump_table":null}}"#;
        const START: &str = "\"HotPatchStart\"";
        let patch = |file: &str| {
            format!(
                r#"{{"HotReload":{{"templates":[],"assets":[],"ms_elapsed":9,"jump_table":{{"lib":"{file}","map":{{}}}}}}}}"#
            )
        };
        play_out(async {
            let checkout = tempfile::tempdir().unwrap();
            fs::create_dir_all(checkout.path().join("crates/board/src")).unwrap();
            fs::write(checkout.path().join("crates/board/Cargo.toml"), "").unwrap();
            let folder = tempfile::tempdir().unwrap();
            let (mut front, address, heard) = started();
            front.show(page(folder.path(), "one"));
            let (builder, say) = dx(MARKUP);
            front.follow(builder, Some(checkout.path().to_owned()));
            let hears = || heard.recv_timeout(PATIENCE).unwrap().0;
            assert_eq!(hears(), Heard::Markup);
            front.join(builder, "one".to_owned());
            let mut window = window(address, "one").await;
            assert_eq!(next(&mut window).await.as_deref(), Some(MARKUP));
            say.send_replace(START.to_owned());
            assert_eq!(hears(), Heard::Building);
            assert_eq!(next(&mut window).await.as_deref(), Some(START));
            say.send_replace(patch("wasm/first.wasm"));
            says_nothing(&mut window).await;
            say.send_replace(format!("{START} "));
            assert_eq!(hears(), Heard::Building, "the patch is no news");
            assert!(next(&mut window).await.is_some());
            // One that hears the first patch only now does not take it for the second.
            assert!(front.shared.left_out().has(&patch("/wasm/first.wasm")));
            let second = patch("wasm/second.wasm");
            assert!(!front.shared.left_out().has(&second));
            say.send_replace(second.clone());
            assert_eq!(next(&mut window).await, Some(second));
            assert_eq!(hears(), Heard::Patch);
        });
    }

    /// As `dx` 0.7.10 writes them.
    #[test]
    fn knows_the_words_of_dx() {
        for (said, meaning) in [
            ("\"FullReloadStart\"", Some(Heard::Building)),
            ("\"FullReloadFailed\"", Some(Heard::Failed)),
            (LOAD_AGAIN, Some(Heard::Built)),
            (
                r#"{"HotReload":{"templates":[{}],"assets":["a"],"ms_elapsed":0,"jump_table":null}}"#,
                Some(Heard::Markup),
            ),
            (
                r#"{"HotReload":{"templates":[],"assets":["a"],"ms_elapsed":0,"jump_table":null}}"#,
                Some(Heard::Styles),
            ),
            (
                r#"{"HotReload":{"templates":[],"assets":[],"ms_elapsed":7000,"jump_table":{"map":{}}}}"#,
                Some(Heard::Patch),
            ),
            (
                r#"{"HotReload":{"templates":[{}],"assets":[],"ms_elapsed":0,"jump_table":{"map":{}}}}"#,
                Some(Heard::PatchAgain),
            ),
            (SHUTDOWN, None),
            ("something else", None),
        ] {
            assert_eq!(of_update(said), meaning, "{said}");
        }
    }
}
