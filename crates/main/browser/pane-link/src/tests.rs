//! Both ends in one process, over JSON, with panes that only write down what they are told.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_pane::*;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::timeout;

use crate::*;

/// The panes of the window's program.
#[derive(Default)]
struct FakeSystem {
    made: Mutex<Vec<Arc<FakePane>>>,
    /// The profiles it was told to delete, and `shut down`.
    asked: Mutex<Vec<String>>,
}

/// The number the main window has in the program that shows it.
const MAIN_THERE: WindowHandle = WindowHandle(100);

struct FakePane {
    client: Arc<dyn PaneClient>,
    window: WindowHandle,
    told: Arc<Mutex<Vec<String>>>,
    streams: Mutex<Vec<CdpEventSender>>,
}

/// What the app holds. The pane closes with it.
struct Held(Arc<FakePane>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.client.event(PaneEvent::Closed);
        self.0.tell("dropped");
    }
}

impl FakePane {
    fn tell(&self, what: impl Into<String>) {
        self.told.lock().unwrap().push(what.into());
    }

    fn done(&self, what: impl Into<String>) -> Reply<()> {
        self.tell(what);
        Reply::ready(Ok(()))
    }

    fn told(&self) -> Vec<String> {
        self.told.lock().unwrap().clone()
    }
}

fn make(system: &FakeSystem, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
    let pane = Arc::new(FakePane {
        client: setup.client,
        window: setup.place.window,
        told: Arc::default(),
        streams: Mutex::default(),
    });
    system.made.lock().unwrap().push(Arc::clone(&pane));
    if setup.shows_dialogs {
        pane.tell("shows dialogs");
    }
    // Before anybody has the pane.
    pane.client.event(PaneEvent::ZoomChanged { factor: 1.5 });
    Reply::ready(Ok(Arc::new(Held(pane))))
}

struct FakePopup(Arc<FakeSystem>, Arc<AtomicBool>);

impl PopupOpener for FakePopup {
    fn open(self: Box<Self>, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        make(&self.0, setup)
    }
}

impl Drop for FakePopup {
    fn drop(&mut self) {
        self.1.store(true, Ordering::SeqCst);
    }
}

impl PaneSystem for FakeSystem {
    fn is_available(&self) -> bool {
        true
    }

    fn browser_version(&self) -> Option<String> {
        Some("156.0.1.2".to_owned())
    }

    fn create(&self, _: &ProfileName, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        make(self, setup)
    }

    fn saved_profiles(&self) -> Result<Vec<SavedProfile>, PaneError> {
        Ok(Vec::new())
    }

    fn clear_profile(&self, profile: &ProfileName) -> Reply<()> {
        Reply::ready(Err(PaneError::System {
            code: -1,
            message: profile.to_string(),
        }))
    }

    fn delete_profile(&self, profile: &ProfileName) -> Reply<()> {
        let asked = format!("delete {profile}");
        self.asked.lock().unwrap().push(asked);
        Reply::ready(Ok(()))
    }

    fn processes(&self) -> Reply<Vec<PaneProcess>> {
        Reply::ready(Ok(vec![PaneProcess {
            id: 7,
            kind: ProcessKind::Gpu,
        }]))
    }

    fn shut_down(&self) -> Reply<()> {
        self.asked.lock().unwrap().push("shut down".to_owned());
        Reply::ready(Ok(()))
    }
}

impl Pane for Held {
    fn state(&self) -> PaneState {
        PaneState::default()
    }
    fn place(&self, bounds: Rect) -> Reply<()> {
        self.0.done(format!("place {}", bounds.width))
    }
    fn cut(&self, holes: Vec<Rect>) -> Reply<()> {
        self.0.done(format!("cut {}", holes.len()))
    }
    fn show(&self) -> Reply<()> {
        self.0.done("show")
    }
    fn take_input(&self, takes: bool) -> Reply<()> {
        self.0.done(format!("takes input {takes}"))
    }
    fn hide(&self) -> Reply<()> {
        self.0.done("hide")
    }
    fn raise(&self) -> Reply<()> {
        self.0.done("raise")
    }
    fn focus(&self) -> Reply<()> {
        self.0.done("focus")
    }
    fn tab_into(&self, backward: bool) -> Reply<()> {
        self.0.done(format!("tab into {backward}"))
    }
    fn move_to(&self, place: Place) -> Reply<()> {
        self.0.done(format!("move to {}", place.window.0))
    }
    fn window_moved(&self) -> Reply<()> {
        self.0.done("window moved")
    }
    fn close(&self) -> Reply<()> {
        self.0.done("close")
    }
    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Answer {
        self.0
            .tell(format!("{method} {params} {}", session.unwrap_or("page")));
        if method == "TooLarge" {
            return Answer::from_text(Reply::ready(Ok(r#""TooLarge.answer""#.to_owned())));
        }
        if method == "Page.captureScreenshot" && self.0.window == MAIN_THERE {
            let picture = r#"{"data":"cGljdHVyZQ=="}"#;
            return Answer::from_text(Reply::ready(Ok(picture.to_owned())));
        }
        let pictures = |told: &String| told.starts_with("Page.captureScreenshot");
        let is_hung = self.0.told().iter().filter(|told| pictures(told)).count() > 1;
        if method == "Never.answers" || is_hung {
            let (to, text) = reply();
            std::mem::forget(to);
            return Answer::from_text(text);
        }
        for stream in self.0.streams.lock().unwrap().iter() {
            for number in 0..50 {
                stream.send(
                    "Page.tick".into(),
                    None,
                    format!(r#"{{"number":{number}}}"#),
                );
            }
        }
        Answer::from_text(Reply::ready(Ok(r#"{"half":"\ud83d"}"#.to_owned())))
    }
    fn events(&self, methods: &[&str]) -> Reply<CdpEvents> {
        let told = Arc::clone(&self.0.told);
        let (sender, events) = cdp_events(move || told.lock().unwrap().push("unread".to_owned()));
        self.0.tell(methods.join(" "));
        self.0.streams.lock().unwrap().push(sender);
        Reply::ready(Ok(events))
    }
    fn navigate(&self, url: &str) -> Reply<()> {
        self.0.done(url)
    }
    fn reload(&self) -> Reply<()> {
        self.0.done("reload")
    }
    fn stop(&self) -> Reply<()> {
        self.0.done("stop")
    }
    fn go_back(&self) -> Reply<()> {
        self.0.done("back")
    }
    fn go_forward(&self) -> Reply<()> {
        self.0.done("forward")
    }
    fn set_zoom(&self, factor: f64) -> Reply<()> {
        self.0.done(format!("zoom {factor}"))
    }
    fn set_muted(&self, is_muted: bool) -> Reply<()> {
        self.0.done(format!("muted {is_muted}"))
    }
    fn set_user_agent(&self, user_agent: &str) -> Reply<()> {
        self.0.done(user_agent)
    }
}

/// The app's side of a pane, in the core.
struct App {
    heard: UnboundedSender<PaneEvent>,
    popups: Mutex<Vec<PopupRequest>>,
}

fn app() -> (Arc<App>, UnboundedReceiver<PaneEvent>) {
    let (heard, events) = unbounded_channel();
    let popups = Mutex::default();
    (Arc::new(App { heard, popups }), events)
}

impl PaneClient for App {
    fn event(&self, event: PaneEvent) {
        let _ = self.heard.send(event);
    }
    fn popup(&self, request: PopupRequest) {
        self.popups.lock().unwrap().push(request);
    }
    fn permission(&self, request: &PermissionRequest) -> bool {
        request.kind == PermissionKind::Notifications
    }
    fn dialog(&self, request: &DialogRequest) -> DialogAnswer {
        DialogAnswer::Accept {
            text: request.default_text.clone(),
        }
    }
    fn download(&self, request: &DownloadRequest) -> Option<PathBuf> {
        Some(PathBuf::from("downloads").join(&request.file_name))
    }
    fn key(&self, key: &KeyPress) -> bool {
        key.control
    }
}

/// To the window, through JSON.
struct ToWindow {
    asks: UnboundedSender<String>,
    is_there: Arc<AtomicBool>,
}

impl Line for ToWindow {
    fn tell(&self, asked: PaneAsked) -> bool {
        let is_there = self.is_there.load(Ordering::SeqCst);
        is_there
            && self
                .asks
                .send(serde_json::to_string(&asked).unwrap())
                .is_ok()
    }
}

/// To the core, through JSON.
#[derive(Clone, Default)]
struct ToCore(Arc<Mutex<Option<RemotePanes>>>, Arc<AtomicBool>);

impl Back for ToCore {
    fn say(&self, news: PaneNews) -> Saying {
        let news = serde_json::to_string(&news).unwrap();
        if news.contains("TooLarge.answer") {
            self.1.store(true, Ordering::SeqCst);
            return Box::pin(async { None });
        }
        let core = self.0.lock().unwrap().clone();
        Box::pin(async move {
            let decisions = core?.hear(serde_json::from_str(&news).unwrap());
            let decisions = serde_json::to_string(&decisions).unwrap();
            Some(serde_json::from_str(&decisions).unwrap())
        })
    }
}

struct Both {
    panes: RemotePanes,
    system: Arc<FakeSystem>,
    server: Arc<PaneServer>,
    is_there: Arc<AtomicBool>,
    core: ToCore,
}

impl Both {
    fn new() -> Self {
        Self::with(|server| server)
    }

    /// Its window's program lets the core have the page of its main window too.
    fn with_own_page() -> Self {
        let system = Arc::new(FakeSystem::default());
        let own = Arc::clone(&system);
        let mut both = Self::with(move |server| {
            server.with_own_pages(Arc::new(move |window, client| match window {
                MAIN_WINDOW => {
                    let place = Place {
                        window,
                        bounds: Rect::new(0, 0, 0, 0),
                        is_shown: true,
                    };
                    let setup = PaneSetup {
                        place,
                        client,
                        user_agent: None,
                        start_scripts: Vec::new(),
                        shows_dialogs: false,
                    };
                    make(&own, setup)
                }
                _ => Reply::ready(Err(PaneError::BadWindow)),
            }))
        });
        both.system = system;
        both
    }

    fn with(change: impl FnOnce(PaneServer) -> PaneServer) -> Self {
        let (asks, mut asked) = unbounded_channel::<String>();
        let is_there = Arc::new(AtomicBool::new(true));
        let line = ToWindow {
            asks,
            is_there: Arc::clone(&is_there),
        };
        let panes = RemotePanes::new(Arc::new(line), Arc::new(UnavailablePanes));
        let core = ToCore::default();
        *core.0.lock().unwrap() = Some(panes.clone());
        let system = Arc::new(FakeSystem::default());
        // The main window is 100 there, page 3 is 103, and there are no others.
        let windows =
            |window: WindowHandle| matches!(window.0, 0 | 3).then(|| WindowHandle(100 + window.0));
        let server = Arc::new(change(PaneServer::new(
            Arc::clone(&system) as Arc<dyn PaneSystem>,
            Arc::new(windows),
            Arc::new(core.clone()),
            Handle::current(),
        )));
        let taking = Arc::clone(&server);
        tokio::spawn(async move {
            while let Some(asked) = asked.recv().await {
                taking.take(serde_json::from_str(&asked).unwrap());
            }
        });
        Self {
            panes,
            system,
            server,
            is_there,
            core,
        }
    }

    async fn open(&self, app: &Arc<App>, window: WindowHandle) -> Result<Arc<dyn Pane>, PaneError> {
        let profile = ProfileName::from_jar("kangentic-browser").unwrap();
        within(self.panes.create(&profile, setup(app, window))).await
    }

    fn made(&self, index: usize) -> Arc<FakePane> {
        Arc::clone(&self.system.made.lock().unwrap()[index])
    }
}

fn setup(app: &Arc<App>, window: WindowHandle) -> PaneSetup {
    PaneSetup {
        place: Place {
            window,
            bounds: Rect::new(0, 0, 10, 10),
            is_shown: true,
        },
        client: Arc::clone(app) as Arc<dyn PaneClient>,
        user_agent: None,
        start_scripts: vec!["first()".to_owned()],
        shows_dialogs: false,
    }
}

async fn within<T>(work: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(10), work).await.unwrap()
}

async fn until(is_so: impl Fn() -> bool) {
    within(async {
        while !is_so() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
}

fn navigation() -> NavigationRequest {
    NavigationRequest {
        url: "https://example.com/".to_owned(),
        is_user_initiated: true,
        is_redirect: false,
    }
}

/// An agent asks which browser a pane is, and the core knows that without the window's program.
#[test]
fn the_version_is_that_of_the_browser_here() {
    let (asks, _asked) = unbounded_channel();
    let is_there = Arc::new(AtomicBool::new(true));
    let line = ToWindow { asks, is_there };
    let panes = RemotePanes::new(Arc::new(line), Arc::new(FakeSystem::default()));
    assert_eq!(panes.browser_version().as_deref(), Some("156.0.1.2"));
    assert!(panes.is_available());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pane_is_driven_and_heard_over_the_line() {
    let both = Both::new();
    let (app, mut heard) = app();
    let pane = both.open(&app, window_of_page(Some(3))).await.unwrap();
    let there = both.made(0);
    assert_eq!(there.window, WindowHandle(103));
    let number = pane.number().unwrap();
    assert!(both.server.pane(number).is_some());
    assert!(both.server.pane(number + 1000).is_none());
    // It came before the pane did.
    assert_eq!(
        within(heard.recv()).await,
        Some(PaneEvent::ZoomChanged { factor: 1.5 })
    );
    assert!((pane.state().zoom - 1.5).abs() < f64::EPSILON);

    let mut events = within(pane.events(&["Page.tick"])).await.unwrap();
    let calls = [
        pane.place(Rect::new(1, 2, 3, 4)),
        pane.show(),
        pane.take_input(false),
        pane.set_zoom(2.0),
        pane.tab_into(false),
        pane.tab_into(true),
    ];
    let answer = pane.send(Some("frame"), "Page.go", json!({ "to": 1 }));
    assert_eq!(within(answer).await, Ok(json!({ "half": "\u{fffd}" })));
    for number in 0..50 {
        // All of them are there when the answer is.
        let event = timeout(Duration::ZERO, events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(event.params, json!({ "number": number }));
    }
    for call in calls {
        within(call).await.unwrap();
    }
    let told = [
        "Page.tick",
        "place 3",
        "show",
        "takes input false",
        "zoom 2",
        "tab into false",
        "tab into true",
        r#"Page.go {"to":1} frame"#,
    ];
    assert_eq!(there.told(), told);
    drop(events);
    until(|| there.told().contains(&"unread".to_owned())).await;

    let refused = both
        .panes
        .clear_profile(&ProfileName::from_jar("kng-a").unwrap());
    assert_eq!(
        within(refused).await.unwrap_err().to_string(),
        "the system refused: kng-a (0xffffffff)"
    );
    assert_eq!(within(both.panes.processes()).await.unwrap()[0].id, 7);
    let nowhere = both.open(&app, window_of_page(Some(9))).await;
    assert_eq!(nowhere.err(), Some(PaneError::BadWindow));

    drop(pane);
    until(|| there.told().contains(&"dropped".to_owned())).await;
    assert_eq!(within(heard.recv()).await, Some(PaneEvent::Closed));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_does_not_come_through_is_an_error() {
    let both = Both::new();
    let (app, _heard) = app();
    let pane = both.open(&app, MAIN_WINDOW).await.unwrap();
    let answer = within(pane.send(None, "TooLarge", json!({}))).await;
    assert!(
        matches!(answer, Err(PaneError::Unreadable { .. })),
        "{answer:?}"
    );
    assert!(both.core.1.load(Ordering::SeqCst));
    // The line goes on.
    within(pane.show()).await.unwrap();
}

/// The picture that stands for a page while a dialog of the app is above it.
#[tokio::test(flavor = "multi_thread")]
async fn a_still_picture_is_there_or_the_app_goes_on_without() {
    const LIMIT: Duration = Duration::from_secs(10);
    let both = Both::new();
    let (app, _heard) = app();
    let pane = both.open(&app, MAIN_WINDOW).await.unwrap();
    let picture = still_picture(&*pane, LIMIT).await;
    assert_eq!(picture.as_deref(), Ok("cGljdHVyZQ=="));
    let asked = r#"Page.captureScreenshot {"format":"png"} page"#;
    assert_eq!(both.made(0).told(), [asked]);

    // This one answers without a picture, and hangs when it is asked again.
    let pane = both.open(&app, window_of_page(Some(3))).await.unwrap();
    let nothing = still_picture(&*pane, LIMIT).await;
    assert!(
        matches!(nothing, Err(PaneError::Unreadable { .. })),
        "{nothing:?}"
    );
    let limit = Duration::from_millis(50);
    let late = still_picture(&*pane, limit).await;
    assert_eq!(late, Err(PaneError::NoAnswer { limit }));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_waits_for_the_decisions_of_the_core() {
    let both = Both::new();
    let (app, _heard) = app();
    let _pane = both.open(&app, MAIN_WINDOW).await.unwrap();
    let there = both.made(0);
    let ask = {
        let there = Arc::clone(&there);
        move || {
            let client = &there.client;
            let permission = |kind| {
                client.permission(&PermissionRequest {
                    url: String::new(),
                    kind,
                })
            };
            let key = |control| {
                client.key(&KeyPress {
                    virtual_key: 0x52,
                    control,
                    shift: false,
                    alt: false,
                    meta: false,
                    is_repeat: false,
                })
            };
            let dialog = client.dialog(&DialogRequest {
                url: String::new(),
                kind: DialogKind::Prompt,
                message: String::new(),
                default_text: "yes".to_owned(),
            });
            let download = client.download(&DownloadRequest {
                url: String::new(),
                file_name: "a.txt".to_owned(),
                mime_type: String::new(),
                total: None,
            });
            (
                client.navigation(&navigation()),
                permission(PermissionKind::Notifications),
                permission(PermissionKind::Camera),
                (key(true), key(false)),
                dialog,
                download,
            )
        }
    };
    let decided = tokio::task::spawn_blocking(ask.clone()).await.unwrap();
    let yes = DialogAnswer::Accept {
        text: "yes".to_owned(),
    };
    let saved = Some(PathBuf::from("downloads").join("a.txt"));
    assert_eq!(decided, (true, true, false, (true, false), yes, saved));

    // Without the core, at once.
    *both.core.0.lock().unwrap() = None;
    let decided = within(tokio::task::spawn_blocking(ask)).await.unwrap();
    let least = (
        false,
        false,
        false,
        (false, false),
        DialogAnswer::Dismiss,
        None,
    );
    assert_eq!(decided, least);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_popup_waits_until_it_is_opened_or_refused() {
    let both = Both::new();
    let (app, _heard) = app();
    let _pane = both.open(&app, MAIN_WINDOW).await.unwrap();
    let is_gone = [(); 2].map(|()| {
        let is_gone = Arc::new(AtomicBool::new(false));
        let opener = FakePopup(Arc::clone(&both.system), Arc::clone(&is_gone));
        let request = PopupRequest::new(
            "https://a/".to_owned(),
            true,
            Some((3, 4)),
            Box::new(opener),
        );
        both.made(0).client.popup(request);
        is_gone
    });
    until(|| app.popups.lock().unwrap().len() == 2).await;
    let refused = app.popups.lock().unwrap().pop().unwrap();
    let opened = app.popups.lock().unwrap().pop().unwrap();
    assert_eq!(
        (opened.url.as_str(), opened.size),
        ("https://a/", Some((3, 4)))
    );
    assert!(!is_gone[1].load(Ordering::SeqCst));
    drop(refused);
    until(|| is_gone[1].load(Ordering::SeqCst)).await;
    let mut asked = setup(&app, MAIN_WINDOW);
    asked.shows_dialogs = true;
    let popup = within(opened.open(asked)).await.unwrap();
    within(popup.focus()).await.unwrap();
    assert_eq!(both.made(1).told(), ["shows dialogs", "focus"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn panes_end_with_their_windows_program() {
    let both = Both::new();
    let (app, mut heard) = app();
    let pane = both.open(&app, MAIN_WINDOW).await.unwrap();
    let mut events = within(pane.events(&["Page.tick"])).await.unwrap();
    let waits = pane.send(None, "Never.answers", json!({}));

    both.is_there.store(false, Ordering::SeqCst);
    both.panes.window_gone();
    assert_eq!(within(waits).await, Err(PaneError::Closed));
    assert_eq!(within(events.recv()).await, None);
    assert!(pane.state().is_closed);
    assert_eq!(within(pane.show()).await, Err(PaneError::Closed));
    let nobody = both.open(&app, MAIN_WINDOW).await;
    assert_eq!(nobody.err(), Some(PaneError::Closed));
    heard.recv().await.unwrap();
    assert_eq!(heard.recv().await, Some(PaneEvent::Closed));

    // It still has the old pane, and says so.
    let there = both.made(0);
    there.client.event(PaneEvent::DomReady);
    both.is_there.store(true, Ordering::SeqCst);
    both.panes.window_came();
    until(|| there.told().contains(&"dropped".to_owned())).await;
    let again = both.open(&app, MAIN_WINDOW).await.unwrap();
    within(again.show()).await.unwrap();
    assert_eq!(
        within(heard.recv()).await,
        Some(PaneEvent::ZoomChanged { factor: 1.5 }),
        "nothing of the old line is heard"
    );
    both.server.core_gone();
    until(|| both.made(1).told().contains(&"dropped".to_owned())).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_of_the_app_itself_is_driven_only_where_the_window_lets_it() {
    let both = Both::with_own_page();
    let (app, mut heard) = app();
    let client = || Arc::clone(&app) as Arc<dyn PaneClient>;
    let page = within(both.panes.adopt(MAIN_WINDOW, client()))
        .await
        .unwrap();
    assert_eq!(
        within(heard.recv()).await,
        Some(PaneEvent::ZoomChanged { factor: 1.5 })
    );
    let answer = page.send(None, "Page.go", json!({}));
    assert_eq!(within(answer).await, Ok(json!({ "half": "\u{fffd}" })));
    let another = both.panes.adopt(window_of_page(Some(3)), client());
    assert_eq!(within(another).await.err(), Some(PaneError::BadWindow));
    drop(page);
    let there = both.made(0);
    until(|| there.told().contains(&"dropped".to_owned())).await;

    let shipped = Both::new();
    let refused = shipped.panes.adopt(MAIN_WINDOW, client());
    assert_eq!(within(refused).await.err(), Some(PaneError::Unavailable));
}

#[tokio::test(flavor = "multi_thread")]
async fn each_thing_done_to_a_pane_is_done_to_the_one_in_the_window() {
    let both = Both::new();
    let (app, _heard) = app();
    let pane = both.open(&app, MAIN_WINDOW).await.unwrap();
    let place = |page| Place {
        window: window_of_page(Some(page)),
        bounds: Rect::new(0, 0, 10, 10),
        is_shown: true,
    };
    let calls = [
        pane.cut(vec![Rect::new(1, 2, 3, 4)]),
        pane.hide(),
        pane.raise(),
        pane.focus(),
        pane.move_to(place(3)),
        pane.window_moved(),
        pane.navigate("https://example.com/"),
        pane.reload(),
        pane.stop(),
        pane.go_back(),
        pane.go_forward(),
        pane.set_muted(true),
        pane.set_user_agent("agent/1"),
        pane.close(),
    ];
    for call in calls {
        within(call).await.unwrap();
    }
    let told = [
        "cut 1",
        "hide",
        "raise",
        "focus",
        "move to 103",
        "window moved",
        "https://example.com/",
        "reload",
        "stop",
        "back",
        "forward",
        "muted true",
        "agent/1",
        "close",
    ];
    assert_eq!(both.made(0).told(), told);
    let nowhere = within(pane.move_to(place(9))).await;
    assert_eq!(nowhere, Err(PaneError::BadWindow));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_is_deleted_and_the_browser_ended_where_the_panes_are() {
    let both = Both::new();
    let profile = ProfileName::from_jar("kng-a").unwrap();
    within(both.panes.delete_profile(&profile)).await.unwrap();
    within(both.panes.shut_down()).await.unwrap();
    let asked = both.system.asked.lock().unwrap().clone();
    assert_eq!(asked, [format!("delete {profile}"), "shut down".to_owned()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_core_hears_when_the_events_of_a_pane_end() {
    let both = Both::new();
    let (app, _heard) = app();
    let pane = both.open(&app, MAIN_WINDOW).await.unwrap();
    let mut events = within(pane.events(&["Page.tick"])).await.unwrap();
    both.made(0).streams.lock().unwrap().clear();
    assert!(within(events.recv()).await.is_none());
}

/// The window's program can still hold a page that the core has closed.
#[tokio::test(flavor = "multi_thread")]
async fn a_pane_that_is_closed_is_allowed_nothing() {
    let both = Both::new();
    let (app, mut heard) = app();
    let pane = both.open(&app, MAIN_WINDOW).await.unwrap();
    let there = both.made(0);
    drop(pane);
    while within(heard.recv()).await != Some(PaneEvent::Closed) {}
    let asks = tokio::task::spawn_blocking(move || {
        there.client.permission(&PermissionRequest {
            url: String::new(),
            kind: PermissionKind::Notifications,
        })
    });
    assert!(!within(asks).await.unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pane_the_window_no_longer_has_answers_that_it_is_closed() {
    let both = Both::new();
    let (app, _heard) = app();
    let pane = both.open(&app, MAIN_WINDOW).await.unwrap();
    both.server.core_gone();
    assert_eq!(within(pane.show()).await, Err(PaneError::Closed));
}

/// Says yes to whatever is asked, also where a yes is no answer.
struct YesToAll;

impl Back for YesToAll {
    fn say(&self, news: PaneNews) -> Saying {
        let asked = news.said.into_iter().filter_map(|said| match said {
            Said::Asks { question, .. } => Some((question, Decision::May(true))),
            _ => None,
        });
        let decisions: Vec<_> = asked.collect();
        Box::pin(async move { Some(decisions) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_of_another_kind_opens_no_dialog_and_saves_no_file() {
    let system = Arc::new(FakeSystem::default());
    let server = PaneServer::new(
        Arc::clone(&system) as Arc<dyn PaneSystem>,
        Arc::new(Some),
        Arc::new(YesToAll),
        Handle::current(),
    );
    let opening = crate::wire::Opening {
        place: Place {
            window: MAIN_WINDOW,
            bounds: Rect::new(0, 0, 10, 10),
            is_shown: true,
        },
        user_agent: None,
        start_scripts: Vec::new(),
        shows_dialogs: false,
    };
    server.take(PaneAsked {
        line: "line".to_owned(),
        ask: PaneAsk::Create {
            call: 1,
            pane: 1,
            profile: ProfileName::from_jar("kng-a").unwrap(),
            opening,
        },
    });
    let there = Arc::clone(&system.made.lock().unwrap()[0]);
    let asks = tokio::task::spawn_blocking(move || {
        let dialog = there.client.dialog(&DialogRequest {
            url: String::new(),
            kind: DialogKind::Confirm,
            message: String::new(),
            default_text: String::new(),
        });
        let download = there.client.download(&DownloadRequest {
            url: String::new(),
            file_name: "a.txt".to_owned(),
            mime_type: String::new(),
            total: None,
        });
        (there.client.navigation(&navigation()), dialog, download)
    });
    let decided = within(asks).await.unwrap();
    assert_eq!(decided, (true, DialogAnswer::Dismiss, None));
}

/// A core whose line writes down what is asked, so a test answers in the window's place.
#[derive(Default)]
struct Noted(Arc<Mutex<Vec<PaneAsked>>>);

impl Line for Noted {
    fn tell(&self, asked: PaneAsked) -> bool {
        self.0.lock().unwrap().push(asked);
        true
    }
}

#[tokio::test]
async fn an_answer_of_another_kind_ends_the_wait_with_nothing_in_it() {
    let asked = Arc::<Mutex<Vec<PaneAsked>>>::default();
    let line = Noted(Arc::clone(&asked));
    let panes = RemotePanes::new(Arc::new(line), Arc::new(UnavailablePanes));
    let answers_done = || {
        let (line, call) = {
            let asked = asked.lock().unwrap();
            let last = asked.last().unwrap();
            let call = match &last.ask {
                PaneAsk::Adopt { call, .. }
                | PaneAsk::Processes { call }
                | PaneAsk::Act { call, .. } => *call,
                other => panic!("no call: {other:?}"),
            };
            (last.line.clone(), call)
        };
        let answer = Ok(crate::wire::Answered::Done);
        let said = vec![Said::Answered { call, answer }];
        assert!(panes.hear(PaneNews { line, said }).is_empty());
    };
    let (app, _heard) = app();
    let pane = panes.adopt(MAIN_WINDOW, app as Arc<dyn PaneClient>);
    answers_done();
    let pane = within(pane).await.unwrap();
    let processes = panes.processes();
    answers_done();
    assert!(within(processes).await.unwrap().is_empty());
    let answer = pane.send(None, "Page.go", json!({}));
    answers_done();
    assert_eq!(within(answer).await, Ok(Value::Null));
}
