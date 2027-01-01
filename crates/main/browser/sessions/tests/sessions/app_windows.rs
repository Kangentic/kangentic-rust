//! Windows on a made-up screen of 2560x1392.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::{CommandError, Subscription};
use kangentic_browser_sessions::host::app_windows::{
    AppWindow, Display, PanePlaces, PaneSizeReply, ScreenRect,
};
use kangentic_browser_sessions::pane::pop_out::{PopOutOwner, PopOutWindow, PopOutWindows};
use kangentic_browser_sessions::registry::guest_stores::ViewportSize;
use kangentic_browser_sessions::registry::guests::Guest;
use tokio::time::sleep;

use crate::fakes::OnDrop;

pub const fn size(width: f64, height: f64) -> ViewportSize {
    ViewportSize { width, height }
}

pub const fn rect(x: f64, y: f64, width: f64, height: f64) -> ScreenRect {
    ScreenRect {
        x,
        y,
        width,
        height,
    }
}

pub const SCREEN: Display = Display {
    work_area: rect(0.0, 0.0, 2560.0, 1392.0),
    scale_factor: 1.0,
};

pub struct WindowFacts {
    pub bounds: ScreenRect,
    pub content: ViewportSize,
    /// What its frame adds to the content.
    pub frame: ViewportSize,
    pub display: Option<Display>,
    pub is_minimized: bool,
    pub is_maximized: bool,
    pub is_full_screen: bool,
    pub is_destroyed: bool,
    pub is_loading: bool,
    /// What was done to it: `size 1600x900`, `move 0,0`, `maximize`, `navigate task-1 https://...`.
    pub did: Vec<String>,
    listeners: Vec<Box<dyn FnOnce() + Send>>,
}

pub struct FakeAppWindow(Mutex<WindowFacts>);

impl FakeAppWindow {
    pub fn sized(width: f64, height: f64) -> Arc<Self> {
        Arc::new(Self(Mutex::new(WindowFacts {
            bounds: rect(0.0, 0.0, width, height),
            content: size(width, height),
            frame: size(0.0, 0.0),
            display: Some(SCREEN),
            is_minimized: false,
            is_maximized: false,
            is_full_screen: false,
            is_destroyed: false,
            is_loading: false,
            did: Vec::new(),
            listeners: Vec::new(),
        })))
    }

    pub fn change<Out>(&self, change: impl FnOnce(&mut WindowFacts) -> Out) -> Out {
        change(&mut self.0.lock().unwrap())
    }

    pub fn did(&self) -> Vec<String> {
        self.change(|window| window.did.clone())
    }

    pub fn finish_load(&self) {
        for listener in self.change(|window| std::mem::take(&mut window.listeners)) {
            listener();
        }
    }
}

impl AppWindow for FakeAppWindow {
    fn is_destroyed(&self) -> bool {
        self.change(|window| window.is_destroyed)
    }
    fn is_minimized(&self) -> bool {
        self.change(|window| window.is_minimized)
    }
    fn is_full_screen(&self) -> bool {
        self.change(|window| window.is_full_screen)
    }
    fn leave_full_screen(&self) {
        self.change(|window| {
            window.is_full_screen = false;
            window.did.push("leave full screen".to_owned());
        });
    }
    fn is_maximized(&self) -> bool {
        self.change(|window| window.is_maximized)
    }
    fn unmaximize(&self) {
        self.change(|window| {
            window.is_maximized = false;
            window.did.push("unmaximize".to_owned());
        });
    }
    fn bounds(&self) -> ScreenRect {
        self.change(|window| window.bounds)
    }
    fn normal_bounds(&self) -> ScreenRect {
        SCREEN.work_area
    }
    fn content_size(&self) -> ViewportSize {
        self.change(|window| window.content)
    }
    fn set_content_size(&self, size: ViewportSize) {
        self.change(|window| {
            window.content = size;
            window.bounds.width = size.width + window.frame.width;
            window.bounds.height = size.height + window.frame.height;
            window
                .did
                .push(format!("size {}x{}", size.width, size.height));
        });
    }
    fn set_position(&self, x: f64, y: f64) {
        self.change(|window| {
            (window.bounds.x, window.bounds.y) = (x, y);
            window.did.push(format!("move {x},{y}"));
        });
    }
    fn display(&self) -> Option<Display> {
        self.change(|window| window.display)
    }
}

impl PopOutWindow for FakeAppWindow {
    fn maximize(&self) {
        self.change(|window| {
            window.is_maximized = true;
            window.did.push("maximize".to_owned());
        });
    }
    fn is_loading(&self) -> bool {
        self.change(|window| window.is_loading)
    }
    fn when_loaded(&self, listener: Box<dyn FnOnce() + Send>) {
        self.change(|window| window.listeners.push(listener));
    }
    fn request_navigate(&self, owner_key: &str, url: &str) {
        self.change(|window| window.did.push(format!("navigate {owner_key} {url}")));
    }
}

type Hook = Arc<dyn Fn() + Send + Sync>;

/// The Browser pop-out windows that are open.
#[derive(Default)]
pub struct FakePopOuts {
    open: Mutex<Vec<(PopOutOwner, Arc<FakeAppWindow>)>>,
    /// `focus task-1`, `open task-1`, `close task-1`, `hold task-1`.
    pub did: Mutex<Vec<String>>,
    /// How many hold the saved size back now.
    pub held: Arc<AtomicUsize>,
    pub command_terminals: Mutex<Vec<String>>,
    /// What an open ends with instead of a window.
    pub refuses: Mutex<Option<Result<(), &'static str>>>,
    on_open: Mutex<Option<Hook>>,
    on_close: Mutex<Option<Hook>>,
}

pub fn owner_of(project_id: &str, owner_key: &str) -> PopOutOwner {
    PopOutOwner {
        project_id: project_id.to_owned(),
        owner_key: owner_key.to_owned(),
    }
}

impl FakePopOuts {
    pub fn add(&self, project_id: &str, owner_key: &str, window: &Arc<FakeAppWindow>) {
        let owner = owner_of(project_id, owner_key);
        self.open.lock().unwrap().push((owner, Arc::clone(window)));
    }

    pub fn when_opened(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.on_open.lock().unwrap() = Some(Arc::new(hook));
    }

    pub fn when_closed(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.on_close.lock().unwrap() = Some(Arc::new(hook));
    }

    pub fn window(&self, project_id: &str, owner_key: &str) -> Option<Arc<FakeAppWindow>> {
        let owner = owner_of(project_id, owner_key);
        let open = self.open.lock().unwrap();
        let (_, window) = open.iter().find(|(of, _)| *of == owner)?;
        Some(Arc::clone(window))
    }

    /// The user closed it.
    pub fn forget(&self, project_id: &str, owner_key: &str) {
        let owner = owner_of(project_id, owner_key);
        self.open.lock().unwrap().retain(|(of, _)| *of != owner);
    }

    pub fn did(&self) -> Vec<String> {
        self.did.lock().unwrap().clone()
    }

    fn note(&self, what: &str, owner: &PopOutOwner) {
        self.did
            .lock()
            .unwrap()
            .push(format!("{what} {}", owner.owner_key));
    }
}

impl PopOutWindows for FakePopOuts {
    fn window_for(&self, owner: &PopOutOwner) -> Option<Arc<dyn PopOutWindow>> {
        let window = self.window(&owner.project_id, &owner.owner_key)?;
        Some(window)
    }
    fn focus(&self, owner: &PopOutOwner) {
        self.note("focus", owner);
    }
    fn open(&self, owner: &PopOutOwner) -> Result<Option<Arc<dyn PopOutWindow>>, CommandError> {
        self.note("open", owner);
        if let Some(refusal) = *self.refuses.lock().unwrap() {
            return refusal.map(|()| None).map_err(CommandError::new);
        }
        self.add(
            &owner.project_id,
            &owner.owner_key,
            &FakeAppWindow::sized(1280.0, 800.0),
        );
        let hook = self.on_open.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook();
        }
        Ok(self.window_for(owner))
    }
    fn close(&self, owner: &PopOutOwner) {
        self.note("close", owner);
        self.open.lock().unwrap().retain(|(of, _)| of != owner);
        let hook = self.on_close.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook();
        }
    }
    fn suppress_bounds_save(&self, owner: &PopOutOwner) -> Subscription {
        self.note("hold", owner);
        self.held.fetch_add(1, Ordering::SeqCst);
        let held = Arc::clone(&self.held);
        Subscription::new(OnDrop(move || {
            held.fetch_sub(1, Ordering::SeqCst);
        }))
    }
    fn has_command_terminal(&self, project_id: &str) -> bool {
        let projects = self.command_terminals.lock().unwrap();
        projects.iter().any(|project| project == project_id)
    }
}

/// Every page is in one window, which is much larger than a pane.
pub struct FakePlaces {
    pub window: Mutex<Option<Arc<FakeAppWindow>>>,
    pub zoom: Mutex<f64>,
    /// What a measurement of the pane ends with, and after how long.
    pub pane: Mutex<(u64, Option<ViewportSize>)>,
    pub measured: AtomicUsize,
}

impl Default for FakePlaces {
    fn default() -> Self {
        Self {
            window: Mutex::new(Some(FakeAppWindow::sized(2545.0, 1272.0))),
            zoom: Mutex::new(1.0),
            pane: Mutex::new((0, None)),
            measured: AtomicUsize::new(0),
        }
    }
}

impl PanePlaces for FakePlaces {
    fn window_of(&self, _guest: &Guest) -> Option<Arc<dyn AppWindow>> {
        let window = self.window.lock().unwrap().clone()?;
        Some(window)
    }
    fn primary_display(&self) -> Option<Display> {
        Some(SCREEN)
    }
    fn host_zoom(&self, _guest: &Guest) -> f64 {
        *self.zoom.lock().unwrap()
    }
    fn measure_pane(&self, _guest: &Guest) -> PaneSizeReply {
        self.measured.fetch_add(1, Ordering::SeqCst);
        let (after, pane) = *self.pane.lock().unwrap();
        Box::pin(async move {
            sleep(Duration::from_millis(after)).await;
            pane
        })
    }
}
