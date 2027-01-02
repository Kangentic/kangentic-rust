//! The app's browser behind the pages an artifact is copied and pictured from, and an agent's own browser, with a
//! page that a test scripts and no window.

use std::future::ready;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use jiff::Timestamp;
use kangentic_app_traits::PartError;
use kangentic_artifacts::originals::pane::CallerBrowser;
use kangentic_artifacts::page::browser::{AgentBrowser, HiddenPages};
use kangentic_artifacts::page::live_page::{
    PageFiles, PageWork, SnapshotPage, SnapshotPages, SnapshotRequest, SnapshotWork, StillPage,
    StillPages, StillWork,
};
use kangentic_artifacts::pictures::picture_size::PictureSize;
use kangentic_browser_cdp::{
    CommandError, CpuSpeedLimit, DevTools, DialogResponse, EventListener, FrameOptions, FrameReply,
    Host, HostGapMark, Machine, Page, Reply, ShotFolder, Subscription, Surface, WindowState,
};
use kangentic_browser_sessions::cookies::jar_seeder::{CookieJars, JarSeeder};
use kangentic_browser_sessions::cookies::{Cookie, CookieDetails, CookieJar, JarReply};
use kangentic_browser_sessions::drive::agent_input::AgentInputSignal;
use kangentic_browser_sessions::drive::drive_failures::FailureSources;
use kangentic_browser_sessions::drive::drive_queue::GuestDriveQueues;
use kangentic_browser_sessions::drive::pane_driver::{
    DriveTier, PaneDriver, PaneDriverParts, USERS_PAGE_NOTE,
};
use kangentic_browser_sessions::drive::passkeys::{PasskeyGuard, PasskeyGuardParts};
use kangentic_browser_sessions::host::display_server::DisplayServer;
use kangentic_browser_sessions::host::machine_state::WakeClock;
use kangentic_browser_sessions::host::outside::{HandledFailure, HostGap, HostSchedule, Reports};
use kangentic_browser_sessions::lanes::design_browser::DesignBrowser;
use kangentic_browser_sessions::lanes::hidden_pages::{
    FailedFrame, HiddenPage, HiddenPageReply, HiddenPageRequest, HiddenPages as Windows,
};
use kangentic_browser_sessions::lanes::{LaneManager, LaneManagerParts};
use kangentic_browser_sessions::pane::pane_opener::{
    BrowserOverrides, CurrentProject, OpenerHost, PaneCaller, PaneOpener, PaneOpenerParts,
    ServedBuild,
};
use kangentic_browser_sessions::pane::pane_reasons::PaneReasons;
use kangentic_browser_sessions::pane::pop_out::{PopOutOwner, PopOutWindow, PopOutWindows};
use kangentic_browser_sessions::registry::guest_stores::{
    GuestCrashes, GuestId, ThrottleOwners, ViewportOverrides, ViewportSize,
};
use kangentic_browser_sessions::registry::guests::{
    GuestKind, GuestOwner, GuestPage, Guests, LoadReply,
};
use kangentic_browser_sessions::registry::state_files::{BrowserUrlStore, StateFiles};
use kangentic_browser_sessions::registry::{PaneRegistry, RegisterSurface};
use kangentic_shared_domain::browser::design_agent_browser_owner;
use kangentic_shared_domain::browser::{
    ResolvedBrowserAutomationConfig, resolve_browser_automation_config,
};
use kangentic_shared_types::BrowserPaneOpenPurpose;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use super::support::NOW_MS;

const ADDRESS: &str = "http://localhost:3000/";
const REFUSED_TOOLS: &str = "The page refused its developer tools";

fn one_red_pixel() -> String {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255, 0, 0, 255]).unwrap();
    writer.finish().unwrap();
    BASE64_STANDARD.encode(bytes)
}

type FrameListener = Box<dyn Fn(FailedFrame<'_>) + Send + Sync>;

/// What the one page does, and what was asked of it.
#[derive(Default)]
struct PageSays {
    refuses_tools: AtomicBool,
    fails_to_load: AtomicBool,
    is_closed: AtomicBool,
    /// A command that the page turns down.
    refused: Mutex<Option<&'static str>>,
    /// Each command with its parameters.
    asked: Mutex<Vec<(String, Option<Value>)>>,
    sizes: Mutex<Vec<(f64, f64)>>,
    frame_listener: Mutex<Option<FrameListener>>,
}

impl PageSays {
    /// The parameters of the first command of this name.
    fn asked(&self, method: &str) -> Option<Value> {
        let asked = self.asked.lock().unwrap();
        let (_, params) = asked.iter().find(|(name, _)| name == method)?;
        params.clone()
    }
}

#[derive(Clone, Default)]
struct FakePage(Arc<PageSays>);

impl DevTools for FakePage {
    fn send(&self, _session: &str, method: &str, params: Option<Value>) -> Reply {
        let asked = (method.to_owned(), params);
        self.0.asked.lock().unwrap().push(asked);
        let answer = if *self.0.refused.lock().unwrap() == Some(method) {
            Err(CommandError::new("No."))
        } else {
            Ok(match method {
                "Runtime.evaluate" => json!({ "result": { "value": "read" } }),
                "Target.getTargetInfo" => {
                    json!({ "targetInfo": { "targetId": "main", "title": "Pricing" } })
                }
                "Network.loadNetworkResource" => {
                    json!({ "resource": { "success": true, "httpStatusCode": 200 } })
                }
                "Page.captureScreenshot" => json!({ "data": one_red_pixel() }),
                _ => json!({}),
            })
        };
        Box::pin(ready(answer))
    }
    fn listen(&self, _listener: EventListener) -> Result<Subscription, CommandError> {
        if self.0.refuses_tools.load(Ordering::SeqCst) {
            return Err(CommandError::new("Another debugger is already attached"));
        }
        Ok(Subscription::new(()))
    }
}

impl Surface for FakePage {
    fn is_destroyed(&self) -> bool {
        self.0.is_closed.load(Ordering::SeqCst)
    }
    fn window(&self) -> Option<WindowState> {
        None
    }
    fn take_frame(&self, _options: FrameOptions) -> FrameReply {
        Box::pin(ready(()))
    }
}

impl Page for FakePage {
    fn host(&self) -> Option<Arc<dyn Host>> {
        None
    }
    fn zoom_factor(&self) -> f64 {
        1.0
    }
    fn is_loading_main_frame(&self) -> Result<bool, CommandError> {
        Ok(false)
    }
    fn on_document_commit(&self, _listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
}

impl GuestPage for FakePage {
    fn url(&self) -> Result<String, CommandError> {
        Ok(ADDRESS.to_owned())
    }
    fn is_crashed(&self) -> bool {
        false
    }
    fn set_zoom_factor(&self, _factor: f64) {}
    fn load(&self, _url: &str) -> LoadReply {
        let fails = self.0.fails_to_load.load(Ordering::SeqCst);
        Box::pin(ready(if fails {
            Err(CommandError::new("ERR_CONNECTION_REFUSED"))
        } else {
            Ok(())
        }))
    }
    fn reload(&self) -> Result<(), CommandError> {
        Ok(())
    }
    fn on_dom_ready(&self, _listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
    fn on_crash(&self, _listener: Box<dyn Fn(&str) + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
    fn on_gone(&self, _listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
    fn allow_unload(&self) -> Subscription {
        Subscription::new(())
    }
    fn arm_dialog(&self, _response: DialogResponse) {}
    fn give_keyboard_back(&self) {}
    fn can_go(&self, _: bool) -> bool {
        false
    }
    fn go(&self, _: bool) {}
}

impl HiddenPage for FakePage {
    fn page(&self) -> Arc<dyn GuestPage> {
        Arc::new(self.clone())
    }
    fn size(&self) -> ViewportSize {
        ViewportSize {
            width: 800.0,
            height: 600.0,
        }
    }
    fn resize(&self, size: ViewportSize) {
        self.0.sizes.lock().unwrap().push((size.width, size.height));
    }
    fn close(&self) {
        self.0.is_closed.store(true, Ordering::SeqCst);
    }
    fn on_frame_failed(
        &self,
        listener: Box<dyn Fn(FailedFrame<'_>) + Send + Sync>,
    ) -> Subscription {
        *self.0.frame_listener.lock().unwrap() = Some(listener);
        Subscription::new(())
    }
}

impl Windows for FakePage {
    fn open(&self, _request: HiddenPageRequest) -> HiddenPageReply {
        let window: Arc<dyn HiddenPage> = Arc::new(self.clone());
        Box::pin(ready(Ok(window)))
    }
}

struct Computer;

impl Machine for Computer {
    fn now(&self) -> Timestamp {
        Timestamp::from_millisecond(NOW_MS).unwrap()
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

struct Quiet;

impl Reports for Quiet {
    fn failure(&self, _failure: HandledFailure) {}
    fn event(&self, _name: &'static str, _props: &[(&'static str, &'static str)]) {}
    fn browser_pane_used(&self) {}
    fn mark_browser_guest(&self, _guest: GuestId) {}
    fn mark_artifact_viewer(&self, _guest: GuestId) {}
}

impl HostSchedule for Quiet {
    fn mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }
    fn can_change(&self, _mark: &HostGapMark) -> bool {
        false
    }
    fn since(&self, _mark: &HostGapMark) -> HostGap {
        HostGap::Unknown
    }
    fn app_may_be_descheduled(&self) -> bool {
        false
    }
}

impl PopOutWindows for Quiet {
    fn window_for(&self, _owner: &PopOutOwner) -> Option<Arc<dyn PopOutWindow>> {
        None
    }
    fn focus(&self, _owner: &PopOutOwner) {}
    fn open(&self, _owner: &PopOutOwner) -> Result<Option<Arc<dyn PopOutWindow>>, CommandError> {
        Ok(None)
    }
    fn close(&self, _owner: &PopOutOwner) {}
    fn suppress_bounds_save(&self, _owner: &PopOutOwner) -> Subscription {
        Subscription::new(())
    }
    fn has_command_terminal(&self, _project_id: &str) -> bool {
        false
    }
}

impl StateFiles for Quiet {
    fn read(&self, _file: &Path) -> Option<String> {
        None
    }
    fn write_json(&self, _file: &Path, _value: &Value, _source: &'static str) {}
}

impl CookieJar for Quiet {
    fn is_open(&self) -> bool {
        false
    }
    fn cookies(&self) -> JarReply<Vec<Cookie>> {
        Box::pin(ready(Ok(Vec::new())))
    }
    fn set(&self, _details: CookieDetails) -> JarReply<()> {
        Box::pin(ready(Ok(())))
    }
    fn flush(&self) -> JarReply<()> {
        Box::pin(ready(Ok(())))
    }
}

impl CookieJars for Quiet {
    fn jar(&self, _partition: &str) -> Arc<dyn CookieJar> {
        Arc::new(Self)
    }
}

/// A project whose Design agent's build is still starting.
impl OpenerHost for Quiet {
    fn current_project(&self) -> CurrentProject {
        CurrentProject {
            id: Some("project-1".to_owned()),
            path: Some(PathBuf::from("/projects/one")),
        }
    }
    fn project_path(&self, _project_id: &str) -> Option<PathBuf> {
        None
    }
    fn folder_exists(&self, _folder: &Path) -> bool {
        true
    }
    fn browser_overrides(&self, _project: &Path) -> Option<BrowserOverrides> {
        None
    }
    fn task_exists(&self, _project_id: &str, _task_id: &str) -> bool {
        true
    }
    fn command_terminal_live(&self, _project_id: &str, _slot: &str) -> bool {
        false
    }
    fn served_build(&self, _task_id: &str) -> Option<ServedBuild> {
        Some(ServedBuild::Starting)
    }
    fn detail_is_open(&self, _project_id: &str, _task_id: &str) -> bool {
        false
    }
    fn request_open(&self, _project: &str, _owner: &str, _purpose: BrowserPaneOpenPurpose) -> bool {
        false
    }
    fn request_close(&self, _project_id: &str, _owners: &[String]) -> bool {
        false
    }
}

/// The browser around one page. Needs a tokio runtime.
struct Browser {
    page: FakePage,
    guests: Arc<Guests>,
    registry: Arc<PaneRegistry>,
    lanes: Arc<LaneManager>,
    driver: Arc<PaneDriver>,
    passkeys: Arc<PasskeyGuard>,
}

impl Browser {
    fn new() -> Self {
        let runtime = Handle::current();
        let reports: Arc<dyn Reports> = Arc::new(Quiet);
        let page = FakePage::default();
        let guests = Arc::new(Guests::new(Arc::new(Computer), runtime.clone()));
        let (sizes, throttles) = (
            Arc::new(ViewportOverrides::default()),
            Arc::new(ThrottleOwners::default()),
        );
        let registry = Arc::new(PaneRegistry::new(
            Arc::clone(&guests),
            Arc::clone(&sizes),
            Arc::clone(&throttles),
            Arc::clone(&reports),
        ));
        let queues = Arc::new(GuestDriveQueues::new(runtime.clone()));
        let input = Arc::new(AgentInputSignal::new(runtime.clone()));
        let crashes = Arc::new(GuestCrashes::default());
        let passkeys = Arc::new(PasskeyGuard::new(PasskeyGuardParts {
            input: Arc::clone(&input),
            queues: Arc::clone(&queues),
            throttles,
            sizes,
            reports: Arc::clone(&reports),
        }));
        let driver = Arc::new(PaneDriver::new(PaneDriverParts {
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            input: Arc::clone(&input),
            queues,
            crashes: Arc::clone(&crashes),
            passkeys: Arc::clone(&passkeys),
            failure_sources: FailureSources {
                reports: Arc::clone(&reports),
                schedule: Arc::new(Quiet),
                pop_outs: Arc::new(Quiet),
                wake: Arc::new(WakeClock::default()),
                display_server: DisplayServer::Other,
            },
            runtime: runtime.clone(),
        }));
        let lanes = Arc::new(LaneManager::new(LaneManagerParts {
            windows: Arc::new(page.clone()),
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            seeder: Arc::new(JarSeeder::new(
                Arc::new(Quiet),
                Arc::new(Computer),
                runtime.clone(),
            )),
            input,
            crashes,
            passkeys: Arc::clone(&passkeys),
            reports,
            runtime,
        }));
        Self {
            page,
            guests,
            registry,
            lanes,
            driver,
            passkeys,
        }
    }

    fn pages(&self) -> HiddenPages {
        HiddenPages::new(Arc::clone(&self.lanes))
    }

    fn agent(&self, task_id: &str, config: ResolvedBrowserAutomationConfig) -> AgentBrowser {
        let reasons = self.reasons_and_opener();
        AgentBrowser {
            driver: Arc::clone(&self.driver),
            opener: reasons.1,
            caller: PaneCaller {
                project_id: "project-1".to_owned(),
                session_id: Some("session-1".to_owned()),
                task_id: Some(task_id.to_owned()),
                capability: DriveTier::Observe,
                config,
            },
        }
    }

    fn reasons_and_opener(&self) -> (Arc<PaneReasons>, Arc<PaneOpener>) {
        let reasons = Arc::new(PaneReasons::default());
        let designs = Arc::new(DesignBrowser::new(
            Arc::clone(&self.registry),
            Arc::clone(&self.lanes),
            Arc::clone(&reasons),
            Arc::new(Quiet),
        ));
        let opener = Arc::new(PaneOpener::new(PaneOpenerParts {
            registry: Arc::clone(&self.registry),
            driver: Arc::clone(&self.driver),
            lanes: Arc::clone(&self.lanes),
            designs,
            reasons: Arc::clone(&reasons),
            passkeys: Arc::clone(&self.passkeys),
            pop_outs: Arc::new(Quiet),
            urls: BrowserUrlStore::new(Arc::new(Quiet)),
        }));
        (reasons, opener)
    }

    /// The task has its Browser pane open on the page.
    fn show_pane(&self, task_id: &str) {
        let guest = self
            .guests
            .add(GuestKind::Pane, "jar", Arc::new(self.page.clone()));
        guest.bind_owner(GuestOwner::new("project-1", task_id));
        self.registry.register(RegisterSurface {
            owner_session_id: None,
            task_id: task_id.to_owned(),
            project_id: Some("project-1".to_owned()),
            guest: guest.id,
            url: Some(ADDRESS.to_owned()),
            handle: None,
            kind: None,
            visibility: None,
        });
    }
}

const SIZE: PictureSize = PictureSize {
    width: 800.0,
    height: 600.0,
};

/// Runs `look` on a still of the page. Whether it ran is what comes back beside the answer.
async fn still(
    browser: &Browser,
    look: impl FnOnce(&dyn StillPage) + Send,
) -> (Result<(), PartError>, bool) {
    let mut ran = false;
    let slot = &mut ran;
    let work: StillWork<'_> = Box::new(move |page: Arc<dyn StillPage>| {
        *slot = true;
        look(&*page);
        Box::pin(ready(())) as PageWork<'_>
    });
    let answer = browser.pages().with_still_page(ADDRESS, SIZE, work).await;
    (answer, ran)
}

async fn snapshot(browser: &Browser) -> (Result<(), PartError>, Option<Arc<dyn PageFiles>>) {
    let mut files = None;
    let slot = &mut files;
    let work: SnapshotWork<'_> = Box::new(move |page: Arc<dyn SnapshotPage>| {
        *slot = Some(page.files());
        Box::pin(ready(())) as PageWork<'_>
    });
    let request = SnapshotRequest {
        project_id: "project-1".to_owned(),
        owner_key: "task-1".to_owned(),
        url: ADDRESS.to_owned(),
    };
    let answer = browser.pages().with_snapshot_page(request, work).await;
    (answer, files)
}

#[tokio::test]
async fn a_still_is_read_and_resized_and_names_each_frame_that_did_not_load_once() {
    let browser = Browser::new();
    let page = browser.page.clone();
    let (answer, ran) = still(&browser, |still| {
        assert!(!still.is_destroyed());
        assert_eq!(still.url(), ADDRESS);
        assert_eq!(still.main_frame().url(), ADDRESS);
        still.resize(PictureSize {
            width: 1024.0,
            height: 768.0,
        });
        let listener = page.0.frame_listener.lock().unwrap();
        let fail = listener.as_ref().unwrap();
        for (url, error) in [
            ("https://example.com/gone", "net::ERR_FAILED"),
            ("https://example.com/left", "net::ERR_ABORTED"),
            ("https://example.com/gone", "net::ERR_FAILED"),
        ] {
            fail(FailedFrame { url, error });
        }
        assert_eq!(still.failed_frames(), ["https://example.com/gone"]);
    })
    .await;
    answer.unwrap();
    assert!(ran);
    assert_eq!(*page.0.sizes.lock().unwrap(), [(1024.0, 768.0)]);
    assert!(page.0.is_closed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn a_still_gives_the_title_and_the_picture_of_its_page() {
    let browser = Browser::new();
    let mut seen = None;
    let slot = &mut seen;
    let work: StillWork<'_> = Box::new(move |page: Arc<dyn StillPage>| {
        Box::pin(async move {
            let picture = page.capture(None).await.unwrap();
            *slot = Some((page.title().await, picture.rgba));
        }) as PageWork<'_>
    });
    let pages = browser.pages();
    pages.with_still_page(ADDRESS, SIZE, work).await.unwrap();
    assert_eq!(seen, Some(("Pricing".to_owned(), vec![255, 0, 0, 255])));
}

#[tokio::test]
async fn a_still_that_cannot_be_looked_at_says_why_and_no_work_runs() {
    let browser = Browser::new();
    browser.page.0.refuses_tools.store(true, Ordering::SeqCst);
    let (answer, ran) = still(&browser, |_| {}).await;
    assert_eq!(answer.unwrap_err().to_string(), REFUSED_TOOLS);
    assert!(!ran);

    let browser = Browser::new();
    browser.page.0.fails_to_load.store(true, Ordering::SeqCst);
    let (answer, ran) = still(&browser, |_| {}).await;
    let error = answer.unwrap_err();
    assert!(matches!(error, PartError::Failed(_)), "{error}");
    assert_eq!(error.to_string(), "ERR_CONNECTION_REFUSED");
    assert!(!ran);
}

#[tokio::test]
async fn a_page_to_copy_is_slowed_without_a_limit_and_fetches_its_own_files() {
    let browser = Browser::new();
    let (answer, files) = snapshot(&browser).await;
    answer.unwrap();
    assert_eq!(
        browser.page.0.asked("Network.emulateNetworkConditions"),
        Some(json!({
            "offline": false, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1,
        }))
    );
    let fetched = files.unwrap().fetch("http://localhost:3000/a.css").await;
    assert!(fetched.unwrap().ok);
}

#[tokio::test]
async fn a_page_that_cannot_be_copied_says_why_and_no_work_runs() {
    // Without the slowing the browser lets go of the frames, so nothing is copied.
    let browser = Browser::new();
    *browser.page.0.refused.lock().unwrap() = Some("Network.emulateNetworkConditions");
    let (answer, files) = snapshot(&browser).await;
    assert_eq!(answer.unwrap_err().to_string(), REFUSED_TOOLS);
    assert!(files.is_none());

    let browser = Browser::new();
    browser.page.0.refuses_tools.store(true, Ordering::SeqCst);
    let (answer, files) = snapshot(&browser).await;
    assert_eq!(answer.unwrap_err().to_string(), REFUSED_TOOLS);
    assert!(files.is_none());

    // The app's own no stays one, so it is told and not reported.
    let browser = Browser::new();
    browser.page.0.fails_to_load.store(true, Ordering::SeqCst);
    let (answer, _) = snapshot(&browser).await;
    let error = answer.unwrap_err();
    assert!(matches!(error, PartError::Refused(_)), "{error}");
    assert_eq!(
        error.to_string(),
        "The page did not load. Check the address, or open it in the task's browser first."
    );
}

/// A user who turned navigation off still lets an agent capture what the pane shows.
#[tokio::test]
async fn an_agents_own_pane_is_read_at_the_tier_that_leaves_it_to_the_user() {
    let browser = Browser::new();
    browser.show_pane("task-1");
    let mut config = resolve_browser_automation_config(None);
    config.allow_interaction = false;
    config.allow_navigation = false;
    let agent = browser.agent("task-1", config);
    assert_eq!(agent.owner(), Some("task-1"));
    let answer = agent.read("document.title".to_owned()).await.unwrap();
    assert_eq!(answer.evaluated, Ok(json!("read")));
    assert_eq!(answer.url, ADDRESS);
    let fetched = answer.files.fetch("http://localhost:3000/a.css").await;
    assert!(fetched.unwrap().ok);
    // The user has this page, so each look lets go of it, and the next one says so.
    assert_eq!(answer.note, None);
    let again = agent.read("document.title".to_owned()).await.unwrap();
    assert_eq!(again.note, Some(USERS_PAGE_NOTE));
    // Opening a page navigates, whatever the caller came with.
    let refused = agent.open().await.unwrap_err();
    assert_eq!(refused.kind, "navigation-disabled");
}

#[tokio::test]
async fn opening_a_page_for_a_capture_says_so_and_waits_for_a_build_that_is_starting() {
    let browser = Browser::new();
    browser.show_pane("task-1");
    let config = resolve_browser_automation_config(None);
    let (reasons, opener) = browser.reasons_and_opener();
    opener.set_host(Some(Arc::new(Quiet)));
    let mut agent = browser.agent("task-1", config);
    agent.opener = Arc::clone(&opener);
    assert_eq!(agent.open().await.unwrap(), None);
    let given = reasons.get("task-1").unwrap();
    assert_eq!(given.purpose, BrowserPaneOpenPurpose::OwnWork);
    assert_eq!(given.reason, "reading the page to draw from");

    // A Design agent's capture wants the served build, and not where the last turn ended.
    agent.caller.task_id = Some(design_agent_browser_owner("task-1"));
    let refused = agent.open().await.unwrap_err();
    assert_eq!(refused.kind, "served-build-starting");
}
