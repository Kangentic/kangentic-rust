//! A desktop with windows that only write down what is done to them.
//!
//! A window tells the manager about a change inside the call that made it, as Electron does. So a manager that
//! still borrows its state during a call panics here.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_activity_tracking::{Clock, Timers};
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_pop_out::*;
use kangentic_shared_types::{PopOutDescriptor, PopOutKind};
use serde_json::{Value, json};

pub const fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

pub const WORK_AREA: Rect = rect(0.0, 0.0, 1920.0, 1080.0);
/// Where the window library puts a window that names no place.
const DEFAULT_POSITION: (f64, f64) = (110.0, 90.0);

#[derive(Default)]
struct ManualClock(Cell<Duration>);

impl Clock for ManualClock {
    fn now_ms(&self) -> f64 {
        self.0.get().as_secs_f64() * 1000.0
    }

    fn elapsed(&self) -> Duration {
        self.0.get()
    }
}

pub struct FakeWindow {
    id: u32,
    manager: Weak<PopOutWindowManager>,
    pub built: NewWindow,
    pub page: RefCell<Option<PopOutPage>>,
    pub log: RefCell<Vec<String>>,
    pub bounds: Cell<Rect>,
    pub destroyed: Cell<bool>,
    pub minimized: Cell<bool>,
    maximized: Cell<bool>,
    pub loading: Cell<bool>,
    /// Its end is told later, by the test.
    pub closes_late: Cell<bool>,
    pub refuses_title: Cell<bool>,
    /// Takes this much less width than it is asked to.
    pub lands_narrower: Cell<f64>,
}

impl FakeWindow {
    fn note(&self, line: impl Into<String>) {
        self.log.borrow_mut().push(line.into());
    }

    pub fn tell(&self, event: WindowEvent) {
        if let Some(manager) = self.manager.upgrade() {
            manager.window_event(self.id, event);
        }
    }

    pub fn starts_page(&self) {
        self.tell(WindowEvent::StartedNavigation {
            is_main_frame: true,
            is_same_document: false,
        });
    }

    pub fn fails_page(&self, error_code: i32, is_main_frame: bool) {
        self.tell(WindowEvent::FailedLoading {
            error_code,
            description: "ERR".to_owned(),
            url: "file:///C:/Users/dev/index.html".to_owned(),
            is_main_frame,
        });
    }

    /// What was done to it, but for the messages, since the last time this was asked.
    pub fn took(&self) -> Vec<String> {
        let log = self.log.take();
        log.into_iter()
            .filter(|line| !line.starts_with("send "))
            .collect()
    }

    pub fn heard(&self, channel: &str) -> Vec<String> {
        let start = format!("send {channel} ");
        let log = self.log.borrow();
        log.iter()
            .filter_map(|line| line.strip_prefix(&start).map(str::to_owned))
            .collect()
    }

    pub fn arguments(&self) -> &[String] {
        &self.built.additional_arguments
    }

    pub fn built_at(&self) -> Rect {
        let (x, y) = self.built.position.unwrap();
        rect(x, y, self.built.size.0, self.built.size.1)
    }
}

impl MessageTarget for FakeWindow {
    fn is_destroyed(&self) -> bool {
        self.destroyed.get()
    }

    fn send(&self, channel: &str, args: &[Value]) {
        self.note(format!("send {channel} {}", json!(args)));
    }
}

impl PopOutWindow for FakeWindow {
    fn web_contents_id(&self) -> u32 {
        self.id
    }

    fn is_minimized(&self) -> bool {
        self.minimized.get()
    }

    fn is_maximized(&self) -> bool {
        self.maximized.get()
    }

    fn restore(&self) {
        self.minimized.set(false);
        self.note("restore");
    }

    fn focus(&self) {
        self.note("focus");
    }

    fn show(&self) {
        self.note("show");
    }

    fn show_inactive(&self) {
        self.note("show inactive");
    }

    fn show_minimized_inactive(&self) {
        self.note("show minimized");
    }

    fn maximize(&self) {
        self.maximized.set(true);
        self.note("maximize");
        self.tell(WindowEvent::Resized);
    }

    fn set_icon(&self, path: &str) {
        self.note(format!("icon {path}"));
    }

    fn set_title(&self, title: &str) -> Result<(), WindowError> {
        if self.refuses_title.get() {
            return Err(WindowError("title failed".to_owned()));
        }
        self.note(format!("title {title}"));
        Ok(())
    }

    fn set_background_color(&self, color: &str) -> Result<(), WindowError> {
        self.note(format!("color {color}"));
        Ok(())
    }

    fn bounds(&self) -> Result<Rect, WindowError> {
        Ok(self.bounds.get())
    }

    fn set_bounds(&self, bounds: Rect) -> Result<(), WindowError> {
        self.note("set bounds");
        self.bounds.set(Rect {
            width: bounds.width - self.lands_narrower.get(),
            ..bounds
        });
        self.tell(WindowEvent::Resized);
        Ok(())
    }

    fn set_position(&self, x: f64, y: f64) -> Result<(), WindowError> {
        self.note("set position");
        self.bounds.set(Rect {
            x,
            y,
            ..self.bounds.get()
        });
        self.tell(WindowEvent::Moved);
        Ok(())
    }

    fn load(&self, page: PopOutPage) {
        self.page.replace(Some(page));
    }

    fn is_loading_main_frame(&self) -> bool {
        self.loading.get()
    }

    fn close(&self) {
        self.note("close");
        self.destroy();
    }

    fn destroy(&self) {
        if !self.destroyed.replace(true) && !self.closes_late.get() {
            self.tell(WindowEvent::Closed);
        }
    }
}

#[derive(Default)]
pub struct FakeReports(pub Mutex<Vec<(Caught, Value)>>);

impl ErrorReports for FakeReports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        self.0
            .lock()
            .unwrap()
            .push((error.clone(), json!(details.tags)));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// The app and the window library, as the tests set them.
pub struct Desk {
    manager: RefCell<Weak<PopOutWindowManager>>,
    pub windows: RefCell<Vec<Rc<FakeWindow>>>,
    pub displays: RefCell<Vec<Display>>,
    pub displays_fail: Cell<bool>,
    pub builds_fail: Cell<bool>,
    pub display_platform: Cell<&'static str>,
    pub saved: Cell<Option<SavedBounds>>,
    /// The kinds whose bounds were saved.
    pub saves: RefCell<Vec<PopOutKind>>,
    pub error_reporting: Cell<bool>,
    /// How many opens were counted.
    pub opens: Cell<u32>,
    pub menus: RefCell<Vec<Value>>,
    /// Every set of open windows the app was told.
    pub open_sets: RefCell<Vec<Vec<String>>>,
    pub can_prewarm: Cell<bool>,
    pub in_background: Cell<bool>,
}

impl WindowSystem for Desk {
    fn create(&self, window: NewWindow) -> Result<Rc<dyn PopOutWindow>, WindowError> {
        if self.builds_fail.get() {
            return Err(WindowError("C:/Users/dev cannot be read".to_owned()));
        }
        let (x, y) = window.position.unwrap_or(DEFAULT_POSITION);
        let bounds = rect(x, y, window.size.0, window.size.1);
        let window = Rc::new(FakeWindow {
            id: u32::try_from(self.windows.borrow().len()).unwrap() + 1,
            manager: self.manager.borrow().clone(),
            built: window,
            page: RefCell::default(),
            log: RefCell::default(),
            bounds: Cell::new(bounds),
            destroyed: Cell::new(false),
            minimized: Cell::new(false),
            maximized: Cell::new(false),
            loading: Cell::new(false),
            closes_late: Cell::new(false),
            refuses_title: Cell::new(false),
            lands_narrower: Cell::new(0.0),
        });
        self.windows.borrow_mut().push(window.clone());
        Ok(window)
    }

    fn displays(&self) -> Result<Vec<Display>, WindowError> {
        if self.displays_fail.get() {
            return Err(WindowError("display lookup failed".to_owned()));
        }
        Ok(self.displays.borrow().clone())
    }

    fn work_area_matching(&self, _bounds: Rect) -> Result<Rect, WindowError> {
        if self.displays_fail.get() {
            return Err(WindowError("display lookup failed".to_owned()));
        }
        Ok(WORK_AREA)
    }

    fn display_platform(&self) -> String {
        self.display_platform.get().to_owned()
    }
}

impl PopOutApp for Desk {
    fn icon_path(&self) -> String {
        "/app/icon.png".to_owned()
    }

    fn background_color(&self) -> String {
        "#18181b".to_owned()
    }

    fn renderer_index_path(&self, vite_name: &str) -> String {
        format!("/app/renderer/{vite_name}/index.html")
    }

    fn saved_bounds(&self, _kind: PopOutKind) -> Option<SavedBounds> {
        self.saved.get()
    }

    fn save_bounds(&self, kind: PopOutKind, _window: &dyn PopOutWindow) {
        self.saves.borrow_mut().push(kind);
    }

    fn apply_dev_taskbar_identity(&self, window: &dyn PopOutWindow) {
        window.send("taskbar identity", &[]);
    }

    fn mirror_renderer_console(&self, window: &dyn PopOutWindow) {
        window.send("mirror console", &[]);
    }

    fn show_text_context_menu(&self, _window: &dyn PopOutWindow, params: &Value) {
        self.menus.borrow_mut().push(params.clone());
    }

    fn is_error_reporting_active(&self) -> bool {
        self.error_reporting.get()
    }

    fn track_pop_out_opened(&self) {
        self.opens.set(self.opens.get() + 1);
    }
}

pub struct Bench {
    pub desk: Rc<Desk>,
    pub manager: Rc<PopOutWindowManager>,
    pub reports: Arc<FakeReports>,
    timers: Rc<Timers>,
    clock: Rc<ManualClock>,
}

/// How the app under test was built.
pub struct Build {
    pub platform: Platform,
    pub is_dev: bool,
    pub dev_server: Option<&'static str>,
}

impl Bench {
    pub fn new() -> Self {
        Self::of(Build {
            platform: Platform::Windows,
            is_dev: false,
            dev_server: None,
        })
    }

    pub fn of(build: Build) -> Self {
        let bench = Self::unconfigured(build.platform, build.is_dev);
        bench.configure(build.dev_server);
        bench
    }

    pub fn configure(&self, dev_server: Option<&str>) {
        let (told, asked, stays) = (self.desk.clone(), self.desk.clone(), self.desk.clone());
        self.manager.configure(OpenContext {
            dev_server_url: dev_server.map(str::to_owned),
            vite_name: "main_window".to_owned(),
            preload_path: "/app/preload.js".to_owned(),
            on_open_set_changed: Box::new(move |keys| told.open_sets.borrow_mut().push(keys)),
            can_prewarm: Box::new(move || asked.can_prewarm.get()),
            stay_in_background: Some(Box::new(move || stays.in_background.get())),
        });
    }

    pub fn unconfigured(platform: Platform, is_dev_build: bool) -> Self {
        let desk = Rc::new(Desk {
            manager: RefCell::default(),
            windows: RefCell::default(),
            displays: RefCell::new(vec![Display {
                bounds: WORK_AREA,
                work_area: WORK_AREA,
            }]),
            displays_fail: Cell::new(false),
            builds_fail: Cell::new(false),
            display_platform: Cell::new("x11"),
            saved: Cell::new(None),
            saves: RefCell::default(),
            error_reporting: Cell::new(false),
            opens: Cell::new(0),
            menus: RefCell::default(),
            open_sets: RefCell::default(),
            can_prewarm: Cell::new(true),
            in_background: Cell::new(false),
        });
        let clock = Rc::new(ManualClock::default());
        let timers = Rc::new(Timers::new(clock.clone()));
        let reports = Arc::new(FakeReports::default());
        let manager = PopOutWindowManager::new(PopOutServices {
            windows: desk.clone(),
            app: desk.clone(),
            timers: timers.clone(),
            reports: reports.clone(),
            platform,
            is_dev_build,
        });
        desk.manager.replace(Rc::downgrade(&manager));
        Self {
            desk,
            manager,
            reports,
            timers,
            clock,
        }
    }

    /// Lets the time pass, and stops at each timer on the way.
    pub fn passes(&self, time: Duration) {
        let end = self.clock.0.get() + time;
        while let Some(deadline) = self
            .timers
            .next_deadline()
            .filter(|deadline| *deadline <= end)
        {
            self.clock.0.set(deadline);
            self.timers.run_due();
        }
        self.clock.0.set(end);
    }

    pub fn passes_ms(&self, milliseconds: u64) {
        self.passes(Duration::from_millis(milliseconds));
    }

    /// How many windows were built.
    pub fn built(&self) -> usize {
        self.desk.windows.borrow().len()
    }

    pub fn last(&self) -> Rc<FakeWindow> {
        self.desk.windows.borrow().last().unwrap().clone()
    }

    pub fn open_with(&self, descriptor: PopOutDescriptor, options: OpenOptions) -> Rc<FakeWindow> {
        let window = self.manager.open(descriptor, options).unwrap().unwrap();
        let windows = self.desk.windows.borrow();
        let window = windows
            .iter()
            .find(|fake| fake.id == window.web_contents_id());
        window.unwrap().clone()
    }

    pub fn open(&self, descriptor: PopOutDescriptor) -> Rc<FakeWindow> {
        self.open_with(descriptor, OpenOptions::default())
    }

    pub fn saves(&self) -> usize {
        self.desk.saves.borrow().len()
    }

    pub fn wants(&self, page: u32, wanted: bool) {
        self.manager
            .set_prewarm_demand(page, PopOutKind::ChangesFile, wanted);
    }

    /// The window built ahead, for a page that asks for one.
    pub fn warm(&self) -> Rc<FakeWindow> {
        self.wants(101, true);
        self.passes(PREWARM_BUILD_DELAY);
        let warm = self.last();
        warm.took();
        warm
    }
}
