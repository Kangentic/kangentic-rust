//! The app's windows, as the browser's parts with threads of their own see them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_browser_cdp::{CommandError, Subscription};
use kangentic_browser_sessions::app_windows::{
    AppWindow, Display, PanePlaces, PaneSizeReply, ScreenRect,
};
use kangentic_browser_sessions::guest_stores::ViewportSize;
use kangentic_browser_sessions::guests::Guest;
use kangentic_browser_sessions::pop_out::{PopOutOwner, PopOutWindow, PopOutWindows};
use kangentic_ipc_handlers::app::Background;
use kangentic_ipc_handlers::main_thread::MainThread;
use kangentic_pop_out::{BoundsSaveHold, OpenOptions, PopOutWindowManager, display_matching};
use kangentic_program::displays::{as_displays, rect};
use kangentic_shared_domain::browser::parse_command_terminal_browser_owner;
use kangentic_shared_types::{
    Number, PopOutDescriptor, PopOutProjectParams, PopOutTaskDetailParams, PopOutTaskParams, ipc,
};
use serde_json::json;

use super::shown::ShownPanes;
use kangentic_app_link::pane_messages::PaneOwner;
use kangentic_app_link::window_messages::{
    Desks, Happened, Place, Standing, WindowAct, WindowCall,
};
use kangentic_window::desktop::Desktop;
use kangentic_window::link::WindowLink;
use kangentic_window::pushes::Pushes;

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing under these locks can be left half written.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

type OnceLoaded = Box<dyn FnOnce() + Send>;

/// Which pages do not hear the core yet, and what waits for them.
#[derive(Default)]
struct Loading(Mutex<HashMap<u32, Vec<OnceLoaded>>>);

impl Loading {
    fn happened(&self, page: u32, what: Happened) {
        match what {
            Happened::StartedLoading => {
                held(&self.0).entry(page).or_default();
            }
            Happened::Hears => {
                let waiting = held(&self.0).remove(&page);
                for then in waiting.into_iter().flatten() {
                    then();
                }
            }
            Happened::Closed => {
                held(&self.0).remove(&page);
            }
            _ => {}
        }
    }

    fn is_loading(&self, page: u32) -> bool {
        held(&self.0).contains_key(&page)
    }

    /// At once for a page that has loaded since somebody asked whether it does.
    fn when_loaded(&self, page: u32, then: OnceLoaded) {
        let mut pages = held(&self.0);
        if let Some(waiting) = pages.get_mut(&page) {
            waiting.push(then);
        } else {
            drop(pages);
            then();
        }
    }
}

/// One window of the app, from any thread.
struct WindowOf {
    link: WindowLink,
    pushes: Pushes,
    loading: Arc<Loading>,
    /// None is the main one.
    page: Option<u32>,
}

impl WindowOf {
    fn standing(&self) -> Standing {
        self.link.standing(self.page).unwrap_or_default()
    }

    fn act(&self, act: WindowAct) {
        let page = self.page;
        self.link.tell(WindowCall::OnWindow { page, act });
    }

    fn put_at(&self, place: Place) {
        // Nothing of the browser moves the main window.
        if let Some(page) = self.page {
            self.link.tell(WindowCall::SetPlace { page, place });
            self.link.placed(page, place);
        }
    }
}

fn screen_rect(place: Place) -> ScreenRect {
    ScreenRect {
        x: place.x,
        y: place.y,
        width: place.width,
        height: place.height,
    }
}

impl AppWindow for WindowOf {
    fn is_destroyed(&self) -> bool {
        self.link.standing(self.page).is_none()
    }

    fn is_minimized(&self) -> bool {
        self.standing().minimized
    }

    fn is_full_screen(&self) -> bool {
        self.standing().full_screen
    }

    fn leave_full_screen(&self) {
        self.act(WindowAct::LeaveFullScreen);
        self.link
            .changed(self.page, |standing| standing.full_screen = false);
    }

    fn is_maximized(&self) -> bool {
        self.standing().maximized
    }

    fn unmaximize(&self) {
        self.act(WindowAct::Unmaximize);
        let normal = self.link.normal_place(self.page);
        self.link.changed(self.page, |standing| {
            standing.maximized = false;
            if let Some(normal) = normal {
                standing.content.0 += normal.width - standing.bounds.width;
                standing.content.1 += normal.height - standing.bounds.height;
                standing.bounds = normal;
            }
        });
    }

    fn bounds(&self) -> ScreenRect {
        screen_rect(self.standing().bounds)
    }

    fn normal_bounds(&self) -> ScreenRect {
        let normal = self.link.normal_place(self.page);
        screen_rect(normal.unwrap_or_else(|| self.standing().bounds))
    }

    fn content_size(&self) -> ViewportSize {
        let (width, height) = self.standing().content;
        ViewportSize { width, height }
    }

    fn set_content_size(&self, size: ViewportSize) {
        let now = self.standing();
        self.put_at(Place {
            width: now.bounds.width + size.width - now.content.0,
            height: now.bounds.height + size.height - now.content.1,
            ..now.bounds
        });
    }

    fn set_position(&self, x: f64, y: f64) {
        let bounds = self.standing().bounds;
        self.put_at(Place { x, y, ..bounds });
    }

    fn display(&self) -> Option<Display> {
        let bounds = self.link.standing(self.page)?.bounds;
        let desks = desks(&self.link)?;
        let displays = as_displays(&desks);
        let (number, _) = display_matching(&displays, rect(bounds))?;
        display_at(&desks, number)
    }
}

fn desks(link: &WindowLink) -> Option<Desks> {
    link.ask_now(WindowCall::Displays).ok()
}

fn display_at(desks: &Desks, number: usize) -> Option<Display> {
    let display = desks.displays.get(number)?;
    Some(Display {
        work_area: screen_rect(display.work_area),
        scale_factor: display.scale,
    })
}

impl PopOutWindow for WindowOf {
    fn maximize(&self) {
        self.act(WindowAct::Maximize);
        self.link
            .changed(self.page, |standing| standing.maximized = true);
    }

    fn is_loading(&self) -> bool {
        self.page.is_some_and(|page| self.loading.is_loading(page))
    }

    fn when_loaded(&self, listener: OnceLoaded) {
        if let Some(page) = self.page {
            self.loading.when_loaded(page, listener);
        }
    }

    fn request_navigate(&self, owner_key: &str, url: &str) {
        if let Some(page) = self.page {
            let values = [json!(owner_key), json!(url)];
            self.pushes
                .send_to(page, ipc::BROWSER_NAVIGATE_REQUEST, &values);
        }
    }
}

/// The windows beside the main one, on the thread they belong to.
struct Beside {
    manager: Rc<PopOutWindowManager>,
    holds: RefCell<HashMap<u64, BoundsSaveHold>>,
    last_hold: Cell<u64>,
}

/// Lets a place be saved again.
struct Hold {
    desk: MainThread<Beside>,
    number: u64,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let number = self.number;
        self.desk.tell(move |beside| {
            // It runs code of the manager when it goes.
            let hold = beside.holds.borrow_mut().remove(&number);
            drop(hold);
        });
    }
}

/// `popOutWindowManager`, for the browser's parts.
pub struct WindowsOfBrowser {
    link: WindowLink,
    pushes: Pushes,
    loading: Arc<Loading>,
    desk: MainThread<Beside>,
    /// The desk holds it for as long as the core runs.
    _beside: Mutex<()>,
}

impl WindowsOfBrowser {
    /// Must be called on the desk's thread. What it keeps there is kept by `desktop`'s listener.
    pub fn new(
        desktop: &Desktop,
        pushes: &Pushes,
        manager: &Rc<PopOutWindowManager>,
        background: &dyn Background,
    ) -> Self {
        let beside = Rc::new(Beside {
            manager: Rc::clone(manager),
            holds: RefCell::default(),
            last_hold: Cell::default(),
        });
        let desk = MainThread::of(&beside, background);
        let loading = Arc::<Loading>::default();
        let heard = Arc::clone(&loading);
        desktop.on_happened(Rc::new(move |page, what| {
            let _kept = &beside;
            if let Some(page) = page {
                heard.happened(page, what);
            }
        }));
        Self {
            link: desktop.link.clone(),
            pushes: pushes.clone(),
            loading,
            desk,
            _beside: Mutex::default(),
        }
    }

    /// The pages of the windows beside the main one that show this owner's browser.
    pub fn pages_of(&self, owner: &PaneOwner) -> Vec<u32> {
        let (project, key) = (owner.project_id.clone(), owner.key.clone());
        self.desk.ask(Vec::new(), move |beside| {
            let whole = match parse_command_terminal_browser_owner(&key) {
                Some(terminal) => terminals_of(terminal.project_id),
                None => task_of(&project, &key),
            };
            let of_browser = browser_of(&PopOutOwner {
                project_id: project,
                owner_key: key,
            });
            let windows = [of_browser, whole].into_iter();
            let windows = windows.filter_map(|window| beside.manager.window_for(&window));
            windows.map(|window| window.web_contents_id()).collect()
        })
    }

    fn window(&self, page: Option<u32>) -> WindowOf {
        WindowOf {
            link: self.link.clone(),
            pushes: self.pushes.clone(),
            loading: Arc::clone(&self.loading),
            page,
        }
    }
}

fn browser_of(owner: &PopOutOwner) -> PopOutDescriptor {
    PopOutDescriptor::Browser(PopOutTaskParams {
        task_id: owner.owner_key.clone(),
        project_id: owner.project_id.clone(),
    })
}

/// A window is found by its ids alone, so the names stay empty here.
fn terminals_of(project_id: &str) -> PopOutDescriptor {
    PopOutDescriptor::CommandTerminal(PopOutProjectParams {
        project_id: project_id.to_owned(),
        project_name: String::new(),
        focus_session_id: None,
    })
}

fn task_of(project_id: &str, task_id: &str) -> PopOutDescriptor {
    PopOutDescriptor::TaskDetail(PopOutTaskDetailParams {
        task_id: task_id.to_owned(),
        project_id: project_id.to_owned(),
        artifacts_view: None,
        artifact_id: None,
        version: None,
        place: None,
        task_display_id: Number::new(0.0),
        task_title: String::new(),
    })
}

impl PopOutWindows for WindowsOfBrowser {
    fn window_for(&self, owner: &PopOutOwner) -> Option<Arc<dyn PopOutWindow>> {
        let browser = browser_of(owner);
        let page = self.desk.ask(None, move |beside| {
            let window = beside.manager.window_for(&browser)?;
            Some(window.web_contents_id())
        })?;
        Some(Arc::new(self.window(Some(page))))
    }

    fn focus(&self, owner: &PopOutOwner) {
        let browser = browser_of(owner);
        self.desk.tell(move |beside| {
            beside.manager.focus(&browser, None);
        });
    }

    fn open(&self, owner: &PopOutOwner) -> Result<Option<Arc<dyn PopOutWindow>>, CommandError> {
        let browser = browser_of(owner);
        let gone = Err("the app is closing".to_owned());
        let opened = self.desk.ask(gone, move |beside| {
            // An agent asks for it, so it takes no focus and stays where it was last.
            let opened = beside.manager.open(
                browser,
                OpenOptions {
                    focus: false,
                    ..OpenOptions::default()
                },
            );
            match opened {
                Ok(window) => Ok(window.map(|window| window.web_contents_id())),
                Err(error) => Err(error.to_string()),
            }
        });
        let page = opened.map_err(CommandError::new)?;
        if let Some(page) = page {
            // The window tells of its page a moment later.
            self.loading.happened(page, Happened::StartedLoading);
        }
        Ok(page.map(|page| Arc::new(self.window(Some(page))) as Arc<dyn PopOutWindow>))
    }

    fn close(&self, owner: &PopOutOwner) {
        let browser = browser_of(owner);
        self.desk.tell(move |beside| beside.manager.close(&browser));
    }

    fn suppress_bounds_save(&self, owner: &PopOutOwner) -> Subscription {
        let browser = browser_of(owner);
        let number = self.desk.ask(0, move |beside| {
            let number = beside.last_hold.get() + 1;
            beside.last_hold.set(number);
            let hold = beside.manager.suppress_bounds_save(&browser);
            beside.holds.borrow_mut().insert(number, hold);
            number
        });
        let desk = self.desk.clone();
        Subscription::new(Hold { desk, number })
    }

    fn has_command_terminal(&self, project_id: &str) -> bool {
        let terminals = terminals_of(project_id);
        self.desk
            .ask(false, move |beside| beside.manager.has(&terminals))
    }
}

/// Where the panes are.
pub struct Places {
    pub windows: Arc<WindowsOfBrowser>,
    pub shown: Arc<ShownPanes>,
}

impl PanePlaces for Places {
    fn window_of(&self, guest: &Guest) -> Option<Arc<dyn AppWindow>> {
        let page = self.shown.get(guest.id)?.window();
        Some(Arc::new(self.windows.window(page)))
    }

    fn primary_display(&self) -> Option<Display> {
        display_at(&desks(&self.windows.link)?, 0)
    }

    /// The page of the app is never zoomed.
    fn host_zoom(&self, _guest: &Guest) -> f64 {
        1.0
    }

    /// The box of the pane in its page, which has the guest's number written on it.
    fn measure_pane(&self, guest: &Guest) -> PaneSizeReply {
        let Some(shown) = self.shown.get(guest.id) else {
            return Box::pin(async { None });
        };
        let script = format!(
            "(() => {{ const pane = document.querySelector('[data-guest=\"{}\"]'); \
             if (!pane) return null; \
             const box = pane.getBoundingClientRect(); \
             return [box.width, box.height]; }})()",
            guest.id
        );
        let page = shown.window();
        let measured = self
            .windows
            .link
            .ask::<Option<(f64, f64)>>(WindowCall::RunScript { page, script });
        Box::pin(async move {
            let (width, height) = measured.await.ok()??;
            Some(ViewportSize { width, height })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use kangentic_core_link::{Role, Services, Update, Window, claim};
    use kangentic_run_guard::RunGuard;
    use tempfile::TempDir;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use super::*;
    use kangentic_app_link::window_messages::{
        DisplayPlace, OpenedWindow, WindowAnswer, WindowAsks, WindowStands,
    };
    use kangentic_window::link::News;

    /// The second display, which begins where the first ends.
    const fn place_of_second(height: f64) -> Place {
        place(1920.0, 0.0, 1600.0, height)
    }

    const fn place(x: f64, y: f64, width: f64, height: f64) -> Place {
        Place {
            x,
            y,
            width,
            height,
        }
    }

    /// A window beside the main one, on the second of two displays.
    struct Beside {
        window: Arc<WindowOf>,
        program: Arc<Window>,
        told: UnboundedReceiver<WindowCall>,
        _news: UnboundedReceiver<News>,
        _folder: TempDir,
    }

    impl Beside {
        async fn stands(&self, now: Standing) {
            let page = self.window.page;
            let stands = WindowStands { page, now };
            self.program.request(&stands).await.unwrap();
        }

        /// What the window is told next, but for what is said of its panes.
        async fn hears(&mut self) -> WindowCall {
            let hears = async {
                loop {
                    let call = self.told.recv().await.unwrap();
                    if !matches!(call, WindowCall::Pane(_) | WindowCall::OpenWindow(_)) {
                        return call;
                    }
                }
            };
            tokio::time::timeout(Duration::from_secs(10), hears)
                .await
                .unwrap()
        }
    }

    async fn beside() -> Beside {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (link, news) = WindowLink::new(Arc::new(kangentic_browser_pane::UnavailablePanes));
        let mut services = Services::new();
        link.register(&mut services).unwrap();
        let claim = claim(&guard, Role::Core).unwrap();
        tokio::spawn(claim.serve(services, std::future::pending()));
        let program = Arc::new(Window::connect(&guard, Role::Core).await.unwrap());
        let mut asks = program.follow::<WindowAsks>().await.unwrap();
        assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));
        let (page, now) = (None, Standing::default());
        program.request(&WindowStands { page, now }).await.unwrap();
        let (tell, told) = unbounded_channel();
        let answering = Arc::clone(&program);
        tokio::spawn(async move {
            while let Ok(Update::Change { change, .. }) = asks.next().await {
                let display = |bounds: Place, scale| DisplayPlace {
                    bounds,
                    work_area: Place {
                        height: bounds.height - 40.0,
                        ..bounds
                    },
                    scale,
                };
                let answer = json!(Desks {
                    displays: vec![
                        display(place(0.0, 0.0, 1920.0, 1080.0), 1.0),
                        display(place_of_second(900.0), 1.5),
                    ],
                    platform: String::new(),
                });
                let _ = tell.send(change.call);
                let (id, answer) = (change.id, Ok(answer));
                if answering
                    .request(&WindowAnswer { id, answer })
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        let page = 3;
        let opened = OpenedWindow {
            page,
            title: String::new(),
            position: None,
            size: (1000.0, 700.0),
            min_size: (0.0, 0.0),
            background: String::new(),
            arguments: Vec::new(),
            popup: None,
        };
        let bounds = place(2100.0, 100.0, 1000.0, 700.0);
        link.open_window(opened, bounds);
        let window = Arc::new(WindowOf {
            link,
            pushes: Pushes::default(),
            loading: Arc::default(),
            page: Some(page),
        });
        let beside = Beside {
            window,
            program,
            told,
            _news: news,
            _folder: folder,
        };
        let now = Standing {
            bounds,
            content: (1000.0, 670.0),
            ..Standing::default()
        };
        beside.stands(now).await;
        beside
    }

    /// The size is the one of the page. The frame of the window is around it.
    // runs-here: the test is the window, and starts no process
    #[tokio::test(flavor = "multi_thread")]
    async fn a_window_takes_the_size_of_the_page_that_an_agent_asked_for() {
        let mut beside = beside().await;
        let window = Arc::clone(&beside.window);
        let size = ViewportSize {
            width: 800.0,
            height: 600.0,
        };
        window.set_content_size(size);
        assert_eq!(window.content_size(), size);
        let bounds = place(2100.0, 100.0, 800.0, 630.0);
        let expected = ScreenRect {
            x: 2100.0,
            y: 100.0,
            width: 800.0,
            height: 630.0,
        };
        assert_eq!(window.bounds(), expected);
        let (page, place) = (3, bounds);
        let expected = WindowCall::SetPlace { page, place };
        assert_eq!(beside.hears().await, expected);
        window.set_position(1950.0, 40.0);
        let moved = Place {
            x: 1950.0,
            y: 40.0,
            ..bounds
        };
        assert_eq!(window.bounds(), screen_rect(moved));
        let expected = WindowCall::SetPlace { page, place: moved };
        assert_eq!(beside.hears().await, expected);

        let work_area = place_of_second(860.0);
        // A question about the displays waits for its answer, which another thread hears.
        let asks = Arc::clone(&window);
        let display = tokio::spawn(async move { asks.display() }).await.unwrap();
        let expected = Display {
            work_area: screen_rect(work_area),
            scale_factor: 1.5,
        };
        assert_eq!(display, Some(expected));
        window.link.destroyed(3);
        assert!(window.is_destroyed() && window.display().is_none());
    }

    // runs-here: the test is the window, and starts no process
    #[tokio::test(flavor = "multi_thread")]
    async fn a_window_that_was_maximized_goes_back_to_where_it_was() {
        let mut beside = beside().await;
        let window = Arc::clone(&beside.window);
        let normal = window.bounds();
        window.maximize();
        assert!(window.is_maximized());
        let (page, act) = (Some(3), WindowAct::Maximize);
        let expected = WindowCall::OnWindow { page, act };
        assert_eq!(beside.hears().await, expected);
        let now = Standing {
            maximized: true,
            bounds: place_of_second(860.0),
            content: (1600.0, 830.0),
            ..Standing::default()
        };
        beside.stands(now).await;
        assert_eq!(window.normal_bounds(), normal);

        window.unmaximize();
        assert!(!window.is_maximized());
        assert_eq!(window.bounds(), normal);
        let expected = ViewportSize {
            width: 1000.0,
            height: 670.0,
        };
        assert_eq!(window.content_size(), expected);
        let act = WindowAct::Unmaximize;
        let expected = WindowCall::OnWindow { page, act };
        assert_eq!(beside.hears().await, expected);

        let now = Standing {
            full_screen: true,
            minimized: true,
            ..window.standing()
        };
        beside.stands(now).await;
        assert!(window.is_full_screen() && window.is_minimized());
        window.leave_full_screen();
        assert!(!window.is_full_screen());
        let act = WindowAct::LeaveFullScreen;
        let expected = WindowCall::OnWindow { page, act };
        assert_eq!(beside.hears().await, expected);
    }

    #[test]
    fn a_link_waits_until_the_page_of_its_window_hears() {
        let loading = Loading::default();
        let opened = Arc::new(Mutex::new(Vec::new()));
        let opens = |page, link: &'static str| {
            let opened = Arc::clone(&opened);
            loading.when_loaded(page, Box::new(move || held(&opened).push(link)));
        };
        loading.happened(3, Happened::StartedLoading);
        loading.happened(4, Happened::StartedLoading);
        opens(3, "first");
        opens(4, "never");
        assert!(loading.is_loading(3) && held(&opened).is_empty());
        loading.happened(4, Happened::Closed);
        loading.happened(3, Happened::Hears);
        assert!(!loading.is_loading(3));
        opens(3, "second");
        assert_eq!(*held(&opened), ["first", "second"]);
    }
}
