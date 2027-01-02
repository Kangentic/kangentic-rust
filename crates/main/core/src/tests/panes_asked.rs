//! The Browser panes that a page of the app shows, and the windows that they open. At the other end of the line stands the
//! window's program of these tests, whose panes only write down what they are told.
//!
//! What is expected of a pane and its popups is what Electron does with a `<webview>` in 0.74.0. Who may answer a box of
//! the browser is in `docs/architecture/embedded-browser/browser-pane.md`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_browser_pane::*;
use kangentic_browser_pane_link::{
    Back, MAIN_WINDOW, PaneNews, PaneServer, Said, Saying, window_of_page,
};
use kangentic_core_link::Follower;
use kangentic_shared_domain::browser::{browser_partition_for_owner, design_agent_browser_owner};
use kangentic_shared_types::{Number, PopOutDescriptor, PopOutTaskParams, ipc};
use kangentic_window_api::messages::browser::{
    ClosePaneByUser, EnsureJar, NavigatePopOut, OnNavigateRequest, RegisterPane, UnregisterPane,
};
use kangentic_window_api::messages::pop_out as pop_out_messages;

use super::tool_server_asked::Agent;
use super::*;
use crate::messages::PageHears;
use kangentic_app_link::pane_messages::{
    ActOnPane, ExpectPane, LoadInPane, OnPane, OpenPane, OpenedPane, PageAct, PaneOwner, PaneTells,
};
use kangentic_window_link::{
    ClaimPage, Desks, DisplayPlace, Happened, PanesSaid, Place, Standing, WindowAct, WindowAnswer,
    WindowAsks, WindowCall, WindowHappened, WindowStands,
};

mod kept;

const SITE: &str = "https://example.com/";

struct FakePane {
    client: Arc<dyn PaneClient>,
    /// How many ends the browser has told, of all its panes.
    ends: Arc<AtomicUsize>,
    is_closed: AtomicBool,
    /// Who hears the browser's own events.
    hears: Mutex<Vec<CdpEventSender>>,
    opened_in: WindowHandle,
    /// The windows it was moved to.
    moves: Mutex<Vec<WindowHandle>>,
    refuses_to_move: AtomicBool,
    /// A move stays unanswered.
    holds_moves: AtomicBool,
    held_moves: Mutex<Vec<ReplyTo<()>>>,
    /// Where it was told to go.
    addresses: Mutex<Vec<String>>,
    /// An agent's key stays unanswered, so that its drive goes on.
    holds_keys: AtomicBool,
    held_keys: Mutex<Vec<ReplyTo<String>>>,
    /// How many times it was told to load again.
    reloads: AtomicUsize,
}

impl FakePane {
    fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::SeqCst)
    }

    fn close(&self) {
        if !self.is_closed.swap(true, Ordering::SeqCst) {
            self.ends(PaneEvent::Closed);
        }
    }

    fn window(&self) -> WindowHandle {
        let moves = self.moves.lock().unwrap();
        moves.last().copied().unwrap_or(self.opened_in)
    }

    fn ends(&self, how: PaneEvent) {
        self.ends.fetch_add(1, Ordering::SeqCst);
        self.client.event(how);
    }

    fn person_presses(&self) {
        let press = json!({ "name": "tellSideButton", "payload": "down back" }).to_string();
        for hears in self.hears.lock().unwrap().iter() {
            hears.send("Runtime.bindingCalled".into(), None, press.clone());
        }
    }

    fn release_keys(&self) {
        self.holds_keys.store(false, Ordering::SeqCst);
        for to in self.held_keys.lock().unwrap().drain(..) {
            to.send(Ok("{}".to_owned()));
        }
    }
}

/// Whether the browser may show its box for a client certificate over this page.
fn may_show_box(pane: &FakePane) -> bool {
    let request = PermissionRequest::certificate_box("shop.example", 443);
    pane.client.permission(&request)
}

/// How the next pages are made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Makes {
    #[default]
    AtOnce,
    /// Once [`Browser::finish`] is called.
    Later,
    /// It has closed again before anybody has it.
    AndCloses,
    Fails,
}

type Late = (ReplyTo<Arc<dyn Pane>>, Arc<dyn Pane>);

#[derive(Default)]
struct Browser {
    makes: Mutex<Makes>,
    /// Without the pages that only read a jar that has no other. Those come and go by themselves.
    made: Mutex<Vec<Arc<FakePane>>>,
    ends: Arc<AtomicUsize>,
    late: Mutex<Vec<Late>>,
    /// What else the window's program was asked.
    asked: Mutex<Vec<WindowCall>>,
}

impl Browser {
    fn now_makes(&self, how: Makes) {
        *self.makes.lock().unwrap() = how;
    }

    fn count(&self) -> usize {
        self.made.lock().unwrap().len()
    }

    fn pane(&self, index: usize) -> Arc<FakePane> {
        Arc::clone(&self.made.lock().unwrap()[index])
    }

    fn make(&self, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        let how = *self.makes.lock().unwrap();
        if how == Makes::Fails {
            return Reply::ready(Err(PaneError::Closed));
        }
        let reads_a_jar = setup.place.bounds == Rect::new(0, 0, 1, 1);
        let pane = Arc::new(FakePane {
            opened_in: setup.place.window,
            client: setup.client,
            ends: Arc::clone(&self.ends),
            is_closed: AtomicBool::new(false),
            hears: Mutex::default(),
            moves: Mutex::default(),
            refuses_to_move: AtomicBool::new(false),
            holds_moves: AtomicBool::new(false),
            held_moves: Mutex::default(),
            addresses: Mutex::default(),
            holds_keys: AtomicBool::new(false),
            held_keys: Mutex::default(),
            reloads: AtomicUsize::new(0),
        });
        let held: Arc<dyn Pane> = Arc::new(Held(Arc::clone(&pane)));
        let answer = if how == Makes::Later {
            let (to, answer) = reply();
            self.late.lock().unwrap().push((to, held));
            answer
        } else {
            if how == Makes::AndCloses {
                pane.close();
            }
            Reply::ready(Ok(held))
        };
        if !reads_a_jar {
            self.made.lock().unwrap().push(pane);
        }
        answer
    }

    fn finish(&self) {
        for (to, pane) in self.late.lock().unwrap().drain(..) {
            to.send(Ok(pane));
        }
    }
}

/// What the app holds. The pane closes with it.
struct Held(Arc<FakePane>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.close();
    }
}

macro_rules! does_nothing {
    ($($name:ident($($argument:ty),*);)*) => {
        $(fn $name(&self, $(_: $argument),*) -> Reply<()> {
            Reply::ready(Ok(()))
        })*
    };
}

impl Pane for Held {
    does_nothing! {
        place(Rect); cut(Vec<Rect>); show(); hide(); raise(); focus(); window_moved(); navigate(&str);
        stop(); go_back(); go_forward(); set_zoom(f64); set_muted(bool); set_user_agent(&str);
    }
    fn reload(&self) -> Reply<()> {
        self.0.reloads.fetch_add(1, Ordering::SeqCst);
        Reply::ready(Ok(()))
    }
    fn move_to(&self, place: kangentic_browser_pane::Place) -> Reply<()> {
        assert!(!place.is_shown, "its new page says when it shows");
        if self.0.refuses_to_move.load(Ordering::SeqCst) {
            return Reply::ready(Err(PaneError::BadWindow));
        }
        self.0.moves.lock().unwrap().push(place.window);
        if self.0.holds_moves.load(Ordering::SeqCst) {
            let (to, answer) = reply();
            self.0.held_moves.lock().unwrap().push(to);
            return answer;
        }
        Reply::ready(Ok(()))
    }
    fn state(&self) -> PaneState {
        PaneState::default()
    }
    fn close(&self) -> Reply<()> {
        self.0.close();
        Reply::ready(Ok(()))
    }
    fn send(
        &self,
        _: Option<&str>,
        method: &str,
        members: Value,
    ) -> kangentic_browser_pane::Answer {
        if method == "Page.navigate" {
            let url = members["url"].as_str().unwrap().to_owned();
            self.0.addresses.lock().unwrap().push(url);
        }
        if method == "Input.dispatchKeyEvent" && self.0.holds_keys.load(Ordering::SeqCst) {
            let (to, answer) = reply();
            self.0.held_keys.lock().unwrap().push(to);
            return kangentic_browser_pane::Answer::from_text(answer);
        }
        kangentic_browser_pane::Answer::from_text(Reply::ready(Ok("{}".to_owned())))
    }
    fn events(&self, _: &[&str]) -> Reply<CdpEvents> {
        let (hears, events) = cdp_events(|| {});
        self.0.hears.lock().unwrap().push(hears);
        Reply::ready(Ok(events))
    }
}

struct Panes(Arc<Browser>);

impl PaneSystem for Panes {
    fn is_available(&self) -> bool {
        true
    }
    fn create(&self, _: &ProfileName, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        self.0.make(setup)
    }
    fn saved_profiles(&self) -> std::result::Result<Vec<SavedProfile>, PaneError> {
        Ok(Vec::new())
    }
    fn clear_profile(&self, _: &ProfileName) -> Reply<()> {
        Reply::ready(Ok(()))
    }
    fn delete_profile(&self, _: &ProfileName) -> Reply<()> {
        Reply::ready(Ok(()))
    }
    fn processes(&self) -> Reply<Vec<PaneProcess>> {
        Reply::ready(Ok(Vec::new()))
    }
    fn shut_down(&self) -> Reply<()> {
        Reply::ready(Ok(()))
    }
}

struct Opener(Arc<Browser>);

impl PopupOpener for Opener {
    fn open(self: Box<Self>, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        self.0.make(setup)
    }
}

/// And how many panes the core knows to be closed or crashed.
struct ToCore(Arc<Window>, Arc<AtomicUsize>);

impl Back for ToCore {
    fn say(&self, news: PaneNews) -> Saying {
        let (window, closed) = (Arc::clone(&self.0), Arc::clone(&self.1));
        let is_closing = |said: &&Said| {
            matches!(
                said,
                Said::Event {
                    event: PaneEvent::Closed | PaneEvent::ProcessFailed(_),
                    ..
                }
            )
        };
        let closing = news.said.iter().filter(is_closing).count();
        Box::pin(async move {
            let answer = window.request(&PanesSaid(news)).await.ok();
            closed.fetch_add(closing, Ordering::SeqCst);
            answer
        })
    }
}

struct SideWindow {
    page: u32,
    is_open: bool,
    was_shown: bool,
    /// It went with a page in it, closed or not.
    took_a_page: bool,
}

/// The windows beside the main one, in the order they were opened.
type Windows = Arc<Mutex<Vec<SideWindow>>>;

/// Does what the core asks of the window's program.
async fn play(
    window: Arc<Window>,
    mut asks: Follower<WindowAsks>,
    panes: PaneServer,
    browser: Arc<Browser>,
    windows: Windows,
) {
    while let Ok(Update::Change { change, .. }) = asks.next().await {
        let mut answer = Value::Null;
        match change.call {
            WindowCall::Displays => {
                let bounds = Place {
                    width: 1920.0,
                    height: 1080.0,
                    ..Place::default()
                };
                let display = DisplayPlace {
                    bounds,
                    work_area: bounds,
                    scale: 1.0,
                };
                let desks = Desks {
                    displays: vec![display],
                    platform: String::new(),
                };
                answer = json!(desks);
            }
            WindowCall::Pane(asked) => panes.take(asked),
            WindowCall::OpenWindow(opened) => windows.lock().unwrap().push(SideWindow {
                page: opened.page,
                is_open: true,
                was_shown: false,
                took_a_page: false,
            }),
            WindowCall::OnWindow {
                page: Some(page),
                act,
            } => {
                let mut windows = windows.lock().unwrap();
                for window in windows.iter_mut().filter(|window| window.page == page) {
                    match act {
                        WindowAct::Close | WindowAct::Destroy => {
                            let own = window_of_page(Some(page));
                            let made = browser.made.lock().unwrap();
                            window.took_a_page = made.iter().any(|pane| pane.window() == own);
                            window.is_open = false;
                        }
                        WindowAct::Show => window.was_shown = true,
                        _ => {}
                    }
                }
            }
            other => {
                if matches!(other, WindowCall::ShowMessage(_)) {
                    // The first of its buttons.
                    answer = json!(0);
                }
                browser.asked.lock().unwrap().push(other);
            }
        }
        let (id, answer) = (change.id, Ok(answer));
        if window.request(&WindowAnswer { id, answer }).await.is_err() {
            break;
        }
    }
}

struct App {
    guard: RunGuard,
    /// Which core this is.
    run: String,
    window: Arc<Window>,
    browser: Arc<Browser>,
    windows: Windows,
    known_ended: Arc<AtomicUsize>,
    core: tokio::task::JoinHandle<()>,
    _folder: TempDir,
}

impl App {
    async fn start() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let claim = claim(&guard, Role::Core).unwrap();
        let desk = DeskThread::start(&guard, Handle::current()).unwrap();
        let core = tokio::spawn(async move { serve(claim, &desk, String::new()).await.unwrap() });
        let window = Arc::new(Window::connect(&guard, Role::Core).await.unwrap());
        let mut asks = window.follow::<WindowAsks>().await.unwrap();
        let Update::Whole { state, .. } = asks.next().await.unwrap() else {
            panic!("the first update is the whole state");
        };
        let browser = Arc::new(Browser::default());
        let known_ended = Arc::<AtomicUsize>::default();
        let server = PaneServer::new(
            Arc::new(Panes(Arc::clone(&browser))),
            Arc::new(Some),
            Arc::new(ToCore(Arc::clone(&window), Arc::clone(&known_ended))),
            Handle::current(),
        );
        let windows = Windows::default();
        tokio::spawn(play(
            Arc::clone(&window),
            asks,
            server,
            Arc::clone(&browser),
            Arc::clone(&windows),
        ));
        let (page, now) = (None, Standing::default());
        window.request(&WindowStands { page, now }).await.unwrap();
        Self {
            guard,
            run: state.run,
            window,
            browser,
            windows,
            known_ended,
            core,
            _folder: folder,
        }
    }

    fn open(&self, key: u64) -> impl Future<Output = bool> + use<> {
        let window = Arc::clone(&self.window);
        let asked = OpenPane {
            key,
            src: SITE.to_owned(),
            partition: "persist:kng-p1-terminals".to_owned(),
            allows_popups: true,
            hears_frames: false,
            owner: None,
            loads_src: false,
        };
        async move { window.request(&asked).await.is_ok() }
    }

    /// The task's browser goes to a window of its own. Its page, which has the number that comes with it, is there too.
    async fn pop_out(&self) -> (u32, Window) {
        let descriptor = PopOutDescriptor::Browser(PopOutTaskParams {
            task_id: TASK.to_owned(),
            project_id: PROJECT.to_owned(),
        });
        let seed = None;
        let asked = pop_out_messages::Open { descriptor, seed };
        let pages = || {
            let windows = self.windows.lock().unwrap();
            windows.iter().map(|window| window.page).collect::<Vec<_>>()
        };
        let before = pages().len();
        assert!(self.window.request(&asked).await.unwrap());
        until("the window opens", || pages().len() > before).await;
        let page = pages()[before];
        let beside = Window::connect(&self.guard, Role::Core).await.unwrap();
        let run = self.run.clone();
        beside.request(&ClaimPage { run, page }).await.unwrap();
        (page, beside)
    }

    async fn project_path(&self) -> String {
        let current = self.window.request(&project_messages::GetCurrent {}).await;
        current.unwrap().unwrap().path
    }

    async fn project_id(&self) -> String {
        let current = self.window.request(&project_messages::GetCurrent {}).await;
        current.unwrap().unwrap().id
    }

    /// The page of the main window takes the pane with this key out.
    async fn closes_pane(&self, key: u64) {
        let act = PageAct::Close;
        self.window.request(&ActOnPane { key, act }).await.unwrap();
    }

    /// A popup of the first pane, once its window shows.
    async fn popup_shows(&self) -> Arc<FakePane> {
        let (panes, windows) = (self.browser.count(), self.open_windows().len());
        self.asks_for_window(0);
        until("the popup shows", || {
            let shown = self.windows.lock().unwrap();
            shown.get(windows).is_some_and(|window| window.was_shown)
        })
        .await;
        self.browser.pane(panes)
    }

    /// An agent presses a key in the task's browser, and the person presses in it at the same time. Answers what may
    /// show a box meanwhile.
    async fn while_agent_types(
        &self,
        agent: &Agent,
        page: &FakePane,
        popup: &FakePane,
    ) -> [bool; 2] {
        page.holds_keys.store(true, Ordering::SeqCst);
        let asked = json!({ "taskId": TASK, "keys": "a" });
        let types = agent.does("kangentic_browser_keypress", asked);
        let meanwhile = async {
            until("the agent's key reaches the page", || {
                !page.held_keys.lock().unwrap().is_empty()
            })
            .await;
            page.person_presses();
            let may = [may_show_box(page), may_show_box(popup)];
            page.release_keys();
            may
        };
        tokio::join!(types, meanwhile).1
    }

    async fn window_closes(&self, page: u32) {
        let (page, what) = (Some(page), Happened::Closed);
        self.window
            .request(&WindowHappened { page, what })
            .await
            .unwrap();
    }

    /// Whether the core still knows a pane of the page.
    async fn has(&self, key: u64) -> bool {
        let url = SITE.to_owned();
        let asked = LoadInPane { key, url };
        let load = self.window.request(&asked);
        // The browser of these tests never says that a page has loaded, so one that is there gives no answer.
        match tokio::time::timeout(Duration::from_millis(300), load).await {
            Ok(Err(refused)) => {
                let refused = format!("{refused:?}");
                assert!(refused.contains("Object has been destroyed"), "{refused}");
                false
            }
            Ok(Ok(())) | Err(_) => true,
        }
    }

    /// The page of this pane asks for a window.
    fn asks_for_window(&self, pane: usize) {
        let opener = Box::new(Opener(Arc::clone(&self.browser)));
        let request = PopupRequest::new(SITE.to_owned(), true, Some((500, 600)), opener);
        self.browser.pane(pane).client.popup(request);
    }

    fn open_windows(&self) -> Vec<bool> {
        let windows = self.windows.lock().unwrap();
        windows.iter().map(|window| window.is_open).collect()
    }

    fn knows_all_ends(&self) -> bool {
        self.known_ended.load(Ordering::SeqCst) == self.browser.ends.load(Ordering::SeqCst)
    }

    fn closed_panes(&self) -> Vec<bool> {
        let made = self.browser.made.lock().unwrap();
        made.iter().map(|pane| pane.is_closed()).collect()
    }

    async fn end(self) {
        let _ = self.window.request(&StopCore {}).await;
        self.core.await.unwrap();
    }
}

const PROJECT: &str = "p1";
const TASK: &str = "task-1";

/// The page of this window shows the browser of the task.
async fn opens(window: &Window, key: u64) -> OpenedPane {
    opens_at(window, key, None).await
}

/// Or a link in it that somebody clicked.
async fn opens_at(window: &Window, key: u64, link: Option<&str>) -> OpenedPane {
    let asked = OpenPane {
        src: link.unwrap_or(SITE).to_owned(),
        loads_src: link.is_some(),
        ..of_task(key, PROJECT, "persist:kng-p1-task-1")
    };
    let opened = window.request(&asked).await.unwrap();
    registers(window, opened, PROJECT, "showing").await;
    opened
}

/// The task's browser in a project, in this cookie jar.
fn of_task(key: u64, project: &str, partition: &str) -> OpenPane {
    OpenPane {
        key,
        src: SITE.to_owned(),
        partition: partition.to_owned(),
        allows_popups: true,
        hears_frames: false,
        owner: Some(PaneOwner {
            project_id: project.to_owned(),
            key: TASK.to_owned(),
        }),
        loads_src: false,
    }
}

/// The page of the app says where the pane of the task stands.
async fn registers(window: &Window, opened: OpenedPane, project: &str, visibility: &str) {
    let registers: RegisterPane = message(json!({ "input": {
        "sessionId": "0b8f5f0e-6d0c-4f0f-9d5c-2f1f6f3f7a11",
        "taskId": TASK,
        "projectId": project,
        "webContentsId": opened.guest,
        "url": SITE,
        "visibility": visibility,
    } }));
    window.request(&registers).await.unwrap();
}

/// As a page does that takes its pane out.
async fn takes_out(window: &Window, key: u64, opened: OpenedPane) {
    let web_contents_id = Number::from(opened.guest);
    window
        .request(&UnregisterPane { web_contents_id })
        .await
        .unwrap();
    let act = PageAct::Close;
    window.request(&ActOnPane { key, act }).await.unwrap();
}

async fn until(what: &str, is_so: impl Fn() -> bool) {
    let waiting = async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let waited = tokio::time::timeout(Duration::from_secs(30), waiting).await;
    assert!(waited.is_ok(), "never: {what}");
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_pane_goes_with_its_page_even_while_it_is_made() {
    let app = App::start().await;
    assert!(app.open(1).await);
    assert!(app.has(1).await);
    let act = PageAct::Close;
    app.window
        .request(&ActOnPane { key: 1, act })
        .await
        .unwrap();
    until("the pane is closed", || app.closed_panes() == [true]).await;
    assert!(!app.has(1).await);

    // It closes before the core has it.
    app.browser.now_makes(Makes::AndCloses);
    assert!(!app.open(2).await);
    assert!(!app.has(2).await);

    // The page loads again before the core has it.
    app.browser.now_makes(Makes::Later);
    let opening = tokio::spawn(app.open(3));
    until("the browser makes a pane", || app.browser.count() == 3).await;
    let (page, what) = (None, Happened::StartedLoading);
    app.window
        .request(&WindowHappened { page, what })
        .await
        .unwrap();
    // Until the desk has heard it. The messages of a page wait for their turn there.
    app.window
        .request(&project_messages::GetCurrent {})
        .await
        .unwrap();
    app.browser.finish();
    assert!(!opening.await.unwrap());
    until("no pane is left", || app.closed_panes() == [true; 3]).await;
    app.end().await;
}

/// The page of a pane is made while the sign-ins of its project come to the jar, and the pane takes that page.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_pane_takes_the_page_that_was_made_while_its_jar_was_filled() {
    let app = App::start().await;
    let ensure = async || {
        let (task_id, project_id) = ("terminals".to_owned(), Some("p1".to_owned()));
        app.window
            .request(&EnsureJar {
                task_id,
                project_id,
            })
            .await
    };
    let made = || app.browser.made.lock().unwrap().clone();
    // The jar can be filled before the page is there.
    ensure().await.unwrap();
    until("a page is made ahead", || made().len() == 1).await;
    assert!(app.open(1).await);
    assert!(app.has(1).await);
    assert_eq!((made().len(), made()[0].is_closed()), (1, false));
    let act = PageAct::Close;
    app.window
        .request(&ActOnPane { key: 1, act })
        .await
        .unwrap();
    until("the pane is closed", || made()[0].is_closed()).await;

    // One that has ended meanwhile is no use.
    ensure().await.unwrap();
    until("the next is made ahead", || made().len() == 2).await;
    made()[1].close();
    until("the core knows it", || app.knows_all_ends()).await;
    assert!(app.open(2).await);
    assert_eq!(made().len(), 3);
    assert!(app.has(2).await);

    // And one that nobody asks for goes with the page of the app.
    ensure().await.unwrap();
    until("one more is made ahead", || made().len() == 4).await;
    assert!(!made()[3].is_closed());
    let (page, what) = (None, Happened::StartedLoading);
    app.window
        .request(&WindowHappened { page, what })
        .await
        .unwrap();
    until("the page made ahead is closed", || made()[3].is_closed()).await;
    app.end().await;
}

/// While the list of artifacts shows, the page for the next one is there already.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_pane_that_is_expected_is_made_before_it_is_asked_for() {
    let app = App::start().await;
    let expect = async |is_expected| {
        let partition = "persist:kng-p1-terminals".to_owned();
        let asked = ExpectPane {
            partition,
            is_expected,
        };
        app.window.request(&asked).await.unwrap();
    };
    expect(true).await;
    until("one is made ahead", || app.browser.count() == 1).await;
    // The list goes because the pane opens.
    expect(false).await;
    assert!(app.open(1).await);
    assert!(app.has(1).await);
    assert_eq!((app.browser.count(), app.closed_panes()), (1, vec![false]));

    // Two windows of tasks show a list, and one page is enough for both.
    expect(true).await;
    expect(true).await;
    until("one more is made", || app.browser.count() == 2).await;
    assert_eq!(app.closed_panes(), [false, false]);

    // Both go with the page of the app, and nothing is expected any more.
    let (page, what) = (None, Happened::StartedLoading);
    app.window
        .request(&WindowHappened { page, what })
        .await
        .unwrap();
    until("both are closed", || app.closed_panes() == [true, true]).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(app.browser.count(), 2);
    app.end().await;
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_side_button_over_a_page_is_told_and_comes_up_with_the_pane() {
    let app = App::start().await;
    let mut pushes = app.window.follow::<AppPushes>().await.unwrap();
    assert!(app.open(1).await);
    let pane = app.browser.pane(0);
    until("the core listens", || {
        !pane.hears.lock().unwrap().is_empty()
    })
    .await;
    let press = json!({ "name": "tellSideButton", "payload": "down back" }).to_string();
    for hears in pane.hears.lock().unwrap().iter() {
        hears.send("Runtime.bindingCalled".into(), None, press.clone());
    }
    let mut next = async || loop {
        if let Update::Change { change, .. } = pushes.next().await.unwrap()
            && change.channel == ipc::BROWSER_GUEST_MOUSE_BUTTON
        {
            let event = change.params["event"].clone();
            break (event["button"].clone(), event["phase"].clone());
        }
    };
    let limit = Duration::from_secs(30);
    let told = tokio::time::timeout(limit, next()).await.unwrap();
    assert_eq!(told, (json!("back"), json!("down")));
    let act = PageAct::Close;
    app.window
        .request(&ActOnPane { key: 1, act })
        .await
        .unwrap();
    let told = tokio::time::timeout(limit, next()).await.unwrap();
    assert_eq!(told, (json!("back"), json!("up")));
    app.end().await;
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_goes_only_where_a_web_page_may() {
    let app = App::start().await;
    assert!(app.open(1).await);
    let client = Arc::clone(&app.browser.pane(0).client);
    let asked = tokio::task::spawn_blocking(move || {
        [
            SITE,
            "http://localhost:3000/",
            "file:///etc/hosts",
            "javascript:alert(1)",
        ]
        .map(|url| {
            client.navigation(&NavigationRequest {
                url: url.to_owned(),
                is_user_initiated: true,
                is_redirect: false,
            })
        })
    });
    assert_eq!(asked.await.unwrap(), [true, true, false, false]);
    app.end().await;
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn the_windows_of_a_page_close_with_the_page_that_opened_them() {
    let app = App::start().await;
    assert!(app.open(1).await);

    // One that fails to open does not count for the four that a pane may have.
    app.browser.now_makes(Makes::Fails);
    for count in 1..=5 {
        app.asks_for_window(0);
        until("the window that failed is gone", || {
            app.open_windows() == vec![false; count]
        })
        .await;
    }
    app.browser.now_makes(Makes::AtOnce);

    app.asks_for_window(0);
    until("the first popup", || app.browser.count() == 2).await;
    app.asks_for_window(0);
    until("the second popup", || app.browser.count() == 3).await;
    // What a popup asks counts once the core knows it, and then its window shows.
    until("the first popup shows", || {
        app.windows.lock().unwrap()[5].was_shown
    })
    .await;
    app.asks_for_window(1);
    until("the first popup opens one", || app.browser.count() == 4).await;

    // The first popup closes itself. The one it opened goes too, and the other stays.
    app.browser.pane(1).client.event(PaneEvent::CloseRequested);
    until("two popups are closed", || {
        app.closed_panes() == [false, true, false, true]
    })
    .await;
    until("their windows are gone", || {
        app.open_windows()[5..] == [false, true, false]
    })
    .await;

    let act = PageAct::Close;
    app.window
        .request(&ActOnPane { key: 1, act })
        .await
        .unwrap();
    until("everything is closed", || {
        app.closed_panes() == [true; 4] && !app.open_windows().contains(&true)
    })
    .await;
    let took_a_page = |window: &SideWindow| window.took_a_page;
    assert!(!app.windows.lock().unwrap().iter().any(took_a_page));
    app.end().await;
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_window_whose_page_cannot_leave_it_closes_all_the_same() {
    let app = App::start().await;
    assert!(app.open(1).await);
    app.asks_for_window(0);
    until("the popup shows", || {
        let windows = app.windows.lock().unwrap();
        windows.first().is_some_and(|window| window.was_shown)
    })
    .await;
    let popup = app.browser.pane(1);
    popup.refuses_to_move.store(true, Ordering::SeqCst);
    popup.client.event(PaneEvent::CloseRequested);
    until("the popup is gone", || {
        app.closed_panes() == [false, true] && app.open_windows() == [false]
    })
    .await;
    assert!(app.windows.lock().unwrap()[0].took_a_page);
    app.end().await;
}

/// The jar is not the one that the drive marks as the agent's, so only the drive itself is in the way.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn no_box_for_a_certificate_shows_while_an_agent_drives_the_page() {
    let app = App::start().await;
    let agent = Agent::at(app.project_path().await).await;
    let project = app.project_id().await;
    let asked = of_task(1, &project, "persist:kng-p1-terminals");
    let opened = app.window.request(&asked).await.unwrap();
    registers(&app.window, opened, &project, "showing").await;
    let page = app.browser.pane(0);
    let popup = app.popup_shows().await;
    assert_eq!([may_show_box(&page), may_show_box(&popup)], [true, true]);
    // All else that a popup asks goes by the rule of every page.
    let may = |kind| {
        let url = SITE.to_owned();
        popup.client.permission(&PermissionRequest { url, kind })
    };
    assert!(may(PermissionKind::Autoplay) && !may(PermissionKind::Camera));

    // The person presses in the page meanwhile, and it stays the agent's.
    let during = app.while_agent_types(&agent, &page, &popup).await;
    assert_eq!(during, [false, false]);
    assert!(!may_show_box(&page));
    app.end().await;
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_an_agent_drove_shows_the_box_once_the_person_presses_in_it() {
    let app = App::start().await;
    let agent = Agent::at(app.project_path().await).await;
    let project = app.project_id().await;
    let jar = browser_partition_for_owner(Some(&project), Some(TASK));
    let asked = of_task(1, &project, &jar);
    let opened = app.window.request(&asked).await.unwrap();
    registers(&app.window, opened, &project, "showing").await;
    let page = app.browser.pane(0);
    let popup = app.popup_shows().await;
    let mut pushes = app.window.follow::<AppPushes>().await.unwrap();

    app.while_agent_types(&agent, &page, &popup).await;
    let over = async {
        loop {
            if let Update::Change { change, .. } = pushes.next().await.unwrap()
                && change.channel == ipc::BROWSER_AGENT_INPUT
                && change.params["active"] == json!(false)
            {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), over)
        .await
        .unwrap();
    assert_eq!([may_show_box(&page), may_show_box(&popup)], [false, false]);

    page.person_presses();
    until("the page is the person's again", || may_show_box(&page)).await;
    assert!(may_show_box(&popup));
    app.end().await;
}

/// A window can be behind about the project when it makes a pane. What the pane registers with is right.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_belongs_to_the_project_it_registers_with() {
    let app = App::start().await;
    let agent = Agent::at(app.project_path().await).await;
    let project = app.project_id().await;
    let jar = browser_partition_for_owner(Some(&project), Some(TASK));
    let asked = of_task(1, "the-project-before", &jar);
    let opened = app.window.request(&asked).await.unwrap();
    registers(&app.window, opened, &project, "showing").await;
    let page = app.browser.pane(0);
    let popup = app.popup_shows().await;
    assert!(may_show_box(&page));
    app.while_agent_types(&agent, &page, &popup).await;
    assert!(
        !may_show_box(&page),
        "the agent's mark is under the project"
    );
    app.end().await;
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn no_box_for_a_certificate_shows_where_no_person_looks() {
    let app = App::start().await;
    // A page that is made before the app asks for it.
    let jar = EnsureJar {
        task_id: "terminals".to_owned(),
        project_id: Some(PROJECT.to_owned()),
    };
    app.window.request(&jar).await.unwrap();
    assert!(!may_show_box(&app.browser.pane(0)));

    // The page of a Design agent is the agent's before anything drives it.
    let mut asked = of_task(1, PROJECT, "persist:kng-p1-task-1");
    app.window.request(&asked).await.unwrap();
    assert!(may_show_box(&app.browser.pane(1)));
    asked.key = 2;
    asked.owner = Some(PaneOwner {
        project_id: PROJECT.to_owned(),
        key: design_agent_browser_owner(TASK),
    });
    app.window.request(&asked).await.unwrap();
    assert!(!may_show_box(&app.browser.pane(2)));
    app.closes_pane(1).await;
    app.closes_pane(2).await;

    // A popup has a window of its own, which is on the screen while the pane it came from is not.
    let opened = opens(&app.window, 3).await;
    let made = app.browser.count();
    let page = app.browser.pane(made - 1);
    app.asks_for_window(made - 1);
    until("the popup shows", || {
        let windows = app.windows.lock().unwrap();
        windows.first().is_some_and(|window| window.was_shown)
    })
    .await;
    let popup = app.browser.pane(made);
    registers(&app.window, opened, PROJECT, "hidden").await;
    assert_eq!([may_show_box(&page), may_show_box(&popup)], [false, true]);

    // Nor does a popup show one once its pane is gone, while its page is still on the way out.
    popup.holds_moves.store(true, Ordering::SeqCst);
    app.closes_pane(3).await;
    until("the popup's page is moved out", || {
        !popup.moves.lock().unwrap().is_empty()
    })
    .await;
    assert!(!may_show_box(&popup));
    app.end().await;
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_popup_whose_pane_goes_while_it_is_made_never_shows() {
    let app = App::start().await;
    assert!(app.open(1).await);
    app.browser.now_makes(Makes::Later);
    app.asks_for_window(0);
    until("the browser makes the popup's page", || {
        app.browser.count() == 2
    })
    .await;
    app.closes_pane(1).await;
    until("the pane is closed", || app.closed_panes()[0]).await;
    app.browser.finish();
    until("the popup is gone", || {
        app.closed_panes() == [true, true] && app.open_windows() == [false]
    })
    .await;
    assert_eq!(*app.browser.pane(1).moves.lock().unwrap(), [MAIN_WINDOW]);
    {
        let windows = app.windows.lock().unwrap();
        assert!(!windows[0].was_shown && !windows[0].took_a_page);
    }
    app.end().await;
}

/// The window's program has brought its page to the main window by then, so the core does not move it.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_popup_that_a_person_closes_takes_its_page_along() {
    let app = App::start().await;
    assert!(app.open(1).await);
    let popup = app.popup_shows().await;
    let page = app.windows.lock().unwrap()[0].page;
    app.window_closes(page).await;
    until("the popup's page is closed", || popup.is_closed()).await;
    assert_eq!(*popup.moves.lock().unwrap(), []);
    app.end().await;
}

/// Or each one would count for the four that a pane may have.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_popup_closed_while_it_is_made_leaves_room_for_the_next() {
    let app = App::start().await;
    assert!(app.open(1).await);
    for count in 1..=5 {
        app.browser.now_makes(Makes::Later);
        app.asks_for_window(0);
        until("the browser makes the popup's page", || {
            app.browser.count() == count + 1
        })
        .await;
        let page = app.windows.lock().unwrap()[count - 1].page;
        app.window_closes(page).await;
        app.browser.finish();
        let popup = app.browser.pane(count);
        until("the popup's page is closed", || popup.is_closed()).await;
    }
    app.browser.now_makes(Makes::AtOnce);
    app.popup_shows().await;
    app.end().await;
}

/// It ends as the original's does, and a new one loads. Nor does it wait beside that one for an owner who has come.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_crashed_is_not_taken_over() {
    let app = App::start().await;
    let crash = async |index: usize| {
        let failure = ProcessFailure {
            kind: ProcessKind::Page,
            reason: ProcessFailureReason::Crashed,
            exit_code: None,
        };
        app.browser
            .pane(index)
            .ends(PaneEvent::ProcessFailed(failure));
        until("the core knows", || app.knows_all_ends()).await;
    };
    // One that nobody waits for would close after 20 s.
    let soon = Duration::from_secs(10);
    let first = opens(&app.window, 1).await;
    let (page, beside) = app.pop_out().await;
    crash(0).await;
    takes_out(&app.window, 1, first).await;
    let began = std::time::Instant::now();
    until("it closes with its pane", || app.closed_panes() == [true]).await;
    assert!(began.elapsed() < soon);

    // It crashes after its pane went, and before the other window asks.
    let second = opens(&beside, 1).await;
    app.window_closes(page).await;
    crash(1).await;
    let third = opens(&app.window, 2).await;
    assert_ne!(third.guest, second.guest);
    until("the old one closes", || {
        app.closed_panes() == [true, true, false]
    })
    .await;
    app.end().await;
}

/// The original loads a new page each time.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_lives_on_when_its_browser_goes_to_a_window_of_its_own_and_back() {
    let app = App::start().await;
    let first = opens(&app.window, 1).await;
    assert_eq!(first.zoom, None);
    let (page, beside) = app.pop_out().await;
    takes_out(&app.window, 1, first).await;
    assert_eq!(app.closed_panes(), [false]);

    let mut pushes = beside.follow::<AppPushes>().await.unwrap();
    let there = opens(&beside, 1).await;
    assert_eq!((there.guest, there.pane), (first.guest, first.pane));
    assert!(there.zoom.is_some());
    let moves = || app.browser.pane(0).moves.lock().unwrap().clone();
    assert_eq!(moves(), [window_of_page(Some(page))]);
    // The new page hears what it has missed.
    let told = async {
        loop {
            if let Update::Change { change, .. } = pushes.next().await.unwrap()
                && let Some(told) = SentPush::read::<OnPane>(&change)
            {
                break told;
            }
        }
    };
    let told = tokio::time::timeout(Duration::from_secs(30), told)
        .await
        .unwrap();
    assert_eq!((told.key, told.event), (1, PaneTells::DidNavigate));

    // The page that had it speaks late, and it is not its pane any more.
    takes_out(&app.window, 1, first).await;
    assert_eq!(app.closed_panes(), [false]);

    app.window_closes(page).await;
    let back = opens(&app.window, 2).await;
    assert_eq!(back.guest, first.guest);
    assert_eq!(moves(), [window_of_page(Some(page)), MAIN_WINDOW]);
    assert_eq!(app.browser.count(), 1);

    // With no window of its own the browser ends with its pane.
    takes_out(&app.window, 2, back).await;
    until("the pane is closed", || app.closed_panes() == [true]).await;
    app.end().await;
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_lives_on_loads_only_a_link_that_somebody_clicked() {
    let app = App::start().await;
    let first = opens(&app.window, 1).await;
    let addresses = || app.browser.pane(0).addresses.lock().unwrap().clone();
    until("it loads its address", || addresses() == [SITE]).await;
    let (page, beside) = app.pop_out().await;
    let there = opens(&beside, 1).await;
    app.window_closes(page).await;
    let link = "https://example.com/clicked";
    let back = opens_at(&app.window, 2, Some(link)).await;
    assert_eq!((there.guest, back.guest), (first.guest, first.guest));
    until("it loads the link", || addresses() == [SITE, link]).await;
    app.end().await;
}

/// Nothing listens in a page that loads, so a link that was sent at once would be lost.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_link_for_a_window_that_still_loads_waits_until_its_page_hears() {
    let app = App::start().await;
    let (page, beside) = app.pop_out().await;
    let (page, what) = (Some(page), Happened::StartedLoading);
    let loads = WindowHappened { page, what };
    app.window.request(&loads).await.unwrap();
    // Until the desk has heard it.
    let current = project_messages::GetCurrent {};
    app.window.request(&current).await.unwrap();
    let mut pushes = beside.follow::<AppPushes>().await.unwrap();
    let link = NavigatePopOut {
        project_id: PROJECT.to_owned(),
        owner_key: TASK.to_owned(),
        url: SITE.to_owned(),
    };
    assert!(app.window.request(&link).await.unwrap());
    let mut told = std::pin::pin!(async {
        loop {
            if let Update::Change { change, .. } = pushes.next().await.unwrap()
                && let Some(told) = SentPush::read::<OnNavigateRequest>(&change)
            {
                break (told.owner_key, told.url);
            }
        }
    });
    let early = tokio::time::timeout(Duration::from_millis(200), told.as_mut()).await;
    assert!(early.is_err(), "its page does not hear yet: {early:?}");
    beside.request(&PageHears {}).await.unwrap();
    let told = tokio::time::timeout(Duration::from_secs(30), told).await;
    assert_eq!(told.unwrap(), (TASK.to_owned(), SITE.to_owned()));
    app.end().await;
}

/// The agent waits 3 s for the page to go, and else says that it is still there. The user's own closes go another way.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_in_a_window_of_its_own_goes_at_once_when_an_agent_closes_it() {
    let app = App::start().await;
    let agent = Agent::at(app.project_path().await).await;
    let first = opens(&app.window, 1).await;
    let (page, beside) = app.pop_out().await;
    takes_out(&app.window, 1, first).await;
    opens(&beside, 1).await;
    let window_goes = async {
        until("the window closes", || app.open_windows() == [false]).await;
        app.window_closes(page).await;
        // As the main page does, which has the task's window open.
        opens(&app.window, 2).await
    };
    let asked = json!({ "all": true, "includeOtherProjects": true });
    let closes = agent.does("kangentic_browser_close_pane", asked);
    let (said, next) = tokio::join!(closes, window_goes);
    assert!(!said.contains("Still registered"), "{said}");
    assert_ne!(next.guest, first.guest);
    until("the page is closed", || app.closed_panes() == [true, false]).await;
    app.end().await;
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_cannot_go_to_the_other_window_makes_place_for_a_new_one() {
    let app = App::start().await;
    let first = opens(&app.window, 1).await;
    let (_page, beside) = app.pop_out().await;
    app.browser
        .pane(0)
        .refuses_to_move
        .store(true, Ordering::SeqCst);
    let there = opens(&beside, 1).await;
    assert_ne!(there.guest, first.guest);
    until("the old one closes", || app.closed_panes() == [true, false]).await;
    app.end().await;
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_nobody_takes_over_ends() {
    let app = App::start().await;
    let first = opens(&app.window, 1).await;
    let (page, beside) = app.pop_out().await;
    // Its window can ask before the main page has taken its pane out.
    let there = opens(&beside, 1).await;
    assert_eq!(there.guest, first.guest);

    // A pane of nobody in particular never gets it.
    app.window_closes(page).await;
    assert!(app.open(2).await);
    assert_eq!(app.closed_panes(), [false, false]);
    until("nobody came for it", || app.closed_panes() == [true, false]).await;

    // Nor does one get a page that the user closed.
    let next = opens(&app.window, 3).await;
    let (_page, beside) = app.pop_out().await;
    let web_contents_id = Number::from(next.guest);
    let close = ClosePaneByUser { web_contents_id };
    app.window.request(&close).await.unwrap();
    takes_out(&app.window, 3, next).await;
    until("the user's close counts", || {
        app.closed_panes() == [true, false, true]
    })
    .await;
    assert_ne!(opens(&beside, 1).await.guest, next.guest);
    app.end().await;
}

/// Its title is all that tells the person whose page asks for a password.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_popup_says_whose_page_it_shows_and_reloads_by_its_key() {
    let app = App::start().await;
    assert!(app.open(1).await);
    let popup = app.popup_shows().await;
    let page = app.windows.lock().unwrap()[0].page;
    let is_titled = |expected: &str| {
        let asked = app.browser.asked.lock().unwrap();
        let mut titles = asked.iter().rev().filter_map(|call| match call {
            WindowCall::SetTitle { page: of, title } if *of == page => Some(title.clone()),
            _ => None,
        });
        titles.next().as_deref() == Some(expected)
    };
    popup.client.event(PaneEvent::NavigationCommitted {
        url: SITE.to_owned(),
        is_error_page: false,
    });
    until("the title is the site", || is_titled("example.com")).await;
    popup.client.event(PaneEvent::AddressChanged {
        url: "http://localhost:3000/".to_owned(),
    });
    until("the title is the next site", || is_titled("localhost:3000")).await;

    let press = |control| KeyPress {
        virtual_key: u32::from(b'R'),
        control,
        shift: false,
        alt: false,
        meta: false,
        is_repeat: false,
    };
    let reloads = || popup.reloads.load(Ordering::SeqCst);
    assert!(!popup.client.key(&press(false)));
    assert!(popup.client.key(&press(true)));
    until("the page loads again", || reloads() == 1).await;

    let goes = |url: &str| {
        popup.client.navigation(&NavigationRequest {
            url: url.to_owned(),
            is_user_initiated: true,
            is_redirect: false,
        })
    };
    assert!(goes(SITE) && !goes("file:///etc/hosts"));
    app.end().await;
}

// runs-here: the core is a task of this test, which only writes down what would open
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_that_a_popup_cannot_do_goes_on_in_the_persons_own_browser() {
    let app = App::start().await;
    assert!(app.open(1).await);
    let popup = app.popup_shows().await;
    let page = app.windows.lock().unwrap()[0].page;
    popup.client.event(PaneEvent::NavigationCommitted {
        url: "https://accounts.google.com/signin/oauth/error?code=1".to_owned(),
        is_error_page: false,
    });
    until("the sign-in opens outside", || {
        let asked = app.browser.asked.lock().unwrap();
        asked.contains(&WindowCall::OpenLink(SITE.to_owned()))
    })
    .await;
    let shown = {
        let asked = app.browser.asked.lock().unwrap();
        let shown = asked.iter().find_map(|call| match call {
            WindowCall::ShowMessage(shown) => Some(shown.clone()),
            _ => None,
        });
        shown.unwrap()
    };
    assert_eq!((shown.page, shown.is_error), (Some(page), false));
    assert_eq!(shown.title, "Google returned a sign-in error");
    assert_eq!(shown.buttons, ["Open in default browser", "Close"]);
    app.end().await;
}
