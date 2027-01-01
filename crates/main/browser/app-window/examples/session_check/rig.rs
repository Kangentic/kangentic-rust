//! What every check has: the window with its pages, and everything a page asks of the app. `page_check` uses it too.

use std::error::Error;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use kangentic_browser_cdp::{CpuSpeedLimit, HostGapMark, Machine, ShotFolder, WindowState};
use kangentic_browser_pane::{PaneEvent, PaneSystem, Place, PopupRequest, Rect};
use kangentic_browser_sessions::cookies::pane_jars::PaneCookieJars;
use kangentic_browser_sessions::pane::downloads::{DownloadDisk, DownloadWindow};
use kangentic_browser_sessions::pane::guest_policy::GuestPolicy;
use kangentic_browser_sessions::pane::pane_page::{PaneApp, PanePage};
use kangentic_browser_sessions::pane::pane_pages::{
    HiddenPageHost, HiddenPlace, PageRequest, PanePages,
};
use kangentic_browser_sessions::registry::guests::{Guest, GuestKind, GuestPage, Guests};
use kangentic_chromium_pane::end_with_app;
use kangentic_shared_types::{BrowserDownloadDone, BrowserDownloadDoneState};
use serde_json::{Value, json};
use tauri::test::{mock_context, noop_assets};
use tauri::webview::PageLoadEvent;
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tokio::runtime::Handle;

use crate::app_window::{RunFolder, WebviewWindow, Wry, handle_of, start_browser};
use crate::checks;
use crate::pages::Pages;

pub type Outcome<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

/// How long anything may take that should work.
const LIMIT: Duration = Duration::from_secs(15);
/// The cookie jar of the pages the checks open in the window.
pub const JAR: &str = "kng-p1-terminals";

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
    let Some(folder) = RunFolder::new()? else {
        return Ok(0);
    };
    run_app(&folder.data()?)
}

fn run_app(folder: &Path) -> Outcome<i32> {
    let pages = Pages::start()?;
    let (address, folder) = (pages.at("/app").parse()?, folder.to_owned());
    let app = tauri::Builder::<Wry>::new()
        .setup(move |app| {
            let has_started = AtomicBool::new(false);
            // The profile is written before the browser reads it.
            let strays = keep_strays(&folder).map_err(|error| error.to_string())?;
            let panes =
                start_browser(app, folder.join("panes")).map_err(|error| error.to_string())?;
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(address))
                .title("Browser session check, closes itself")
                .inner_size(640.0, 420.0)
                .position(40.0, 40.0)
                .focused(false)
                // Not even a click brings it to the front.
                .focusable(false)
                .data_directory(folder.join("app"))
                .on_page_load(move |window, load| {
                    if load.event() == PageLoadEvent::Finished
                        && !has_started.swap(true, Ordering::SeqCst)
                    {
                        let (folder, strays, panes) =
                            (folder.clone(), strays.clone(), Arc::clone(&panes));
                        thread::spawn(move || run_checks(window, pages, folder, strays, panes));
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
    window: WebviewWindow,
    pages: Pages,
    folder: PathBuf,
    strays: PathBuf,
    panes: Arc<dyn PaneSystem>,
) {
    let app = window.app_handle().clone();
    let last = window.clone();
    // Whatever happens, the window has to go.
    let failed = match catch_unwind(AssertUnwindSafe(|| {
        check(window, pages, folder, strays, panes)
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
    let _ = last.destroy();
    app.exit(i32::from(failed != 0));
}

fn check(
    window: WebviewWindow,
    pages: Pages,
    folder: PathBuf,
    strays: PathBuf,
    panes: Arc<dyn PaneSystem>,
) -> Outcome<u32> {
    let place = HiddenPlace {
        window: handle_of(&window)?,
        scale_factor: window.scale_factor()?,
    };
    let downloads = folder.join("downloads");
    std::fs::create_dir_all(&downloads)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let policy = GuestPolicy {
        is_permission_allowed: Box::new(|_| false),
        disk: Arc::new(Disk(downloads.clone())),
    };
    let app = Arc::new(App {
        place,
        done: Arc::default(),
        failed_loads: AtomicUsize::new(0),
        load_failed_at: Mutex::default(),
        longest_wait: Mutex::default(),
        popups: AtomicUsize::new(0),
    });
    let rig = Rig {
        sessions: Arc::new(PanePages::new(
            Arc::clone(&panes),
            Arc::new(policy),
            runtime.handle().clone(),
        )),
        guests: Guests::new(Arc::new(Computer), runtime.handle().clone()),
        app,
        pages,
        downloads,
        strays,
        folder,
        failed: AtomicU32::new(0),
    };
    let outcome = runtime.block_on(async {
        let outcome = checks::run(&rig).await;
        tokio::time::timeout(LIMIT, panes.shut_down()).await??;
        outcome
    });
    outcome?;
    Ok(rig.failed.load(Ordering::SeqCst))
}

fn settings_file(folder: &Path) -> PathBuf {
    folder.join(format!("panes/WV2Profile_{JAR}/Preferences"))
}

/// The browser saves nothing to a path with the prefix that resolving one adds.
fn plain(path: &Path) -> String {
    path.to_string_lossy().replace(r"\\?\", "")
}

/// A file the app is not asked about goes to the browser's own downloads folder, which is the user's. So the
/// profile is told of another one before the browser first opens it. It has the file that `checks` looks for at the
/// end.
fn keep_strays(folder: &Path) -> Outcome<PathBuf> {
    let strays = folder.join("strays");
    std::fs::create_dir_all(&strays)?;
    std::fs::write(strays.join("session-check.txt"), "")?;
    let settings = settings_file(folder);
    std::fs::create_dir_all(settings.parent().ok_or("no folder for the profile")?)?;
    let preferences = json!({ "download": { "default_directory": plain(&strays) } });
    std::fs::write(settings, preferences.to_string())?;
    Ok(strays)
}

pub struct Computer;

impl Machine for Computer {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
    fn cpu_speed_limit(&self) -> CpuSpeedLimit {
        CpuSpeedLimit::Unknown
    }
    fn host_gap_mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }
    fn shot_folder(&self) -> Option<ShotFolder> {
        None
    }
}

struct Disk(PathBuf);

impl DownloadDisk for Disk {
    fn downloads_folder(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }
}

#[derive(Default)]
pub struct Done {
    states: Mutex<Vec<BrowserDownloadDoneState>>,
    is_running: AtomicBool,
}

impl Done {
    pub fn all(&self) -> Vec<BrowserDownloadDoneState> {
        self.states
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn is_running(&self) -> bool {
        self.is_running.load(Ordering::SeqCst)
    }
}

impl DownloadWindow for Done {
    fn is_destroyed(&self) -> bool {
        false
    }
    fn set_progress_bar(&self, progress: f64) {
        self.is_running.store(progress >= 0.0, Ordering::SeqCst);
    }
    fn download_done(&self, done: BrowserDownloadDone) {
        self.states
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(done.state);
    }
}

pub struct App {
    place: HiddenPlace,
    pub done: Arc<Done>,
    /// How many loads failed, as one does that is a download.
    pub failed_loads: AtomicUsize,
    load_failed_at: Mutex<Option<Instant>>,
    /// The longest the browser took from there until it asked where the file goes.
    pub longest_wait: Mutex<Duration>,
    /// How many new windows a page asked for.
    pub popups: AtomicUsize,
}

impl PaneApp for App {
    fn event(&self, event: &PaneEvent) {
        if let PaneEvent::NavigationFinished { error: Some(_), .. } = event {
            *self
                .load_failed_at
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
            self.failed_loads.fetch_add(1, Ordering::SeqCst);
        }
    }
    fn popup(&self, _request: PopupRequest) {
        self.popups.fetch_add(1, Ordering::SeqCst);
    }
    fn window(&self) -> Option<WindowState> {
        Some(WindowState {
            minimized: false,
            visible: true,
        })
    }
    fn download_window(&self) -> Option<Arc<dyn DownloadWindow>> {
        let load_failed_at = *self
            .load_failed_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = load_failed_at {
            let mut longest = self
                .longest_wait
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *longest = longest.max(at.elapsed());
        }
        Some(Arc::clone(&self.done) as Arc<dyn DownloadWindow>)
    }
}

impl HiddenPageHost for App {
    fn place(&self) -> Option<HiddenPlace> {
        Some(self.place)
    }
    fn popup(&self, _request: PopupRequest) {}
    fn page_failed(&self, _failure: &kangentic_browser_pane::ProcessFailure, _url: &str) {}
}

pub struct Rig {
    pub sessions: Arc<PanePages>,
    guests: Guests,
    pub app: Arc<App>,
    pub pages: Pages,
    pub downloads: PathBuf,
    /// Where the browser puts a file that the app was not asked about.
    pub strays: PathBuf,
    folder: PathBuf,
    failed: AtomicU32,
}

impl Rig {
    pub fn check(&self, what: &str, passed: bool, detail: impl std::fmt::Debug) {
        if !passed {
            self.failed.fetch_add(1, Ordering::SeqCst);
        }
        println!(
            "{}  {what}  {detail:?}",
            if passed { "ok    " } else { "FAILED" }
        );
    }

    /// No file came to where a person's own are. The settings say so too: without that an empty folder shows nothing.
    pub async fn own_downloads(&self) -> Outcome {
        let own_folder = std::env::home_dir()
            .unwrap_or_default()
            .join("Downloads/session-check.txt");
        self.check(
            "nothing came into the user's own downloads",
            !own_folder.exists(),
            "",
        );
        let mut kept = Value::Null;
        // Chromium writes them some 10 s after a change, and puts a new file in the place of the old one.
        let is_written = until(|| {
            let settings = std::fs::read(settings_file(&self.folder)).ok();
            settings
                .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
                .is_some_and(|settings| settings["profile"].is_object())
        })
        .await;
        if is_written {
            kept = serde_json::from_slice(&std::fs::read(settings_file(&self.folder))?)?;
        }
        let folder = &kept["download"]["default_directory"];
        self.check(
            "the browser's own downloads folder is the one of this check",
            *folder == json!(plain(&self.strays)),
            folder,
        );
        Ok(())
    }

    pub fn host(&self) -> Arc<dyn HiddenPageHost> {
        Arc::clone(&self.app) as Arc<dyn HiddenPageHost>
    }

    pub fn jars(&self) -> PaneCookieJars {
        PaneCookieJars::new(Arc::clone(&self.sessions), self.host())
    }

    pub async fn open(&self) -> Outcome<Arc<PanePage>> {
        self.open_in(&format!("persist:{JAR}")).await
    }

    pub async fn open_in(&self, jar: &str) -> Outcome<Arc<PanePage>> {
        let request = PageRequest {
            jar: jar.to_owned(),
            place: Place {
                window: self.app.place.window,
                bounds: Rect::new(20, 20, 400, 300),
                is_shown: true,
            },
            app: Arc::clone(&self.app) as Arc<dyn PaneApp>,
        };
        Ok(within(self.sessions.open(request)).await??)
    }

    /// The page as the driver has it, with an agent connected.
    pub async fn drive(&self, page: Arc<dyn GuestPage>) -> Outcome<Arc<Guest>> {
        let guest = self.guests.add(GuestKind::Pane, "jar", page);
        if !guest.driver.attach() {
            return Err("the driver did not connect".into());
        }
        // Answered after `Page.enable`, which it was sent behind.
        eval(&guest, "1").await?;
        Ok(guest)
    }
}

pub async fn within<T>(work: impl Future<Output = T>) -> Outcome<T> {
    Ok(tokio::time::timeout(LIMIT, work).await?)
}

pub async fn eval(guest: &Guest, code: &str) -> Outcome<Value> {
    let params = json!({ "expression": code, "returnByValue": true, "awaitPromise": true, "userGesture": true });
    let answer = within(guest.page.send("", "Runtime.evaluate", Some(params))).await??;
    Ok(answer["result"]["value"].clone())
}

/// Asks again until it is so.
pub async fn until(is_so: impl Fn() -> bool) -> bool {
    let end = Instant::now() + LIMIT;
    while !is_so() {
        if Instant::now() > end {
            return false;
        }
        pause(20).await;
    }
    true
}

pub async fn pause(milliseconds: u64) {
    debug_assert!(Handle::try_current().is_ok());
    tokio::time::sleep(Duration::from_millis(milliseconds)).await;
}
