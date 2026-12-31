//! One page of the app: a page of the ready-made Chromium that fills a window, and the way between the two.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use http::header::CONTENT_TYPE;
use http::{Request, Response, StatusCode};
use kangentic_browser_pane::{
    Pane, PaneClient, PaneError, PaneEvent, PaneSetup, PermissionKind as Asked, PermissionRequest,
    Place, ProcessFailure, ProcessFailureReason, ProcessKind, ProfileName, Rect, Reply,
    WindowHandle,
};
use kangentic_chromium_pane::{
    AppChromium, OWN_ORIGIN, OwnFile, OwnPage, OwnPageClient, Speaker, Word, origin_of,
};
use tauri_runtime::webview::{PageLoadEvent, PermissionKind, PermissionResponse};
use url::Url;

use crate::calls::{BRIDGE, Call, Kind, answer};

/// Where Tauri says that the page's files are. On Windows it names our own address.
const TAURI_ORIGIN: &str = "tauri://localhost";
/// How long a window waits for its page to close.
const CLOSE_LIMIT: Duration = Duration::from_secs(1);

type Respond = Box<dyn FnOnce(Response<Cow<'static, [u8]>>) + Send>;
/// What Tauri answers on one of its own addresses.
pub type Protocol = Box<dyn Fn(&str, Request<Vec<u8>>, Respond) + Send + Sync>;
type Loads = Box<dyn Fn(Url, PageLoadEvent) + Send>;
type Permits = Box<dyn Fn(PermissionKind) -> PermissionResponse + Send + Sync>;
type Work = Box<dyn FnOnce(&Arc<dyn Pane>) + Send>;
type Hears = Arc<dyn Fn(ProcessFailure) + Send + Sync>;
type HearsFiles = Arc<dyn Fn(Vec<PathBuf>) + Send + Sync>;
/// Who follows what a page does.
type Followers = Arc<Mutex<Vec<Weak<dyn PaneClient>>>>;

/// The Chromium that draws every page, and the profile they have.
static DRAWN_BY: OnceLock<(AppChromium, ProfileName)> = OnceLock::new();
/// See [`keep_drawing`].
static KEEPS_DRAWING: AtomicBool = AtomicBool::new(false);
static PAGES: LazyLock<Mutex<HashMap<String, Arc<Page>>>> = LazyLock::new(Mutex::default);

/// Nothing under these locks can be left half written, so a poisoned one is still good.
fn locked<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Says which Chromium draws the pages. Call it before the first window. Only the first call counts.
pub fn draw_with(chromium: AppChromium, profile: ProfileName) {
    let _ = DRAWN_BY.set((chromium, profile));
}

/// From now on a page draws while nobody can see its window too, for whoever works in it from outside.
pub fn keep_drawing() {
    KEEPS_DRAWING.store(true, Ordering::Relaxed);
}

/// Whether a page draws on under other windows. This is what `KANGENTIC_DRAWS_COVERED` says, and users have none.
pub(crate) fn draws_covered(said: Option<&OsStr>) -> bool {
    said.is_some_and(|said| said == "1")
}

/// Why nobody sees a page.
#[derive(Debug, Default, Clone, Copy)]
struct Unseen {
    is_minimized: bool,
    /// Other windows lie over all of it.
    is_covered: bool,
}

impl Unseen {
    fn may_rest(self, keeps_drawing: bool) -> bool {
        // Nobody has tried it on macOS.
        cfg!(not(target_os = "macos")) && (self.is_minimized || self.is_covered) && !keeps_drawing
    }
}

/// The page in the window with this label. None for a window without one, and once the window is gone.
#[must_use]
pub fn page(label: &str) -> Option<Arc<Page>> {
    locked(&PAGES).get(label).cloned()
}

/// A message of one of Tauri's channels.
#[derive(Debug, Clone, Copy)]
pub enum ChannelBody<'a> {
    Json(&'a str),
    Bytes(&'a [u8]),
}

/// Sends a channel's message straight to the page. For `tauri::Builder::channel_interceptor`, and the answer is the one
/// it wants: whether the message is on its way.
#[must_use]
pub fn send_to_channel(label: &str, callback: u32, index: usize, body: ChannelBody<'_>) -> bool {
    let Some(page) = page(label) else {
        return false;
    };
    // A channel that sent two billion messages would need three weeks at a thousand each second.
    let index = i32::try_from(index).unwrap_or(i32::MAX);
    match body {
        ChannelBody::Json(json) => {
            page.say(Kind::ChannelJson.word(callback, index), true, json.into());
        }
        ChannelBody::Bytes(bytes) => {
            page.say(
                Kind::ChannelBytes.word(callback, index),
                false,
                bytes.into(),
            );
        }
    }
    true
}

/// What Tauri gives a page.
pub struct Parts {
    /// As Tauri says it.
    pub url: String,
    pub scripts: Vec<String>,
    pub background: Option<[u8; 3]>,
    pub files: Protocol,
    pub calls: Protocol,
    pub loads: Option<Loads>,
    pub permits: Option<Permits>,
}

enum Stage {
    /// With what waits for it.
    Opening(Vec<Work>),
    Open(Arc<dyn Pane>),
    Gone,
}

pub struct Page {
    address: String,
    stage: Mutex<Stage>,
    speaker: Arc<Mutex<Option<Speaker>>>,
    failures: Arc<Failures>,
    followers: Followers,
    dragged: Arc<OnceLock<HearsFiles>>,
    unseen: Mutex<Unseen>,
    rests: AtomicBool,
}

/// Who wants to hear that the page's process ended, and what was said before, for one who comes later.
#[derive(Default)]
struct Failures(Mutex<(Vec<Hears>, Vec<ProcessFailure>)>);

impl Failures {
    fn tell(&self, failure: ProcessFailure) {
        let all = {
            let mut known = locked(&self.0);
            if known.0.is_empty() {
                known.1.push(failure);
                return;
            }
            known.0.clone()
        };
        // Without the lock, because one of them may add another.
        for hears in all {
            hears(failure.clone());
        }
    }

    fn add(&self, hears: Hears) {
        let missed = {
            let mut known = locked(&self.0);
            known.0.push(Arc::clone(&hears));
            std::mem::take(&mut known.1)
        };
        for failure in missed {
            hears(failure);
        }
    }
}

/// Where the browser finds a page of Tauri's, and whose calls Tauri takes them for.
fn addresses(url: &str) -> (String, String) {
    match url.strip_prefix(TAURI_ORIGIN) {
        Some(path) => (
            format!("{OWN_ORIGIN}{}", path.trim_start_matches('/')),
            TAURI_ORIGIN.to_owned(),
        ),
        None => (url.to_owned(), origin_of(url).to_owned()),
    }
}

fn wait<T>(reply: Reply<T>, limit: Option<Duration>) -> Result<T, PaneError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build();
    let failed = |message: String| PaneError::Unreadable { message };
    let runtime = runtime.map_err(|error| failed(error.to_string()))?;
    runtime.block_on(async {
        match limit {
            None => reply.await,
            Some(limit) => tokio::time::timeout(limit, reply)
                .await
                .unwrap_or(Err(PaneError::NoAnswer { limit })),
        }
    })
}

impl Page {
    /// Opens a page that fills the window. It is on its way when this returns.
    pub(crate) fn open(
        label: &str,
        window: WindowHandle,
        (width, height): (u32, u32),
        parts: Parts,
    ) -> Arc<Self> {
        let address = parts.url.clone();
        let (url, origin) = addresses(&address);
        let speaker = Arc::default();
        let failures = Arc::<Failures>::default();
        let followers = Followers::default();
        let dragged = Arc::<OnceLock<HearsFiles>>::default();
        let (calls, called) = channel();
        let end = End {
            label: label.to_owned(),
            files: parts.files,
            calls,
            speaker: Arc::clone(&speaker),
            dragged: Arc::clone(&dragged),
        };
        let answers = Answers {
            label: label.to_owned(),
            url: parts.url,
            origin,
            calls: parts.calls,
            loads: parts.loads,
            speaker: Arc::clone(&speaker),
        };
        // A command may wait for the thread of the windows, so none of the browser's own threads runs one.
        thread::spawn(move || answers.give(&called));
        let page = Arc::new(Self {
            address,
            stage: Mutex::new(Stage::Opening(Vec::new())),
            speaker,
            failures: Arc::clone(&failures),
            followers: Arc::clone(&followers),
            dragged,
            unseen: Mutex::default(),
            rests: AtomicBool::new(false),
        });
        locked(&PAGES).insert(label.to_owned(), Arc::clone(&page));
        let setup = PaneSetup {
            place: Place {
                window,
                bounds: filling(width, height),
                is_shown: true,
            },
            client: Arc::new(Client {
                permits: parts.permits,
                failures,
                followers,
            }),
            user_agent: None,
            start_scripts: parts.scripts,
            // The page asks with `confirm` before it follows a link in a terminal.
            shows_dialogs: true,
        };
        let own = OwnPage {
            url,
            bridge: BRIDGE.to_owned(),
            background: parts.background,
            client: Arc::new(end),
        };
        page.make(setup, own);
        page
    }

    fn make(self: &Arc<Self>, setup: PaneSetup, own: OwnPage) {
        let Some((chromium, profile)) = DRAWN_BY.get() else {
            return self.not_opened("no browser draws the app");
        };
        let opened = chromium.open(profile, setup, own);
        let page = Arc::clone(self);
        thread::spawn(move || match wait(opened, None) {
            Ok(pane) => page.opened(&pane),
            Err(error) => page.not_opened(&error.to_string()),
        });
    }

    fn opened(&self, pane: &Arc<dyn Pane>) {
        loop {
            let waiting = {
                let mut stage = locked(&self.stage);
                match &mut *stage {
                    Stage::Opening(waiting) if waiting.is_empty() => {
                        *stage = Stage::Open(Arc::clone(pane));
                        return;
                    }
                    Stage::Opening(waiting) => std::mem::take(waiting),
                    // The last handle goes with this function, and then the pane closes.
                    Stage::Open(_) | Stage::Gone => return,
                }
            };
            for work in waiting {
                work(pane);
            }
        }
    }

    fn not_opened(&self, why: &str) {
        eprintln!("kangentic-app-window: cannot open the page: {why}");
        *locked(&self.stage) = Stage::Gone;
        self.failures.tell(ProcessFailure {
            kind: ProcessKind::Browser,
            reason: ProcessFailureReason::LaunchFailed,
            exit_code: None,
        });
    }

    /// Does something with the page, once it is there. Nothing happens when it is gone.
    pub fn with(&self, work: impl FnOnce(&Arc<dyn Pane>) + Send + 'static) {
        let pane = match &mut *locked(&self.stage) {
            Stage::Opening(waiting) => return waiting.push(Box::new(work)),
            Stage::Open(pane) => Arc::clone(pane),
            Stage::Gone => return,
        };
        work(&pane);
    }

    /// Tells `client` what the page does, for as long as somebody else keeps it. It is asked nothing.
    pub fn follow(&self, client: &Arc<dyn PaneClient>) {
        locked(&self.followers).push(Arc::downgrade(client));
    }

    /// Hears each time that the page's process, or the whole browser, has ended. Also of one before this call.
    pub fn on_failure(&self, hears: impl Fn(ProcessFailure) + Send + Sync + 'static) {
        self.failures.add(Arc::new(hears));
    }

    /// Hears where the files are that somebody drags over the page, each time something comes over it. There are none when it is
    /// no file. The page hears of them after that. Only the first call counts.
    pub fn on_dragged(&self, hears: impl Fn(Vec<PathBuf>) + Send + Sync + 'static) {
        let _ = self.dragged.set(Arc::new(hears));
    }

    /// Where the page is, as Tauri says it.
    pub(crate) fn address(&self) -> String {
        self.address.clone()
    }

    /// Runs a script in the page. One that has not begun yet, or is gone, does not hear it.
    pub fn eval(&self, script: String) {
        self.say(Kind::Script.word(0, 0), true, script.into_bytes());
    }

    fn say(&self, word: Word, is_text: bool, body: Vec<u8>) {
        if let Some(speaker) = &*locked(&self.speaker) {
            speaker.say(word, is_text, body);
        }
    }

    pub(crate) fn fill(&self, width: u32, height: u32) {
        let bounds = filling(width, height);
        // A page that is gone has no size.
        self.with(move |pane| drop(pane.place(bounds)));
    }

    /// The window was minimized, or is back. The page draws nothing in between.
    pub(crate) fn minimized(&self, is_minimized: bool) {
        self.rest(|unseen| unseen.is_minimized = is_minimized);
    }

    /// Other windows cover all of the window, or do not any more. The page draws nothing in between.
    pub(crate) fn covered(&self, is_covered: bool) {
        self.rest(|unseen| unseen.is_covered = is_covered);
    }

    fn rest(&self, change: impl FnOnce(&mut Unseen)) {
        let unseen = {
            let mut unseen = locked(&self.unseen);
            change(&mut unseen);
            *unseen
        };
        let rests = unseen.may_rest(KEEPS_DRAWING.load(Ordering::Relaxed));
        if self.rests.swap(rests, Ordering::Relaxed) != rests {
            // A page that is gone draws nothing.
            self.with(move |pane| drop(pane.rest(rests)));
        }
    }

    /// Closes the page, and says when that is done. A page that hangs does not keep its window.
    pub(crate) fn close(&self, label: &str, done: impl FnOnce() + Send + 'static) {
        locked(&PAGES).remove(label);
        let stage = std::mem::replace(&mut *locked(&self.stage), Stage::Gone);
        let Stage::Open(pane) = stage else {
            return done();
        };
        let closed = pane.close();
        thread::spawn(move || {
            // One that hangs for longer is left behind, so that the window can go.
            let _ = wait(closed, Some(CLOSE_LIMIT));
            done();
        });
    }
}

fn filling(width: u32, height: u32) -> Rect {
    Rect::new(0, 0, width.cast_signed(), height.cast_signed())
}

/// The page's own end, for the browser.
struct End {
    label: String,
    files: Protocol,
    calls: Sender<String>,
    speaker: Arc<Mutex<Option<Speaker>>>,
    dragged: Arc<OnceLock<HearsFiles>>,
}

/// The first word of each load of the page, and the one when it is complete (`bridge.js`).
const BEGINS: &str = "begins";
const LOADED: &str = "loaded";

impl OwnPageClient for End {
    fn file(&self, path: &str) -> Option<OwnFile> {
        let request = Request::get(format!("{TAURI_ORIGIN}{path}")).body(Vec::new());
        let (respond, response) = channel();
        let respond = Box::new(move |response| {
            // Fails only when nobody waits any more.
            let _ = respond.send(response);
        });
        (self.files)(&self.label, request.ok()?, respond);
        let response = response.recv().ok()?;
        if response.status() != StatusCode::OK {
            return None;
        }
        let headers = response.headers().iter();
        let headers = headers.filter_map(|(name, value)| {
            let value = value.to_str().ok()?.to_owned();
            Some((name.to_string(), value))
        });
        let (content, headers): (Vec<_>, Vec<_>) =
            headers.partition(|(name, _)| name == CONTENT_TYPE.as_str());
        Some(OwnFile {
            mime_type: content.into_iter().next()?.1,
            headers,
            bytes: response.into_body().into_owned(),
        })
    }

    fn called(&self, text: &str, speaker: &Speaker) {
        if text == BEGINS {
            *locked(&self.speaker) = Some(speaker.clone());
        }
        // Fails only when the thread that answers has ended, and it ends with this.
        let _ = self.calls.send(text.to_owned());
    }

    fn dragged(&self, files: Vec<PathBuf>) {
        if let Some(hears) = self.dragged.get() {
            hears(files);
        }
    }
}

/// Answers the page's calls, one after the other and in their order.
struct Answers {
    label: String,
    url: String,
    origin: String,
    calls: Protocol,
    loads: Option<Loads>,
    speaker: Arc<Mutex<Option<Speaker>>>,
}

impl Answers {
    fn give(self, called: &Receiver<String>) {
        for text in called {
            match text.as_str() {
                BEGINS => self.load(PageLoadEvent::Started),
                LOADED => self.load(PageLoadEvent::Finished),
                call => self.answer(call),
            }
        }
    }

    fn load(&self, event: PageLoadEvent) {
        if let (Some(loads), Ok(url)) = (&self.loads, Url::parse(&self.url)) {
            loads(url, event);
        }
    }

    fn answer(&self, call: &str) {
        let call = match Call::read(call, &self.origin) {
            Ok(call) => call,
            Err(error) => return eprintln!("kangentic-app-window: not a call: {error}"),
        };
        // A page that was loaded again meanwhile gets the answer of the one before. Tauri gives each call a number by chance, so
        // nothing waits for that one there.
        let Some(speaker) = locked(&self.speaker).clone() else {
            return;
        };
        let functions = call.functions();
        let respond = Box::new(move |response| {
            let (word, is_text, body) = answer(functions, response);
            speaker.say(word, is_text, body);
        });
        (self.calls)(&self.label, call.request, respond);
    }
}

struct Client {
    permits: Option<Permits>,
    failures: Arc<Failures>,
    followers: Followers,
}

impl PaneClient for Client {
    fn event(&self, event: PaneEvent) {
        let mut following = Vec::new();
        locked(&self.followers).retain(|follower| {
            let follower = follower.upgrade();
            let stays = follower.is_some();
            following.extend(follower);
            stays
        });
        // Without the lock, because one of them may ask for the page.
        for follower in following {
            follower.event(event.clone());
        }
        if let PaneEvent::ProcessFailed(failure) = event {
            self.failures.tell(failure);
        }
    }

    fn permission(&self, request: &PermissionRequest) -> bool {
        let Some(kind) = kind_of(request.kind) else {
            return false;
        };
        let permits = self.permits.as_ref();
        match permits.map_or(PermissionResponse::Default, |permits| permits(kind)) {
            PermissionResponse::Allow => true,
            PermissionResponse::Deny => false,
            // What Chromium does without asking.
            PermissionResponse::Default => matches!(
                kind,
                PermissionKind::Autoplay | PermissionKind::AutomaticDownloads
            ),
        }
    }
}

/// None for what no page of the app's asks.
fn kind_of(asked: Asked) -> Option<PermissionKind> {
    Some(match asked {
        Asked::Microphone => PermissionKind::Microphone,
        Asked::Camera => PermissionKind::Camera,
        Asked::Geolocation => PermissionKind::Geolocation,
        Asked::Notifications => PermissionKind::Notifications,
        Asked::OtherSensors => PermissionKind::Sensors,
        Asked::ClipboardRead => PermissionKind::ClipboardRead,
        Asked::MultipleDownloads => PermissionKind::AutomaticDownloads,
        Asked::FileAccess => PermissionKind::FileSystemAccess,
        Asked::Autoplay => PermissionKind::Autoplay,
        Asked::LocalFonts => PermissionKind::LocalFonts,
        Asked::Midi => PermissionKind::Midi,
        Asked::WindowManagement => PermissionKind::WindowManagement,
        Asked::Unknown => PermissionKind::Other,
        Asked::CertificateBox => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_of_tauri_s_is_at_our_address_and_another_stays_where_it_is() {
        for (url, address, origin) in [
            ("tauri://localhost", OWN_ORIGIN, TAURI_ORIGIN),
            (
                "tauri://localhost/index.html?a=1",
                "http://tauri.localhost/index.html?a=1",
                TAURI_ORIGIN,
            ),
            (
                "http://127.0.0.1:8123/?page=2",
                "http://127.0.0.1:8123/?page=2",
                "http://127.0.0.1:8123",
            ),
        ] {
            assert_eq!(addresses(url), (address.to_owned(), origin.to_owned()));
        }
    }

    #[test]
    fn a_page_rests_while_nobody_sees_its_window_unless_somebody_works_in_it() {
        for (is_minimized, is_covered) in [(true, false), (false, true), (true, true)] {
            let unseen = Unseen {
                is_minimized,
                is_covered,
            };
            assert_eq!(unseen.may_rest(false), cfg!(not(target_os = "macos")));
            assert!(!unseen.may_rest(true));
        }
        assert!(!Unseen::default().may_rest(false));
    }

    #[test]
    fn a_page_rests_under_other_windows_unless_a_script_asks_for_more() {
        assert!(!draws_covered(None));
        assert!(!draws_covered(Some(OsStr::new("0"))));
        assert!(draws_covered(Some(OsStr::new("1"))));
    }

    // Nobody has tried it on macOS, and nothing rests there.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_page_that_rests_for_two_reasons_wakes_when_both_are_gone() {
        let page = Page {
            address: String::new(),
            stage: Mutex::new(Stage::Opening(Vec::new())),
            speaker: Arc::default(),
            failures: Arc::default(),
            followers: Arc::default(),
            dragged: Arc::default(),
            unseen: Mutex::default(),
            rests: AtomicBool::new(false),
        };
        // Whether it rests, and how often the browser was told.
        let now = || {
            let told = match &*locked(&page.stage) {
                Stage::Opening(told) => told.len(),
                _ => 0,
            };
            (page.rests.load(Ordering::Relaxed), told)
        };
        page.covered(false);
        assert_eq!(now(), (false, 0));
        page.covered(true);
        assert_eq!(now(), (true, 1));
        page.minimized(true);
        page.covered(false);
        assert_eq!(now(), (true, 1), "it is minimized still");
        page.minimized(false);
        assert_eq!(now(), (false, 2));
    }

    #[test]
    fn a_failure_is_heard_by_who_is_there_and_by_the_first_who_comes_later() {
        let failure = ProcessFailure {
            kind: ProcessKind::Browser,
            reason: ProcessFailureReason::LaunchFailed,
            exit_code: None,
        };
        let failures = Failures::default();
        failures.tell(failure.clone());
        failures.tell(failure.clone());
        let (heard, hears) = channel();
        failures.add(Arc::new(move |failure| heard.send(failure).unwrap()));
        assert_eq!(hears.try_iter().count(), 2);
        failures.tell(failure);
        assert_eq!(hears.try_iter().count(), 1);
        let (heard, hears) = channel::<ProcessFailure>();
        failures.add(Arc::new(move |failure| heard.send(failure).unwrap()));
        assert_eq!(hears.try_iter().count(), 0);
    }

    struct Counts(Mutex<u32>);

    impl PaneClient for Counts {
        fn event(&self, _: PaneEvent) {
            *locked(&self.0) += 1;
        }
    }

    #[test]
    fn whoever_follows_a_page_hears_it_until_nobody_keeps_him() {
        let client = Client {
            permits: None,
            failures: Arc::default(),
            followers: Followers::default(),
        };
        let counts = Arc::new(Counts(Mutex::default()));
        let follower: Arc<dyn PaneClient> = Arc::clone(&counts) as _;
        locked(&client.followers).push(Arc::downgrade(&follower));
        let event = || PaneEvent::NavigationStarted {
            url: OWN_ORIGIN.to_owned(),
        };
        client.event(event());
        assert_eq!(*locked(&counts.0), 1);
        drop(follower);
        client.event(event());
        assert_eq!(*locked(&counts.0), 2, "somebody keeps it still");
        drop(counts);
        client.event(event());
        assert!(locked(&client.followers).is_empty());
    }

    struct Says(PermissionResponse);

    fn is_given(answer: Option<&'static Says>, kind: Asked) -> bool {
        let client = Client {
            permits: answer.map(|says| Box::new(|_| says.0) as Permits),
            failures: Arc::default(),
            followers: Followers::default(),
        };
        client.permission(&PermissionRequest {
            url: OWN_ORIGIN.to_owned(),
            kind,
        })
    }

    #[test]
    fn a_page_gets_what_the_app_says_and_no_certificate() {
        static YES: Says = Says(PermissionResponse::Allow);
        static NO: Says = Says(PermissionResponse::Deny);
        static OWN: Says = Says(PermissionResponse::Default);
        assert!(is_given(Some(&YES), Asked::Microphone));
        assert!(!is_given(Some(&NO), Asked::Microphone));
        assert!(!is_given(Some(&OWN), Asked::Microphone));
        assert!(is_given(Some(&OWN), Asked::Autoplay));
        assert!(!is_given(None, Asked::ClipboardRead));
        assert!(!is_given(Some(&YES), Asked::CertificateBox));
    }
}
