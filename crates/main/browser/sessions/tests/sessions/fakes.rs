//! A page made of a script, and the computer and the reports around it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::time::Duration;

use jiff::Timestamp;
use kangentic_browser_cdp::{
    CommandError, CpuSpeedLimit, DevTools, DialogResponse, EventListener, FocusedFrame,
    FrameOptions, FrameReply, Host, HostGapMark, Machine, Page, PageEvent, Reply, ShotFolder,
    Subscription, Surface, WindowState,
};
use kangentic_browser_sessions::cookies::jar_seeder::{CookieJars, JarSeeder};
use kangentic_browser_sessions::cookies::{Cookie, CookieDetails, CookieJar, JarReply};
use kangentic_browser_sessions::drive::agent_input::AgentInputSignal;
use kangentic_browser_sessions::drive::drive_failures::FailureSources;
use kangentic_browser_sessions::drive::drive_queue::GuestDriveQueues;
use kangentic_browser_sessions::drive::pane_driver::{PaneDriver, PaneDriverParts};
use kangentic_browser_sessions::drive::passkeys::{PasskeyGuard, PasskeyGuardParts};
use kangentic_browser_sessions::drive::throttle::Throttles;
use kangentic_browser_sessions::drive::viewport::{Viewports, ViewportsParts};
use kangentic_browser_sessions::host::display_server::DisplayServer;
use kangentic_browser_sessions::host::machine_state::WakeClock;
use kangentic_browser_sessions::host::outside::{HandledFailure, HostGap, HostSchedule, Reports};
use kangentic_browser_sessions::lanes::hidden_pages::{
    FailedFrame, HiddenPage, HiddenPageReply, HiddenPageRequest, HiddenPageUse, HiddenPages,
};
use kangentic_browser_sessions::lanes::{LaneManager, LaneManagerParts};
use kangentic_browser_sessions::pane::pop_out::PopOutWindows;
use kangentic_browser_sessions::registry::PaneRegistry;
use kangentic_browser_sessions::registry::guest_stores::{
    GuestCrashes, GuestId, ThrottleOwners, ViewportOverrides, ViewportSize,
};
use kangentic_browser_sessions::registry::guests::{
    Guest, GuestKind, GuestPage, Guests, LoadReply,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::time::{Instant, sleep};

use crate::app_windows::{FakePlaces, FakePopOuts};

/// How the page answers one method.
#[derive(Clone)]
pub enum Answer {
    Value(Value),
    /// Worked out from the page as it is.
    Read(Arc<dyn Fn(&PageState) -> Value + Send + Sync>),
    Refuse(&'static str),
    After(u64, Result<Value, &'static str>),
}

type Listeners = BTreeMap<u64, Arc<dyn Fn(&str) + Send + Sync>>;

pub struct PageState {
    pub answers: BTreeMap<String, Answer>,
    pub commands: Vec<(String, Value)>,
    /// `Err` for a page being torn down.
    pub url: Result<String, CommandError>,
    pub zoom: f64,
    pub is_crashed: bool,
    pub is_loading: bool,
    pub is_destroyed: bool,
    pub refuses_attach: bool,
    pub refuses_reload: bool,
    pub host_has_keyboard: bool,
    /// The window it is in, when that is one of its own.
    pub window: Option<WindowState>,
    pub has_host: bool,
    /// How many pictures were taken of it.
    pub frames_taken: usize,
    /// What the page did beside commands: `load`, `reload`, `zoom`.
    pub did: Vec<String>,
    /// How a load ends, and after how long. `None` never ends.
    pub load: Option<(u64, Result<(), CommandError>)>,
    /// How many are letting the page be left.
    pub unload_allowed: usize,
    pub asked_for_keyboard: usize,
    /// Runs once, when somebody next asks whether the page is gone. It can hold that one up.
    pub next_look: Option<Box<dyn FnOnce() + Send>>,
    events: Option<Arc<EventListener>>,
    connections: u64,
    connected: bool,
    commits: Listeners,
    dom_ready: Listeners,
    crashes: Listeners,
    gone: Listeners,
    listeners_made: u64,
}

impl PageState {
    pub fn dom_ready_listeners(&self) -> usize {
        self.dom_ready.len()
    }
}

/// A clone is the same page.
#[derive(Clone)]
pub struct FakePage(Arc<Mutex<PageState>>);

pub struct OnDrop<Action: FnMut()>(pub Action);

impl<Action: FnMut()> Drop for OnDrop<Action> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl FakePage {
    pub fn at(url: &str) -> Self {
        Self(Arc::new(Mutex::new(PageState {
            answers: BTreeMap::new(),
            commands: Vec::new(),
            url: Ok(url.to_owned()),
            zoom: 1.0,
            is_crashed: false,
            is_loading: false,
            is_destroyed: false,
            refuses_attach: false,
            refuses_reload: false,
            host_has_keyboard: false,
            window: None,
            has_host: true,
            frames_taken: 0,
            did: Vec::new(),
            load: Some((0, Ok(()))),
            unload_allowed: 0,
            asked_for_keyboard: 0,
            next_look: None,
            events: None,
            connections: 0,
            connected: false,
            commits: BTreeMap::new(),
            dom_ready: BTreeMap::new(),
            crashes: BTreeMap::new(),
            gone: BTreeMap::new(),
            listeners_made: 0,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, PageState> {
        self.0.lock().unwrap()
    }

    pub fn change<Out>(&self, change: impl FnOnce(&mut PageState) -> Out) -> Out {
        change(&mut self.lock())
    }

    pub fn answer(&self, method: &str, answer: Answer) {
        self.lock().answers.insert(method.to_owned(), answer);
    }

    pub fn destroy(&self) {
        self.lock().is_destroyed = true;
    }

    pub fn is_connected(&self) -> bool {
        self.lock().connected
    }

    /// What `method` was sent with, the oldest first.
    pub fn sent(&self, method: &str) -> Vec<Value> {
        let state = self.lock();
        let of_method = state.commands.iter().filter(|(sent, _)| sent == method);
        of_method.map(|(_, params)| params.clone()).collect()
    }

    pub fn did(&self) -> Vec<String> {
        self.lock().did.clone()
    }

    pub fn emit(&self, method: &str, params: Value) {
        let listener = {
            let state = self.lock();
            state.events.clone().filter(|_| state.connected)
        };
        if let Some(listener) = listener {
            listener(PageEvent::Message {
                session: String::new(),
                method: method.to_owned(),
                params,
            });
        }
    }

    fn tell(&self, list: fn(&mut PageState) -> &mut Listeners, word: &str) {
        let listeners: Vec<_> = list(&mut self.lock()).values().cloned().collect();
        for listener in listeners {
            listener(word);
        }
    }

    pub fn dom_ready(&self) {
        self.tell(|state| &mut state.dom_ready, "");
    }

    pub fn crash(&self, reason: &str) {
        self.tell(|state| &mut state.crashes, reason);
    }

    /// The page closes, and everybody who listens hears of it.
    pub fn go(&self) {
        self.destroy();
        self.tell(|state| &mut state.gone, "");
    }

    fn subscribe(
        &self,
        listener: Box<dyn Fn(&str) + Send + Sync>,
        list: fn(&mut PageState) -> &mut Listeners,
    ) -> Subscription {
        let mut state = self.lock();
        state.listeners_made += 1;
        let number = state.listeners_made;
        list(&mut state).insert(number, Arc::from(listener));
        let page = self.clone();
        Subscription::new(OnDrop(move || {
            list(&mut page.lock()).remove(&number);
        }))
    }
}

impl DevTools for FakePage {
    fn send(&self, _session: &str, method: &str, params: Option<Value>) -> Reply {
        let mut state = self.lock();
        if !state.connected {
            return Box::pin(async { Err(CommandError::new("No target available")) });
        }
        state
            .commands
            .push((method.to_owned(), params.unwrap_or(Value::Null)));
        match state.answers.get(method).cloned() {
            None => Box::pin(async { Ok(json!({})) }),
            Some(Answer::Value(value)) => Box::pin(async { Ok(value) }),
            Some(Answer::Read(read)) => {
                let value = read(&state);
                Box::pin(async { Ok(value) })
            }
            Some(Answer::Refuse(message)) => {
                Box::pin(async move { Err(CommandError::new(message)) })
            }
            Some(Answer::After(after, answer)) => {
                let ready = sleep(Duration::from_millis(after));
                Box::pin(async move {
                    ready.await;
                    answer.map_err(CommandError::new)
                })
            }
        }
    }

    fn listen(&self, listener: EventListener) -> Result<Subscription, CommandError> {
        let mut state = self.lock();
        if state.refuses_attach {
            return Err(CommandError::new("Another debugger is already attached"));
        }
        state.connected = true;
        state.connections += 1;
        state.events = Some(Arc::new(listener));
        let (page, number) = (self.clone(), state.connections);
        Ok(Subscription::new(OnDrop(move || {
            let mut state = page.lock();
            if state.connections == number {
                state.connected = false;
            }
        })))
    }
}

impl Surface for FakePage {
    fn is_destroyed(&self) -> bool {
        // Not under the lock, so a look that is held up holds up no other.
        let look = self.lock().next_look.take();
        if let Some(look) = look {
            look();
        }
        self.lock().is_destroyed
    }
    fn window(&self) -> Option<WindowState> {
        self.lock().window
    }
    fn take_frame(&self, _options: FrameOptions) -> FrameReply {
        self.lock().frames_taken += 1;
        Box::pin(async {})
    }
}

/// The window around the page.
struct FakeHost(FakePage);

impl Surface for FakeHost {
    fn is_destroyed(&self) -> bool {
        false
    }
    fn window(&self) -> Option<WindowState> {
        Some(WindowState {
            minimized: false,
            visible: true,
        })
    }
    fn take_frame(&self, _options: FrameOptions) -> FrameReply {
        Box::pin(async {})
    }
}

impl Host for FakeHost {
    fn focused_frame(&self) -> Result<Option<FocusedFrame>, CommandError> {
        Ok(Some(FocusedFrame {
            path: vec![if self.0.lock().host_has_keyboard {
                1
            } else {
                2
            }],
            host_main_frame: 1,
        }))
    }
}

impl Page for FakePage {
    fn host(&self) -> Option<Arc<dyn Host>> {
        let has_host = self.lock().has_host;
        has_host.then(|| Arc::new(FakeHost(self.clone())) as Arc<dyn Host>)
    }
    fn zoom_factor(&self) -> f64 {
        self.lock().zoom
    }
    fn is_loading_main_frame(&self) -> Result<bool, CommandError> {
        Ok(self.lock().is_loading)
    }
    fn on_document_commit(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        self.subscribe(Box::new(move |_| listener()), |state| &mut state.commits)
    }
}

impl GuestPage for FakePage {
    fn url(&self) -> Result<String, CommandError> {
        self.lock().url.clone()
    }
    fn is_crashed(&self) -> bool {
        self.lock().is_crashed
    }
    fn set_zoom_factor(&self, factor: f64) {
        let mut state = self.lock();
        state.zoom = factor;
        state.did.push(format!("zoom {factor}"));
    }
    fn load(&self, url: &str) -> LoadReply {
        let mut state = self.lock();
        state.did.push(format!("load {url}"));
        let Some((after, answer)) = state.load.clone() else {
            return Box::pin(std::future::pending());
        };
        let (ready, page) = (sleep(Duration::from_millis(after)), self.clone());
        Box::pin(async move {
            ready.await;
            if page.lock().is_destroyed {
                return Err(CommandError::new(
                    "ERR_FAILED (-2) loading a page that is gone",
                ));
            }
            answer
        })
    }
    fn reload(&self) -> Result<(), CommandError> {
        let mut state = self.lock();
        if state.refuses_reload {
            return Err(CommandError::new("Object has been destroyed"));
        }
        state.did.push("reload".to_owned());
        Ok(())
    }
    fn on_dom_ready(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        self.subscribe(Box::new(move |_| listener()), |state| &mut state.dom_ready)
    }
    fn on_crash(&self, listener: Box<dyn Fn(&str) + Send + Sync>) -> Subscription {
        self.subscribe(listener, |state| &mut state.crashes)
    }
    fn on_gone(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        self.subscribe(Box::new(move |_| listener()), |state| &mut state.gone)
    }
    fn allow_unload(&self) -> Subscription {
        self.lock().unload_allowed += 1;
        let page = self.clone();
        Subscription::new(OnDrop(move || page.lock().unload_allowed -= 1))
    }
    fn arm_dialog(&self, _response: DialogResponse) {}
    fn give_keyboard_back(&self) {
        self.lock().asked_for_keyboard += 1;
    }
    fn can_go(&self, _: bool) -> bool {
        false
    }
    fn go(&self, _: bool) {}
}

/// Its clock starts at the first moment of 2026 and runs with the test's.
pub struct FakeComputer {
    began: Instant,
    ahead: AtomicI64,
    /// For a test that cannot pause the time, because it talks over a real connection.
    pub stands_still: AtomicBool,
}

impl FakeComputer {
    pub fn wait(&self, milliseconds: i64) {
        self.ahead.fetch_add(milliseconds, Ordering::Relaxed);
    }
}

impl Machine for FakeComputer {
    fn now(&self) -> Timestamp {
        let ran = if self.stands_still.load(Ordering::Relaxed) {
            0
        } else {
            i64::try_from(self.began.elapsed().as_millis()).unwrap()
        };
        Timestamp::from_millisecond(1_767_225_600_000 + ran + self.ahead.load(Ordering::Relaxed))
            .unwrap()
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

/// Everything that was reported, one line each.
#[derive(Default)]
pub struct Told {
    pub lines: Mutex<Vec<String>>,
    pub failures: Mutex<Vec<HandledFailure>>,
}

impl Told {
    fn line(&self, line: String) {
        self.lines.lock().unwrap().push(line);
    }

    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.lines.lock().unwrap())
    }
}

impl Reports for Told {
    fn failure(&self, failure: HandledFailure) {
        self.failures.lock().unwrap().push(failure);
    }
    fn event(&self, name: &'static str, props: &[(&'static str, &'static str)]) {
        self.line(format!("event {name} {props:?}"));
    }
    fn browser_pane_used(&self) {
        self.line("feature browser_pane".to_owned());
    }
    fn mark_browser_guest(&self, guest: GuestId) {
        self.line(format!("browser guest {guest}"));
    }
    fn mark_artifact_viewer(&self, guest: GuestId) {
        self.line(format!("artifact viewer {guest}"));
    }
}

/// What the terminal host's log says about the time a capture took.
pub struct FakeSchedule(pub Mutex<HostSays>);

#[derive(Clone, Copy)]
pub struct HostSays {
    pub gap: HostGap,
    pub can_change: bool,
    pub may_be_descheduled: bool,
}

impl FakeSchedule {
    pub fn change(&self, change: impl FnOnce(&mut HostSays)) {
        change(&mut self.0.lock().unwrap());
    }

    fn says(&self) -> HostSays {
        *self.0.lock().unwrap()
    }
}

impl HostSchedule for FakeSchedule {
    fn mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }
    fn can_change(&self, _mark: &HostGapMark) -> bool {
        self.says().can_change
    }
    fn since(&self, _mark: &HostGapMark) -> HostGap {
        self.says().gap
    }
    fn app_may_be_descheduled(&self) -> bool {
        self.says().may_be_descheduled
    }
}

/// The app around the pages.
pub struct World {
    pub computer: Arc<FakeComputer>,
    pub told: Arc<Told>,
    pub guests: Arc<Guests>,
    pub viewports: Arc<ViewportOverrides>,
    pub throttles: Arc<ThrottleOwners>,
    pub registry: Arc<PaneRegistry>,
    pub input: Arc<AgentInputSignal>,
    pub crashes: Arc<GuestCrashes>,
    pub passkeys: Arc<PasskeyGuard>,
    pub schedule: Arc<FakeSchedule>,
    pub pop_outs: Arc<FakePopOuts>,
    pub wake: Arc<WakeClock>,
    pub driver: Arc<PaneDriver>,
    pub queues: Arc<GuestDriveQueues>,
    pub windows: Arc<FakeWindows>,
    pub seeds: Arc<FakeSeeds>,
    pub lanes: Arc<LaneManager>,
    pub places: Arc<FakePlaces>,
    pub sizes: Arc<Viewports>,
    pub slowing: Throttles,
}

impl World {
    /// Needs a tokio runtime around it.
    pub fn new() -> Self {
        let runtime = Handle::current();
        let computer = Arc::new(FakeComputer {
            began: Instant::now(),
            stands_still: AtomicBool::new(false),
            ahead: AtomicI64::new(0),
        });
        let told = Arc::new(Told::default());
        let reports = Arc::clone(&told) as Arc<dyn Reports>;
        let guests = Arc::new(Guests::new(
            Arc::clone(&computer) as Arc<dyn Machine>,
            runtime.clone(),
        ));
        let viewports = Arc::new(ViewportOverrides::default());
        let throttles = Arc::new(ThrottleOwners::default());
        let registry = Arc::new(PaneRegistry::new(
            Arc::clone(&guests),
            Arc::clone(&viewports),
            Arc::clone(&throttles),
            Arc::clone(&reports),
        ));
        let input = Arc::new(AgentInputSignal::new(runtime.clone()));
        let crashes = Arc::new(GuestCrashes::default());
        let queues = Arc::new(GuestDriveQueues::new(runtime.clone()));
        let passkeys = Arc::new(PasskeyGuard::new(PasskeyGuardParts {
            input: Arc::clone(&input),
            queues: Arc::clone(&queues),
            throttles: Arc::clone(&throttles),
            sizes: Arc::clone(&viewports),
            reports: Arc::clone(&reports),
        }));
        let schedule = Arc::new(FakeSchedule(Mutex::new(HostSays {
            gap: HostGap::Unknown,
            can_change: false,
            may_be_descheduled: false,
        })));
        let pop_outs = Arc::new(FakePopOuts::default());
        let wake = Arc::new(WakeClock::default());
        let driver = Arc::new(PaneDriver::new(PaneDriverParts {
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            input: Arc::clone(&input),
            queues: Arc::clone(&queues),
            crashes: Arc::clone(&crashes),
            passkeys: Arc::clone(&passkeys),
            failure_sources: FailureSources {
                reports: Arc::clone(&reports),
                schedule: Arc::clone(&schedule) as Arc<dyn HostSchedule>,
                pop_outs: Arc::clone(&pop_outs) as Arc<dyn PopOutWindows>,
                wake: Arc::clone(&wake),
                display_server: DisplayServer::Other,
            },
            runtime: runtime.clone(),
        }));
        let (windows, seeds) = (
            Arc::new(FakeWindows::default()),
            Arc::new(FakeSeeds::default()),
        );
        let seeder = JarSeeder::new(
            Arc::clone(&seeds) as _,
            Arc::clone(&computer) as Arc<dyn Machine>,
            runtime.clone(),
        );
        let lanes = Arc::new(LaneManager::new(LaneManagerParts {
            windows: Arc::clone(&windows) as Arc<dyn HiddenPages>,
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            seeder: Arc::new(seeder),
            input: Arc::clone(&input),
            crashes: Arc::clone(&crashes),
            passkeys: Arc::clone(&passkeys),
            reports,
            runtime,
        }));
        let places = Arc::new(FakePlaces::default());
        let sizes = Arc::new(Viewports::new(ViewportsParts {
            guests: Arc::clone(&guests),
            overrides: Arc::clone(&viewports),
            lanes: Arc::clone(&lanes),
            pop_outs: Arc::clone(&pop_outs) as Arc<dyn PopOutWindows>,
            places: Arc::clone(&places) as _,
            passkeys: Arc::clone(&passkeys),
        }));
        Self {
            slowing: Throttles::new(Arc::clone(&guests), Arc::clone(&throttles)),
            places,
            sizes,
            computer,
            told,
            guests,
            viewports,
            throttles,
            registry,
            input,
            crashes,
            passkeys,
            schedule,
            pop_outs,
            wake,
            driver,
            queues,
            windows,
            seeds,
            lanes,
        }
    }

    /// Adds a page. The numbers start at 1.
    pub fn page(&self, url: &str) -> (Arc<Guest>, FakePage) {
        self.page_in("jar", url)
    }

    pub fn page_in(&self, jar: &str, url: &str) -> (Arc<Guest>, FakePage) {
        let page = FakePage::at(url);
        let guest = self
            .guests
            .add(GuestKind::Pane, jar, Arc::new(page.clone()));
        (guest, page)
    }
}

type FrameListener = Arc<dyn Fn(FailedFrame<'_>) + Send + Sync>;

/// One hidden window. Its page is `page`.
pub struct FakeWindow {
    pub request: HiddenPageRequest,
    pub page: FakePage,
    pub sizes: Mutex<Vec<ViewportSize>>,
    pub fails_to_close: AtomicBool,
    frames: Arc<Mutex<Vec<FrameListener>>>,
}

impl FakeWindow {
    /// The page of a pane that goes, as the app keeps it.
    pub fn around(page: &FakePage, size: ViewportSize) -> Arc<Self> {
        Arc::new(Self {
            request: HiddenPageRequest {
                purpose: HiddenPageUse::Lane,
                jar: "jar".to_owned(),
                size,
            },
            page: page.clone(),
            sizes: Mutex::default(),
            fails_to_close: AtomicBool::new(false),
            frames: Arc::default(),
        })
    }

    pub fn hold(self: &Arc<Self>) -> Arc<dyn HiddenPage> {
        Arc::new(WindowHandle(Arc::clone(self)))
    }

    pub fn is_closed(&self) -> bool {
        self.page.is_destroyed()
    }

    pub fn fail_frame(&self, url: &str, error: &str) {
        for listener in self.frames.lock().unwrap().iter() {
            listener(FailedFrame { url, error });
        }
    }
}

/// The manager's hold on a window.
struct WindowHandle(Arc<FakeWindow>);

impl HiddenPage for WindowHandle {
    fn page(&self) -> Arc<dyn GuestPage> {
        Arc::new(self.0.page.clone())
    }
    fn size(&self) -> ViewportSize {
        let sizes = self.0.sizes.lock().unwrap();
        sizes.last().copied().unwrap_or(self.0.request.size)
    }
    fn resize(&self, size: ViewportSize) {
        self.0.sizes.lock().unwrap().push(size);
    }
    fn close(&self) {
        assert!(
            !self.0.fails_to_close.load(Ordering::Relaxed),
            "the window does not close"
        );
        if !self.0.page.is_destroyed() {
            self.0.page.destroy();
            // Whoever listens hears of it after the call.
            let page = self.0.page.clone();
            tokio::spawn(async move { page.go() });
        }
    }
    fn on_frame_failed(
        &self,
        listener: Box<dyn Fn(FailedFrame<'_>) + Send + Sync>,
    ) -> Subscription {
        let listener: FrameListener = Arc::from(listener);
        self.0.frames.lock().unwrap().push(Arc::clone(&listener));
        let frames = Arc::clone(&self.0.frames);
        Subscription::new(OnDrop(move || {
            let mut frames = frames.lock().unwrap();
            frames.retain(|listening| !Arc::ptr_eq(listening, &listener));
        }))
    }
}

/// What a new page is like before anybody has it.
type Prepare = Arc<dyn Fn(&FakePage) + Send + Sync>;

#[derive(Default)]
pub struct FakeWindows {
    /// The oldest first.
    pub made: Mutex<Vec<Arc<FakeWindow>>>,
    pub takes_ms: AtomicU64,
    pub refuses: Mutex<Option<&'static str>>,
    prepare: Mutex<Option<Prepare>>,
}

impl FakeWindows {
    pub fn prepare(&self, prepare: impl Fn(&FakePage) + Send + Sync + 'static) {
        *self.prepare.lock().unwrap() = Some(Arc::new(prepare));
    }

    /// What each load ends with, and after how long.
    pub fn loads(&self, after: u64, answer: Result<(), &'static str>) {
        self.prepare(move |page| {
            page.change(|page| page.load = Some((after, answer.map_err(CommandError::new))));
        });
    }

    pub fn count(&self) -> usize {
        self.made.lock().unwrap().len()
    }

    pub fn at(&self, place: usize) -> Arc<FakeWindow> {
        Arc::clone(&self.made.lock().unwrap()[place])
    }
}

impl HiddenPages for FakeWindows {
    fn open(&self, request: HiddenPageRequest) -> HiddenPageReply {
        let takes = sleep(Duration::from_millis(self.takes_ms.load(Ordering::Relaxed)));
        if let Some(message) = *self.refuses.lock().unwrap() {
            return Box::pin(async move {
                takes.await;
                Err(CommandError::new(message))
            });
        }
        let page = FakePage::at("about:blank");
        if let Some(prepare) = self.prepare.lock().unwrap().clone() {
            prepare(&page);
        }
        let window = Arc::new(FakeWindow {
            request,
            page,
            sizes: Mutex::default(),
            fails_to_close: AtomicBool::new(false),
            frames: Arc::default(),
        });
        self.made.lock().unwrap().push(Arc::clone(&window));
        Box::pin(async move {
            takes.await;
            Ok(Arc::new(WindowHandle(window)) as Arc<dyn HiddenPage>)
        })
    }
}

/// The cookie jars around the lanes: empty, and as slow to read as a test needs.
#[derive(Default)]
pub struct FakeSeeds {
    pub takes_ms: AtomicU64,
    /// The jars somebody asked for.
    pub asked: Mutex<Vec<String>>,
}

struct SlowJar(u64);

impl CookieJar for SlowJar {
    fn is_open(&self) -> bool {
        false
    }
    fn cookies(&self) -> JarReply<Vec<Cookie>> {
        let ready = sleep(Duration::from_millis(self.0));
        Box::pin(async move {
            ready.await;
            Ok(Vec::new())
        })
    }
    fn set(&self, _details: CookieDetails) -> JarReply<()> {
        Box::pin(async { Ok(()) })
    }
    fn flush(&self) -> JarReply<()> {
        Box::pin(async { Ok(()) })
    }
}

impl CookieJars for FakeSeeds {
    fn jar(&self, partition: &str) -> Arc<dyn CookieJar> {
        self.asked.lock().unwrap().push(partition.to_owned());
        Arc::new(SlowJar(self.takes_ms.load(Ordering::Relaxed)))
    }
}

thread_local! {
    static DRIVE_LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The drive log's lines of this test, which has a thread of its own, since the last call.
///
/// One collector serves the whole program. With one for each test, `tracing` can remember from another
/// test's thread that nobody listens.
pub fn drive_lines() -> Vec<String> {
    static COLLECTS: Once = Once::new();
    COLLECTS.call_once(|| tracing::subscriber::set_global_default(DriveLog).unwrap());
    DRIVE_LINES.take()
}

struct DriveLog;

struct Message(String);

impl tracing::field::Visit for Message {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl tracing::Subscriber for DriveLog {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        if message.0.starts_with("[browser-drive]") {
            DRIVE_LINES.with_borrow_mut(|lines| lines.push(message.0));
        }
    }
    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}
