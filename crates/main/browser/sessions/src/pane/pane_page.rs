//! A browser pane as a page that agents drive and the app holds.
//!
//! [`PanePage`] fills the driver's `Page` and this crate's [`GuestPage`] with a `Pane`. What the page asks,
//! may this open and how is that dialog answered, is decided here at once, on the window's thread. What it
//! reports goes through one task in order (`pump`).

mod listeners;
mod load;
mod own_page;
mod pump;

use std::future::ready;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::{
    CommandError, DevTools, DialogResponse, EVENTS, EventListener, FocusedFrame, FrameOptions,
    FrameReply, Host, Page, Reply, Subscription, Surface, WindowState,
};
use kangentic_browser_pane::{
    DialogAnswer, DialogKind, DialogRequest, DownloadRequest, KeyPress, NavigationRequest, Pane,
    PaneClient, PaneError, PaneEvent, PermissionKind, PermissionRequest, PopupRequest,
};
use kangentic_shared_types::BrowserDownloadDoneState;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, sleep, timeout};

use self::listeners::{Listeners, OnDrop};
use self::load::{Asked, follow_load, page_gone};
pub use self::own_page::{OwnWindow, own_page};
pub use self::pump::crash_word;
use self::pump::{Connection, Message};
use crate::pane::downloads::{Download, DownloadWindow};
use crate::pane::guest_policy::GuestPolicy;
use crate::registry::guests::{GuestKind, GuestPage, LoadReply};
use crate::sync::lock;

/// How long a page has for one command. One that hangs never answers, and Electron has no limit. Every tool
/// gives up long before this, so it only frees what still waits.
pub const COMMAND_LIMIT: Duration = Duration::from_secs(120);
/// How long after an agent's middle click a new window counts as the tab that click asked for.
const MIDDLE_CLICK_POPUP: Duration = Duration::from_secs(1);
/// How long after a load failed the browser can still ask where its file goes. An address that is a file fails
/// first, as a lost connection, and the question came up to 228 ms later on a busy computer. A page that closes
/// in between leaves the file to the browser, which puts it in the user's downloads and tells nobody.
const DOWNLOAD_BEGIN_WAIT: Duration = Duration::from_secs(2);

/// The app around one page. Everything but [`PaneApp::window`] runs on the window's thread, so it must not
/// wait. Once the app has closed the page, only [`PaneApp::download_window`] is still asked, for two seconds.
pub trait PaneApp: Send + Sync {
    /// What the pane does, for its toolbar.
    fn event(&self, _event: &PaneEvent) {}

    fn navigation(&self, request: &NavigationRequest) -> bool {
        request.is_web_page()
    }

    /// The page wants a new window. Dropping the request refuses it.
    fn popup(&self, _request: PopupRequest) {}

    /// Whether the app takes this shortcut.
    fn key(&self, _key: &KeyPress) -> bool {
        false
    }

    /// Whether a window of the app shows the page of this pane. An agent can have it out of sight.
    fn has_host(&self) -> bool {
        true
    }

    /// Whether a person sees the page and no agent has it, so that a box of the browser is for them to answer.
    fn person_is_there(&self) -> bool {
        false
    }

    /// The window around the page, from a value the app keeps.
    fn window(&self) -> Option<WindowState>;

    /// The window that shows a download of this page.
    fn download_window(&self) -> Option<Arc<dyn DownloadWindow>>;

    /// An agent begins to drive while the page has the keyboard. The app gives it back to whatever the user
    /// typed in last, so that their keys do not reach the page.
    fn take_keyboard(&self) {}
}

struct OpenConnection {
    number: u64,
    /// Turns true when it ends, for the commands still waiting.
    has_ended: watch::Sender<bool>,
}

/// What the page, its pane and the task between them all read. It holds no pane, which would keep it open.
struct Shared {
    kind: GuestKind,
    app: Arc<dyn PaneApp>,
    policy: Arc<GuestPolicy>,
    is_destroyed: AtomicBool,
    is_gone_told: AtomicBool,
    zoom: Mutex<f64>,
    has_keyboard: AtomicBool,
    is_redirect: AtomicBool,
    /// The page's frames are attached for somebody else. See [`PanePage::keep_frames_from_driver`].
    frames_are_not_the_drivers: AtomicBool,
    connections_made: AtomicUsize,
    connection: Mutex<Option<OpenConnection>>,
    /// How the next dialog is answered. The driver has the same, and hears of a dialog too late to answer.
    dialog: Mutex<DialogResponse>,
    unload_allowed: AtomicUsize,
    middle_click: Mutex<Option<Instant>>,
    downloads: Mutex<Vec<Download>>,
    downloads_running: watch::Sender<usize>,
    /// When a load last failed.
    load_failed: Mutex<Option<Instant>>,
    /// The page is closed, and a file it asked for before that can still begin.
    awaits_download: AtomicBool,
    commits: Arc<Listeners>,
    dom_ready: Arc<Listeners>,
    crashes: Arc<Listeners>,
    gone: Arc<Listeners>,
}

fn target_closed() -> CommandError {
    CommandError::new("target closed while handling command")
}

fn destroyed() -> CommandError {
    CommandError::new("Object has been destroyed")
}

impl Shared {
    fn is_destroyed(&self) -> bool {
        self.is_destroyed.load(Ordering::SeqCst)
    }

    fn is_connected(&self, number: u64) -> bool {
        lock(&self.connection)
            .as_ref()
            .is_some_and(|connection| connection.number == number)
    }

    /// Ends a connection and every command on it. `false` when it had ended before.
    fn end_connection(&self, number: u64) -> bool {
        let ended = lock(&self.connection).take_if(|connection| connection.number == number);
        let Some(ended) = ended else {
            return false;
        };
        // What an agent armed lasts as long as its connection.
        *lock(&self.dialog) = DialogResponse::default();
        ended.has_ended.send_replace(true);
        true
    }

    fn end_download(&self, path: &PathBuf, completed: bool) {
        let ended = {
            let mut downloads = lock(&self.downloads);
            let place = downloads
                .iter()
                .position(|download| download.path() == path);
            place.map(|place| downloads.remove(place))
        };
        if let Some(download) = ended {
            download.finish(if completed {
                BrowserDownloadDoneState::Completed
            } else {
                BrowserDownloadDoneState::Interrupted
            });
        }
        self.count_downloads();
    }

    fn count_downloads(&self) {
        let running = lock(&self.downloads).len();
        self.downloads_running.send_replace(running);
    }
}

/// The pane's own side of the page.
pub(crate) struct PageClient {
    shared: Arc<Shared>,
    messages: UnboundedSender<Message>,
}

impl PaneClient for PageClient {
    fn event(&self, event: PaneEvent) {
        let shared = &self.shared;
        let was_destroyed = shared.is_destroyed();
        match &event {
            PaneEvent::ZoomChanged { factor } => *lock(&shared.zoom) = *factor,
            PaneEvent::Focused => shared.has_keyboard.store(true, Ordering::SeqCst),
            PaneEvent::Blurred => shared.has_keyboard.store(false, Ordering::SeqCst),
            PaneEvent::DownloadProgress {
                path,
                received,
                total,
            } => {
                let download = lock(&shared.downloads)
                    .iter()
                    .find(|download| download.path() == path)
                    .cloned();
                if let Some(download) = download {
                    download.progress(*received, *total);
                }
            }
            PaneEvent::DownloadFinished { path, completed } => {
                shared.end_download(path, *completed)
            }
            PaneEvent::NavigationFinished { error: Some(_), .. } => {
                *lock(&shared.load_failed) = Some(Instant::now())
            }
            PaneEvent::Closed => shared.is_destroyed.store(true, Ordering::SeqCst),
            _ => {}
        }
        if !was_destroyed {
            shared.app.event(&event);
        }
        let is_redirect = shared.is_redirect.load(Ordering::SeqCst);
        // Nobody listens any more once the page is dropped.
        let _ = self.messages.send(Message::Event { event, is_redirect });
    }

    fn navigation(&self, request: &NavigationRequest) -> bool {
        // The event that follows does not say it.
        self.shared
            .is_redirect
            .store(request.is_redirect, Ordering::SeqCst);
        !self.shared.is_destroyed() && self.shared.app.navigation(request)
    }

    fn popup(&self, request: PopupRequest) {
        if self.shared.is_destroyed() {
            return;
        }
        // The browser does not say that a middle click asked for this. The original refuses a tab only while
        // an agent drives, and the user's own middle click still opens a window.
        let is_agents_tab = self.shared.kind == GuestKind::Pane
            && lock(&self.shared.middle_click).is_some_and(|at| at.elapsed() < MIDDLE_CLICK_POPUP);
        if is_agents_tab {
            tracing::warn!("[WINDOW_OPEN] Denied webview background tab during an agent drive");
            return;
        }
        self.shared.app.popup(request);
    }

    fn permission(&self, request: &PermissionRequest) -> bool {
        let shared = &self.shared;
        !shared.is_destroyed()
            && if request.kind == PermissionKind::CertificateBox {
                shared.app.person_is_there()
            } else {
                shared.policy.allows(request.kind)
            }
    }

    fn dialog(&self, request: &DialogRequest) -> DialogAnswer {
        let response = {
            let mut armed = lock(&self.shared.dialog);
            let response = armed.clone();
            if response.once {
                *armed = DialogResponse::default();
            }
            response
        };
        let may_leave = request.kind == DialogKind::BeforeUnload
            && self.shared.unload_allowed.load(Ordering::SeqCst) > 0;
        if response.accept || may_leave {
            DialogAnswer::Accept {
                text: response.prompt_text.unwrap_or_default(),
            }
        } else {
            DialogAnswer::Dismiss
        }
    }

    fn download(&self, request: &DownloadRequest) -> Option<PathBuf> {
        if self.shared.is_destroyed() && !self.shared.awaits_download.load(Ordering::SeqCst) {
            return None;
        }
        let window = self.shared.app.download_window();
        let download = self.shared.policy.download(&request.file_name, window)?;
        let path = download.path().to_owned();
        lock(&self.shared.downloads).push(download);
        self.shared.count_downloads();
        Some(path)
    }

    fn key(&self, key: &KeyPress) -> bool {
        !self.shared.is_destroyed() && self.shared.app.key(key)
    }
}

/// A page before its pane is there.
pub(crate) struct PageParts {
    shared: Arc<Shared>,
    messages: UnboundedSender<Message>,
    runtime: Handle,
}

impl PageParts {
    pub(crate) fn new(
        kind: GuestKind,
        app: Arc<dyn PaneApp>,
        policy: Arc<GuestPolicy>,
        runtime: Handle,
    ) -> Self {
        let shared = Arc::new(Shared {
            kind,
            app,
            policy,
            is_destroyed: AtomicBool::new(false),
            is_gone_told: AtomicBool::new(false),
            zoom: Mutex::new(1.0),
            has_keyboard: AtomicBool::new(false),
            is_redirect: AtomicBool::new(false),
            frames_are_not_the_drivers: AtomicBool::new(false),
            connections_made: AtomicUsize::new(0),
            connection: Mutex::default(),
            dialog: Mutex::default(),
            unload_allowed: AtomicUsize::new(0),
            middle_click: Mutex::default(),
            downloads: Mutex::default(),
            downloads_running: watch::Sender::new(0),
            load_failed: Mutex::default(),
            awaits_download: AtomicBool::new(false),
            commits: Arc::default(),
            dom_ready: Arc::default(),
            crashes: Arc::default(),
            gone: Arc::default(),
        });
        let (messages, waiting) = unbounded_channel();
        runtime.spawn(pump::run(Arc::clone(&shared), waiting));
        Self {
            shared,
            messages,
            runtime,
        }
    }

    pub(crate) fn client(&self) -> Arc<dyn PaneClient> {
        Arc::new(PageClient {
            shared: Arc::clone(&self.shared),
            messages: self.messages.clone(),
        })
    }

    pub(crate) fn with_pane(self, pane: Arc<dyn Pane>) -> PanePage {
        PanePage { parts: self, pane }
    }
}

/// A page in a browser pane. It closes when it is dropped, and [`PanePage::close`] does it sooner.
pub struct PanePage {
    parts: PageParts,
    pane: Arc<dyn Pane>,
}

impl PanePage {
    /// For its place, its toolbar and what else only the app does. Close the page with [`PanePage::close`],
    /// never through this.
    #[must_use]
    pub fn pane(&self) -> &Arc<dyn Pane> {
        &self.pane
    }

    /// The page counts as destroyed when this returns, and closing it again does nothing. A pane takes its
    /// downloads with it, so one that still has some is hidden first, and closes after the last. So is one whose
    /// last load can still turn into a download.
    pub fn close(&self) {
        let shared = &self.parts.shared;
        if shared.is_destroyed() {
            return;
        }
        let is_loading = self.pane.state().is_loading;
        let awaits_download = is_loading
            || lock(&shared.load_failed).is_some_and(|at| at.elapsed() < DOWNLOAD_BEGIN_WAIT);
        // Before the page counts as closed, so that no download in between is refused.
        shared
            .awaits_download
            .store(awaits_download, Ordering::SeqCst);
        if shared.is_destroyed.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.parts.messages.send(Message::Closed);
        let mut running = shared.downloads_running.subscribe();
        if *running.borrow_and_update() == 0 && !awaits_download {
            drop(self.pane.close());
            return;
        }
        drop(self.pane.hide());
        drop(self.pane.set_muted(true));
        if is_loading {
            // A load that is no file yet never becomes one.
            drop(self.pane.stop());
        }
        let (pane, shared) = (Arc::clone(&self.pane), Arc::clone(shared));
        self.parts.runtime.spawn(async move {
            if awaits_download {
                sleep(DOWNLOAD_BEGIN_WAIT).await;
                shared.awaits_download.store(false, Ordering::SeqCst);
            }
            // The pane may close by itself, and it then says of each download that it ended.
            let _ = running.wait_for(|running| *running == 0).await;
            drop(pane.close());
        });
    }

    /// The driver shares the page's connection, and lets go of a frame that it did not ask for. So before this
    /// crate attaches frames itself, the driver stops hearing of them, as in the original, where they never
    /// attach. Only for a page no agent slows down, because a slowed page attaches frames for the driver.
    pub(crate) fn keep_frames_from_driver(&self) {
        let shared = &self.parts.shared;
        shared
            .frames_are_not_the_drivers
            .store(true, Ordering::SeqCst);
    }

    /// Whether the page may go on with a call.
    fn live(&self) -> Result<(), CommandError> {
        if self.parts.shared.is_destroyed() {
            Err(destroyed())
        } else {
            Ok(())
        }
    }

    fn listen_to(
        &self,
        listeners: &Arc<Listeners>,
        listener: Box<dyn Fn() + Send + Sync>,
    ) -> (u64, Subscription) {
        listeners.add(Arc::new(move |_: &str| listener()))
    }
}

impl Drop for PanePage {
    fn drop(&mut self) {
        self.close();
    }
}

fn command_error(error: PaneError) -> CommandError {
    match error {
        PaneError::Closed | PaneError::PageCrashed | PaneError::BrowserCrashed => target_closed(),
        error => CommandError::new(error.to_string()),
    }
}

impl DevTools for PanePage {
    fn send(&self, session: &str, method: &str, params: Option<Value>) -> Reply {
        let shared = &self.parts.shared;
        let has_ended = lock(&shared.connection)
            .as_ref()
            .map(|connection| connection.has_ended.subscribe());
        let Some(mut has_ended) = has_ended else {
            return Box::pin(ready(Err(CommandError::new("No target available"))));
        };
        // `PageClient::dialog` has answered it. A page of the app itself asks nobody here, and waits for this.
        if method == "Page.handleJavaScriptDialog" && shared.kind != GuestKind::OwnWindow {
            return Box::pin(ready(Ok(json!({}))));
        }
        let params = params.unwrap_or_else(|| json!({}));
        if method == "Input.dispatchMouseEvent" && params["button"] == "middle" {
            *lock(&shared.middle_click) = Some(Instant::now());
        }
        let session = (!session.is_empty()).then_some(session);
        let answer = self.pane.send(session, method, params);
        let messages = self.parts.messages.clone();
        Box::pin(async move {
            let answered = async {
                let answer =
                    timeout(COMMAND_LIMIT, answer)
                        .await
                        .unwrap_or(Err(PaneError::NoAnswer {
                            limit: COMMAND_LIMIT,
                        }));
                let (reached, heard) = oneshot::channel();
                if messages.send(Message::Barrier(reached)).is_ok() {
                    let _ = heard.await;
                }
                answer.map_err(command_error)
            };
            tokio::select! {
                biased;
                answer = answered => answer,
                _ = has_ended.wait_for(|has_ended| *has_ended) => Err(target_closed()),
            }
        })
    }

    fn listen(&self, listener: EventListener) -> Result<Subscription, CommandError> {
        self.live()?;
        let shared = Arc::clone(&self.parts.shared);
        let messages = self.parts.messages.clone();
        let number = shared.connections_made.fetch_add(1, Ordering::SeqCst) as u64 + 1;
        *lock(&shared.connection) = Some(OpenConnection {
            number,
            has_ended: watch::Sender::new(false),
        });
        let _ = messages.send(Message::Connect(Connection {
            number,
            listener,
            asked: Some(self.pane.events(&EVENTS)),
            events: None,
        }));
        Ok(Subscription::new(OnDrop(move || {
            shared.end_connection(number);
            let _ = messages.send(Message::Disconnect(number));
        })))
    }
}

/// Neither a page nor the window around it needs help to be drawn: a hidden pane answered every capture in
/// 23 to 29 ms. So the driver's extra pictures end at once.
fn no_frame() -> FrameReply {
    Box::pin(ready(()))
}

impl Surface for PanePage {
    fn is_destroyed(&self) -> bool {
        self.parts.shared.is_destroyed()
    }

    fn window(&self) -> Option<WindowState> {
        self.parts.shared.app.window()
    }

    fn take_frame(&self, _options: FrameOptions) -> FrameReply {
        no_frame()
    }
}

/// The app's window around a pane.
struct PaneHost(Arc<Shared>);

impl Surface for PaneHost {
    fn is_destroyed(&self) -> bool {
        self.0.is_destroyed()
    }

    fn window(&self) -> Option<WindowState> {
        self.0.app.window()
    }

    fn take_frame(&self, _options: FrameOptions) -> FrameReply {
        no_frame()
    }
}

impl Host for PaneHost {
    /// An agent's keys reach only the page they are sent to here, whoever has the keyboard. So there is never
    /// a reason to hold one back.
    fn focused_frame(&self) -> Result<Option<FocusedFrame>, CommandError> {
        Ok(None)
    }
}

impl Page for PanePage {
    fn host(&self) -> Option<Arc<dyn Host>> {
        let shared = &self.parts.shared;
        (shared.kind == GuestKind::Pane && shared.app.has_host())
            .then(|| Arc::new(PaneHost(Arc::clone(shared))) as Arc<dyn Host>)
    }

    fn zoom_factor(&self) -> f64 {
        *lock(&self.parts.shared.zoom)
    }

    fn is_loading_main_frame(&self) -> Result<bool, CommandError> {
        self.live()?;
        Ok(self.pane.state().is_loading)
    }

    fn on_document_commit(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        self.listen_to(&self.parts.shared.commits, listener).1
    }
}

impl GuestPage for PanePage {
    fn url(&self) -> Result<String, CommandError> {
        self.live()?;
        Ok(self.pane.state().url)
    }

    fn is_crashed(&self) -> bool {
        self.pane.state().is_crashed
    }

    fn can_go(&self, is_back: bool) -> bool {
        let state = self.pane.state();
        if is_back {
            state.can_go_back
        } else {
            state.can_go_forward
        }
    }

    fn go(&self, is_back: bool) {
        drop(if is_back {
            self.pane.go_back()
        } else {
            self.pane.go_forward()
        });
    }

    fn set_zoom_factor(&self, factor: f64) {
        // The pane says nothing about a zoom it has already.
        *lock(&self.parts.shared.zoom) = factor;
        drop(self.pane.set_zoom(factor));
    }

    fn load(&self, url: &str) -> LoadReply {
        if self.live().is_err() {
            return Box::pin(ready(Err(page_gone(url))));
        }
        let (steps, waiting) = unbounded_channel();
        // Ahead of the request, so that nothing the page does because of it is missed.
        let _ = self.parts.messages.send(Message::Watch(steps));
        if self.pane.state().is_crashed {
            // There is no page to answer a command.
            let asked = self.pane.navigate(url);
            let asked = async move { asked.await.map(|()| Asked::Loading) };
            return Box::pin(follow_load(url.to_owned(), asked, waiting));
        }
        // Not `Pane::navigate`, which does not know the browser's name for a failure. It has no time limit,
        // because it answers when the server does, and whoever loads a page has a limit of their own.
        let asked = self.pane.send(None, "Page.navigate", json!({ "url": url }));
        let asked = async move { Ok(Asked::read(&asked.await?)) };
        Box::pin(follow_load(url.to_owned(), asked, waiting))
    }

    fn reload(&self) -> Result<(), CommandError> {
        self.live()?;
        drop(self.pane.reload());
        Ok(())
    }

    fn on_dom_ready(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        self.listen_to(&self.parts.shared.dom_ready, listener).1
    }

    fn on_crash(&self, listener: Box<dyn Fn(&str) + Send + Sync>) -> Subscription {
        self.parts.shared.crashes.add(Arc::from(listener)).1
    }

    fn on_gone(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        let shared = &self.parts.shared;
        let (number, listening) = self.listen_to(&shared.gone, listener);
        if shared.is_gone_told.load(Ordering::SeqCst) {
            let _ = self.parts.messages.send(Message::TellGone(number));
        }
        listening
    }

    fn allow_unload(&self) -> Subscription {
        let shared = Arc::clone(&self.parts.shared);
        shared.unload_allowed.fetch_add(1, Ordering::SeqCst);
        Subscription::new(OnDrop(move || {
            shared.unload_allowed.fetch_sub(1, Ordering::SeqCst);
        }))
    }

    fn arm_dialog(&self, response: DialogResponse) {
        *lock(&self.parts.shared.dialog) = response;
    }

    fn give_keyboard_back(&self) {
        let shared = &self.parts.shared;
        if shared.has_keyboard.load(Ordering::SeqCst) && !shared.is_destroyed() {
            shared.app.take_keyboard();
        }
    }
}
