//! The app around the checks: a Tauri window that takes no focus, the panes in it, and the report. This is the rig of
//! `pane_check` in `browser-pane` with the other engine in it. Where it differs, a comment says why.

use std::error::Error;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kangentic_browser_pane::{
    DialogAnswer, DialogRequest, DownloadRequest, KeyPress, NavigationRequest, Pane, PaneClient,
    PaneError, PaneEvent, PaneSetup, PaneSystem, PermissionRequest, Place, PopupRequest,
    ProfileName, Rect, WindowHandle, WindowThread, browser_panes,
};
use kangentic_chromium_pane::{chromium_panes_with, end_with_app};
use kangentic_run_guard::RunGuard;
use serde_json::{Value, json};
use tauri::test::{mock_context, noop_assets};
use tauri::webview::PageLoadEvent;
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::app_window::{AppThread, handle_of, helper_program};
#[cfg(target_os = "linux")]
use crate::certificate;
use crate::pages::Pages;
use crate::{checks, desktop, numbers, own, soak, speed};

pub type Outcome<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

#[cfg(windows)]
use kangentic_browser_pane::AppBrowser;
/// Only WebView2 can draw the app and the panes.
#[cfg(not(windows))]
#[derive(Clone)]
enum AppBrowser {}

#[cfg(windows)]
/// What the app starts its browser with, as far as a page in a pane can tell.
const ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --autoplay-policy=no-user-gesture-required --force-prefers-no-reduced-motion --disable-skia-graphite \
    --disable-component-update --disable-background-networking";

/// How long anything may take that should work.
pub const LIMIT: Duration = Duration::from_secs(20);

pub fn main() -> ExitCode {
    match run_window() {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            println!("could not start: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_window() -> Outcome<i32> {
    let mode = std::env::args().nth(1).unwrap_or_default();
    if ![
        "basics",
        "edges",
        "profiles",
        "overlaps",
        "covered",
        "hang",
        "crash",
        "soak",
        "own",
        "numbers",
        "speed",
        "certificate",
    ]
    .contains(&mode.as_str())
    {
        return Err(
            "name a check: basics, edges, profiles, overlaps, covered, hang, crash, soak, own, numbers, speed or certificate"
                .into(),
        );
    }
    if cfg!(target_os = "macos") && mode == "crash" {
        return Err(
            "the browser is this program on macOS, and would take the checks with it".into(),
        );
    }
    if cfg!(not(target_os = "linux")) && mode == "certificate" {
        return Err(
            "only Linux has a store for certificates that a check can make for itself".into(),
        );
    }
    let folder = tempfile::tempdir()?.keep();
    let code = run_app(&mode, RunGuard::new(&folder)?.data_dir());
    // The browser holds its files for a moment after its last page closed.
    let until = Instant::now() + LIMIT;
    while std::fs::remove_dir_all(&folder).is_err() && folder.exists() {
        if Instant::now() > until {
            println!("left behind: {}", folder.display());
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }
    code
}

fn run_app(mode: &str, folder: &Path) -> Outcome<i32> {
    let pages = Pages::start()?;
    let address = pages.here("/app").parse()?;
    let (mode, app_folder, folder) = (mode.to_owned(), folder.join("app"), folder.to_owned());
    let app = tauri::Builder::default()
        .setup(move |app| {
            let has_started = AtomicBool::new(false);
            let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(address));
            #[cfg(windows)]
            let (builder, browser) = if has_word("in-app") {
                let browser = AppBrowser::start(&app_folder, ARGUMENTS)?;
                let environment = browser.environment(&AppThread(app.handle().clone()))?;
                (builder.with_environment(environment), Some(browser))
            } else {
                (builder, None)
            };
            #[cfg(not(windows))]
            let browser = None;
            builder
                .title("Browser pane check, closes itself")
                .inner_size(960.0, 640.0)
                .position(40.0, 40.0)
                // Only on macOS, where nobody else uses the computer meanwhile and no page has the keyboard else.
                .focused(cfg!(target_os = "macos"))
                // Not even a click, or another program closing, brings it to the front.
                .focusable(cfg!(target_os = "macos"))
                .data_directory(app_folder)
                .on_page_load(move |window, load| {
                    if load.event() == PageLoadEvent::Finished
                        && !has_started.swap(true, Ordering::SeqCst)
                    {
                        let (mode, folder, browser) =
                            (mode.clone(), folder.clone(), browser.clone());
                        thread::spawn(move || run_checks(&mode, window, pages, folder, browser));
                    }
                })
                .build()?;
            Ok(())
        })
        .build(mock_context(noop_assets()))?;
    Ok(app.run_return(|_, event| {
        if matches!(event, RunEvent::Exit) {
            end_with_app();
        }
    }))
}

fn run_checks(
    mode: &str,
    window: WebviewWindow,
    pages: Pages,
    folder: PathBuf,
    browser: Option<AppBrowser>,
) {
    let app = window.app_handle().clone();
    let last = window.clone();
    // Whatever happens, the window has to go.
    let failed = match catch_unwind(AssertUnwindSafe(|| {
        check(mode, window, pages, folder, browser)
    })) {
        Ok(Ok(failed)) => failed,
        Ok(Err(error)) => {
            println!("FAILED  stopped early: {error}");
            1
        }
        Err(_) => {
            println!("FAILED  the check itself panicked");
            1
        }
    };
    println!(
        "{}",
        if failed == 0 {
            "every check passed"
        } else {
            "a check failed"
        }
    );
    // The app's own browser lets go of its files once its window is gone.
    let _ = last.destroy();
    app.exit(i32::from(failed != 0));
}

fn check(
    mode: &str,
    window: WebviewWindow,
    pages: Pages,
    folder: PathBuf,
    browser: Option<AppBrowser>,
) -> Outcome<u32> {
    let top = handle_of(&window)?;
    #[cfg(target_os = "macos")]
    desktop::start(&window)?;
    let was_in_front = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&was_in_front);
    let app = window.app_handle().clone();
    thread::spawn(move || {
        while !desktop::is_in_front() {
            thread::sleep(Duration::from_millis(5));
        }
        // Give the keyboard back at once. The last line printed says which step did it.
        println!("FAILED  this app came to the front");
        seen.store(true, Ordering::SeqCst);
        app.exit(1);
    });
    let thread: Arc<dyn WindowThread> = Arc::new(AppThread(window.app_handle().clone()));
    let helper = helper_program()?;
    let is_webview2 = has_word("webview2");
    #[cfg(windows)]
    let of_the_app = browser.map(|browser| browser.panes(Arc::clone(&thread)));
    #[cfg(not(windows))]
    let of_the_app = browser.map(|browser| match browser {});
    let panes = if let Some(panes) = of_the_app.filter(|_| is_webview2) {
        panes
    } else if is_webview2 {
        browser_panes(thread, folder.join("panes"))
    } else {
        chromium_panes_with(thread, folder.join("panes"), helper, false)
    };
    let rig = Rig {
        panes,
        window,
        top,
        pages,
        folder,
        failed: AtomicU32::new(0),
    };
    let engine = if is_webview2 {
        "WebView2"
    } else {
        "the app's own Chromium"
    };
    println!("{mode}, {engine}");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let outcome = runtime.block_on(async {
        // A page nobody sees, so the browser runs already.
        let warm = match has_word("warm") {
            true => Some(rig.create("kng-warm", Rect::new(0, 0, 10, 10)).await?),
            false => None,
        };
        pause(if warm.is_some() { 3000 } else { 0 }).await;
        let outcome = match mode {
            "basics" => checks::basics(&rig).await,
            "edges" => checks::edges(&rig).await,
            "profiles" => checks::profiles(&rig).await,
            "overlaps" => checks::overlaps(&rig).await,
            "covered" => checks::covered(&rig).await,
            "hang" => checks::hang(&rig).await,
            "crash" => checks::crash(&rig).await,
            "own" => own::run(&rig).await,
            #[cfg(target_os = "linux")]
            "certificate" => certificate::run(&rig).await,
            "numbers" => numbers::run(&rig).await,
            "speed" => speed::run(&rig).await,
            _ => soak::run(&rig).await,
        };
        drop(warm);
        let (ended, time) = timed(tokio::time::timeout(LIMIT, rig.panes.shut_down())).await;
        ended??;
        rig.note("milliseconds to shut the panes down", format!("{time:.0}"));
        outcome
    });
    rig.check(
        "the app never took the user's keyboard",
        !was_in_front.load(Ordering::SeqCst),
        "",
    );
    outcome?;
    Ok(rig.failed.load(Ordering::SeqCst))
}

/// Whether the command line has this word after the mode.
fn has_word(word: &str) -> bool {
    std::env::args().skip(2).any(|argument| argument == word)
}

pub struct Rig {
    pub panes: Arc<dyn PaneSystem>,
    pub window: WebviewWindow,
    pub top: WindowHandle,
    pub pages: Pages,
    pub folder: PathBuf,
    failed: AtomicU32,
}

impl Rig {
    /// Whether the panes are in the browser that draws the window. It does not end before the window.
    pub fn is_shared(&self) -> bool {
        has_word("in-app")
    }

    pub fn check(&self, what: &str, passed: bool, detail: impl std::fmt::Display) {
        if let Some((_, why)) = own::DIFFERS
            .iter()
            .find(|(name, _)| *name == what && !passed)
        {
            return println!("differs {what}: {why}  {detail}");
        }
        if !passed {
            self.failed.fetch_add(1, Ordering::SeqCst);
        }
        println!(
            "{}  {what}  {detail}",
            if passed { "ok    " } else { "FAILED" }
        );
    }

    /// Something measured, with no right answer.
    pub fn note(&self, what: &str, detail: impl std::fmt::Display) {
        println!("note    {what}: {detail}");
    }

    pub fn setup(&self, bounds: Rect, client: &Arc<Watcher>) -> PaneSetup {
        PaneSetup {
            place: Place {
                window: self.top,
                bounds,
                is_shown: true,
            },
            client: Arc::<Watcher>::clone(client),
            user_agent: None,
            start_scripts: Vec::new(),
            shows_dialogs: false,
        }
    }

    pub async fn create(&self, profile: &str, bounds: Rect) -> Outcome<Tab> {
        self.create_with(profile, bounds, Watcher::default()).await
    }

    pub async fn create_with(&self, profile: &str, bounds: Rect, client: Watcher) -> Outcome<Tab> {
        let client = Arc::new(client);
        let profile = ProfileName::from_jar(profile)?;
        let created = self.panes.create(&profile, self.setup(bounds, &client));
        let pane = tokio::time::timeout(LIMIT, created).await??;
        let pane = Arc::new(own::Renamed(pane));
        Ok(Tab { pane, client })
    }

    /// Create a pane and open one of the test pages in it.
    pub async fn open(&self, profile: &str, bounds: Rect, path: &str) -> Outcome<Tab> {
        let tab = self.create(profile, bounds).await?;
        tab.go(&self.pages.here(path)).await?;
        Ok(tab)
    }
}

pub type Hook = Box<dyn FnMut(&PaneEvent) + Send>;

/// A pane's client that remembers what it heard.
#[derive(Default)]
pub struct Watcher {
    pub events: Mutex<Vec<PaneEvent>>,
    pub popups: Mutex<Vec<PopupRequest>>,
    pub keys: Mutex<Vec<KeyPress>>,
    pub permissions: Mutex<Vec<PermissionRequest>>,
    /// Popups are kept for the check to open, not refused.
    pub keeps_popups: AtomicBool,
    pub dialogs: Mutex<Vec<DialogRequest>>,
    pub takes_keys: bool,
    pub accepts_dialogs: bool,
    pub allows_permissions: bool,
    /// Runs inside the callback for each event.
    pub on_event: Mutex<Option<Hook>>,
    pub opens_any_address: bool,
    pub downloads_to: Option<PathBuf>,
}

pub fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PaneClient for Watcher {
    fn event(&self, event: PaneEvent) {
        if let Some(hook) = &mut *lock(&self.on_event) {
            hook(&event);
        }
        lock(&self.events).push(event);
    }

    fn navigation(&self, request: &NavigationRequest) -> bool {
        self.opens_any_address || request.is_web_page()
    }

    fn popup(&self, request: PopupRequest) {
        if self.keeps_popups.load(Ordering::SeqCst) {
            lock(&self.popups).push(request);
        }
    }

    fn permission(&self, request: &PermissionRequest) -> bool {
        lock(&self.permissions).push(request.clone());
        self.allows_permissions
    }

    fn dialog(&self, request: &DialogRequest) -> DialogAnswer {
        lock(&self.dialogs).push(request.clone());
        if self.accepts_dialogs {
            DialogAnswer::Accept {
                text: "typed".to_owned(),
            }
        } else {
            DialogAnswer::Dismiss
        }
    }

    fn download(&self, request: &DownloadRequest) -> Option<PathBuf> {
        self.downloads_to
            .as_ref()
            .map(|folder| folder.join(&request.file_name))
    }

    fn key(&self, key: &KeyPress) -> bool {
        lock(&self.keys).push(*key);
        self.takes_keys
    }
}

impl Watcher {
    pub fn heard(&self) -> usize {
        lock(&self.events).len()
    }

    /// Wait for an event that came after the first `from`.
    pub async fn wait(
        &self,
        from: usize,
        limit: Duration,
        is_it: impl Fn(&PaneEvent) -> bool,
    ) -> Option<PaneEvent> {
        until(limit, || {
            lock(&self.events)
                .iter()
                .skip(from)
                .find(|event| is_it(event))
                .cloned()
        })
        .await
    }
}

/// Ask again every few milliseconds until there is an answer.
pub async fn until<T>(limit: Duration, mut ask: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + limit;
    loop {
        if let Some(answer) = ask() {
            return Some(answer);
        }
        if Instant::now() > end {
            return None;
        }
        pause(5).await;
    }
}

pub async fn pause(milliseconds: u64) {
    tokio::time::sleep(Duration::from_millis(milliseconds)).await;
}

pub struct Tab {
    pub pane: Arc<dyn Pane>,
    pub client: Arc<Watcher>,
}

impl Tab {
    /// Open an address and wait until it has loaded.
    pub async fn go(&self, url: &str) -> Outcome {
        self.go_within(url, LIMIT).await
    }

    pub async fn go_within(&self, url: &str, limit: Duration) -> Outcome {
        let from = self.client.heard();
        self.pane.navigate(url).await?;
        self.loaded(from, limit).await
    }

    /// Wait for the page that started to load after the first `from` events.
    pub async fn loaded(&self, from: usize, limit: Duration) -> Outcome {
        let finished = |event: &PaneEvent| matches!(event, PaneEvent::NavigationFinished { .. });
        match self.client.wait(from, limit, finished).await {
            Some(PaneEvent::NavigationFinished { error: None, .. }) => Ok(()),
            Some(event) => {
                let before = lock(&self.client.events);
                let before = &before[before.len().saturating_sub(12)..];
                Err(format!("the page did not load: {event:?}, after {before:?}").into())
            }
            None => Err("the page did not load in time".into()),
        }
    }

    pub async fn send(&self, session: Option<&str>, method: &str, params: Value) -> Outcome<Value> {
        let what = format!("{method} {params}");
        let answer = self.pane.send(session, method, params);
        let answer = tokio::time::timeout(Duration::from_secs(5), answer).await;
        Ok(answer.map_err(|_| format!("no answer in 5 s: {what}"))??)
    }

    pub async fn eval(&self, code: &str) -> Outcome<Value> {
        self.eval_in(None, code).await
    }

    pub async fn eval_in(&self, session: Option<&str>, code: &str) -> Outcome<Value> {
        let answer = self
            .send(session, "Runtime.evaluate", evaluate(code))
            .await?;
        Ok(answer["result"]["value"].clone())
    }

    /// Start a command that will never answer by itself.
    pub fn send_and_wait_for_ever(&self) -> tokio::task::JoinHandle<Result<Value, PaneError>> {
        let answer = self
            .pane
            .send(None, "Runtime.evaluate", evaluate("new Promise(() => {})"));
        tokio::spawn(answer)
    }

    pub async fn click(&self, x: i32, y: i32, button: &str) -> Outcome {
        for kind in ["mousePressed", "mouseReleased"] {
            let params = json!({"type": kind, "x": x, "y": y, "button": button, "clickCount": 1});
            self.send(None, "Input.dispatchMouseEvent", params).await?;
        }
        Ok(())
    }
}

pub fn evaluate(code: &str) -> Value {
    json!({"expression": code, "returnByValue": true, "awaitPromise": true, "userGesture": true})
}

/// Run something and say how many milliseconds it took.
pub async fn timed<T>(work: impl Future<Output = T>) -> (T, f64) {
    let started = Instant::now();
    let answer = work.await;
    (answer, started.elapsed().as_secs_f64() * 1000.0)
}
