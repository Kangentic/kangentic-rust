//! Browser panes made of a script. A test plays the browser: it says what the page does and what a command
//! gets for an answer.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use kangentic_browser_cdp::WindowState;
use kangentic_browser_pane::{
    Answer, CdpEventSender, CdpEvents, NavigationError, NavigationRequest, Pane, PaneClient,
    PaneError, PaneEvent, PaneProcess, PaneSetup, PaneState, PaneSystem, Place, PopupOpener,
    PopupRequest, ProcessFailure, ProcessFailureReason, ProcessKind, ProfileName, Rect, Reply,
    ReplyTo, SavedProfile, WindowHandle, cdp_events, reply,
};
use kangentic_browser_sessions::pane::downloads::DownloadWindow;
use kangentic_browser_sessions::pane::pane_page::PaneApp;
use kangentic_browser_sessions::pane::pane_pages::{HiddenPageHost, HiddenPlace, PanePages};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::time::sleep;

use crate::downloads::{FakeDownloadWindow, policy};

/// Lets everything that is ready run. The clock of a test moves on by itself, here by a millisecond.
pub async fn settle() {
    sleep(Duration::from_millis(1)).await;
}

#[derive(Default)]
struct Script {
    state: PaneState,
    /// What the app asked for beside commands.
    did: Vec<String>,
    sent: Vec<(String, Value)>,
    /// The frame and the method of each command to a frame of its own process.
    sent_to: Vec<(String, String)>,
    answers: BTreeMap<&'static str, Result<Value, PaneError>>,
    held: Vec<&'static str>,
    /// Who waits for the answers a test holds back.
    waiting: Vec<ReplyTo<String>>,
    events: Vec<(Vec<String>, CdpEventSender)>,
    /// The pane closes by itself while the next question about its state is answered.
    closes_at_the_next_look: bool,
    /// The pane closes by itself while somebody asks for its protocol events.
    closes_as_it_is_listened_to: bool,
}

pub struct FakePane {
    pub profile: ProfileName,
    pub place: Place,
    pub start_scripts: Vec<String>,
    pub client: Arc<dyn PaneClient>,
    script: Mutex<Script>,
}

impl FakePane {
    fn lock(&self) -> MutexGuard<'_, Script> {
        self.script.lock().unwrap()
    }

    pub fn closes_at_the_next_look(&self) {
        self.lock().closes_at_the_next_look = true;
    }

    pub fn closes_as_it_is_listened_to(&self) {
        self.lock().closes_as_it_is_listened_to = true;
    }

    /// The browser says something.
    pub fn say(&self, event: PaneEvent) {
        self.lock().state.apply(&event);
        self.client.event(event);
    }

    /// A navigation starts. The browser asks first whether it may.
    pub fn starts(&self, url: &str, is_redirect: bool) -> bool {
        let is_allowed = self.client.navigation(&NavigationRequest {
            url: url.to_owned(),
            is_user_initiated: false,
            is_redirect,
        });
        self.say(PaneEvent::NavigationStarted {
            url: url.to_owned(),
        });
        is_allowed
    }

    pub fn commits(&self, url: &str, is_error_page: bool) {
        self.say(PaneEvent::NavigationCommitted {
            url: url.to_owned(),
            is_error_page,
        });
    }

    pub fn finishes(&self, error: Option<NavigationError>) {
        self.finishes_as(error, false);
    }

    pub fn finishes_as(&self, error: Option<NavigationError>, still_loading: bool) {
        self.say(PaneEvent::NavigationFinished {
            url: "http://localhost/".to_owned(),
            error,
            still_loading,
        });
    }

    pub fn fails(&self, kind: ProcessKind, reason: ProcessFailureReason) {
        self.say(PaneEvent::ProcessFailed(ProcessFailure {
            kind,
            reason,
            exit_code: None,
        }));
    }

    /// The pane goes, and with it whatever listened to the protocol.
    pub fn goes(&self) {
        self.lock().events.clear();
        self.say(PaneEvent::Closed);
    }

    pub fn emit(&self, method: &str, params: &Value) {
        for (methods, sender) in &self.lock().events {
            if methods.iter().any(|listened| listened == method) {
                sender.send(Arc::from(method), None, params.to_string());
            }
        }
    }

    pub fn answer(&self, method: &'static str, answer: Result<Value, PaneError>) {
        self.lock().answers.insert(method, answer);
    }

    /// Holds back the answers to a method, until [`Self::answer_held`].
    pub fn hold(&self, method: &'static str) {
        self.lock().held.push(method);
    }

    pub fn answer_held(&self, answer: &Value) {
        let waiting = self.lock().waiting.remove(0);
        waiting.send(Ok(answer.to_string()));
    }

    /// What `method` was sent with, the oldest first.
    pub fn sent(&self, method: &str) -> Vec<Value> {
        let script = self.lock();
        let of_method = script.sent.iter().filter(|(sent, _)| sent == method);
        of_method.map(|(_, params)| params.clone()).collect()
    }

    /// The methods a frame was sent, the oldest first.
    pub fn sent_to(&self, session: &str) -> Vec<String> {
        let script = self.lock();
        let to_frame = script.sent_to.iter().filter(|(to, _)| to == session);
        to_frame.map(|(_, method)| method.clone()).collect()
    }

    pub fn did(&self) -> Vec<String> {
        self.lock().did.clone()
    }

    fn does(&self, what: String) -> Reply<()> {
        self.lock().did.push(what);
        Reply::ready(Ok(()))
    }
}

/// The app's handle on a pane. As with a real one, the pane closes when the last is gone.
struct PaneHandle(Arc<FakePane>);

impl Drop for PaneHandle {
    fn drop(&mut self) {
        drop(self.close());
    }
}

impl Pane for PaneHandle {
    fn state(&self) -> PaneState {
        let (state, closes) = {
            let mut script = self.0.lock();
            let closes = std::mem::take(&mut script.closes_at_the_next_look);
            (script.state.clone(), closes)
        };
        if closes {
            self.0.client.event(PaneEvent::Closed);
        }
        state
    }
    fn place(&self, bounds: Rect) -> Reply<()> {
        self.0
            .does(format!("place {}x{}", bounds.width, bounds.height))
    }
    fn cut(&self, holes: Vec<Rect>) -> Reply<()> {
        self.0.does(format!("cut {}", holes.len()))
    }
    fn show(&self) -> Reply<()> {
        self.0.does("show".to_owned())
    }
    fn hide(&self) -> Reply<()> {
        self.0.does("hide".to_owned())
    }
    fn raise(&self) -> Reply<()> {
        self.0.does("raise".to_owned())
    }
    fn focus(&self) -> Reply<()> {
        self.0.does("focus".to_owned())
    }
    fn move_to(&self, _place: Place) -> Reply<()> {
        self.0.does("move".to_owned())
    }
    fn window_moved(&self) -> Reply<()> {
        self.0.does("window moved".to_owned())
    }
    fn close(&self) -> Reply<()> {
        if self.state().is_closed {
            return Reply::ready(Ok(()));
        }
        // Before the pane says so, as the real one does it on the window's thread a moment later.
        self.0.lock().state.is_closed = true;
        let pane = Arc::clone(&self.0);
        tokio::spawn(async move { pane.goes() });
        self.0.does("close".to_owned())
    }
    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Answer {
        let mut script = self.0.lock();
        if let Some(session) = session {
            script.sent_to.push((session.to_owned(), method.to_owned()));
        }
        script.sent.push((method.to_owned(), params));
        if script.held.contains(&method) {
            let (waiting, answer) = reply();
            script.waiting.push(waiting);
            return Answer::from_text(answer);
        }
        let answer = script.answers.get(method).cloned();
        let answer = answer.unwrap_or_else(|| Ok(json!({})));
        Answer::from_text(Reply::ready(answer.map(|answer| answer.to_string())))
    }
    fn events(&self, methods: &[&str]) -> Reply<CdpEvents> {
        let (sender, events) = cdp_events(|| {});
        let methods = methods.iter().map(|method| (*method).to_owned()).collect();
        self.0.lock().events.push((methods, sender));
        if std::mem::take(&mut self.0.lock().closes_as_it_is_listened_to) {
            self.0.client.event(PaneEvent::Closed);
        }
        Reply::ready(Ok(events))
    }
    fn navigate(&self, url: &str) -> Reply<()> {
        self.0.does(format!("navigate {url}"))
    }
    fn reload(&self) -> Reply<()> {
        self.0.does("reload".to_owned())
    }
    fn stop(&self) -> Reply<()> {
        self.0.does("stop".to_owned())
    }
    fn go_back(&self) -> Reply<()> {
        self.0.does("back".to_owned())
    }
    fn go_forward(&self) -> Reply<()> {
        self.0.does("forward".to_owned())
    }
    fn set_zoom(&self, factor: f64) -> Reply<()> {
        self.0.does(format!("zoom {factor}"))
    }
    fn set_muted(&self, is_muted: bool) -> Reply<()> {
        self.0.does(format!("muted {is_muted}"))
    }
    fn set_user_agent(&self, user_agent: &str) -> Reply<()> {
        self.0.does(format!("user agent {user_agent}"))
    }
}

#[derive(Default)]
pub struct FakePanes {
    /// The oldest first.
    pub made: Mutex<Vec<Arc<FakePane>>>,
    /// What the next pages answer, from before anybody has them.
    pub answers: Mutex<BTreeMap<&'static str, Result<Value, PaneError>>>,
    pub refuses: Mutex<Option<PaneError>>,
    pub saved: Mutex<Vec<SavedProfile>>,
    pub deleted: Mutex<Vec<String>>,
}

impl FakePanes {
    pub fn at(&self, place: usize) -> Arc<FakePane> {
        Arc::clone(&self.made.lock().unwrap()[place])
    }

    pub fn count(&self) -> usize {
        self.made.lock().unwrap().len()
    }
}

impl PaneSystem for FakePanes {
    fn is_available(&self) -> bool {
        true
    }
    fn create(&self, profile: &ProfileName, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        if let Some(error) = self.refuses.lock().unwrap().clone() {
            return Reply::ready(Err(error));
        }
        let pane = Arc::new(FakePane {
            profile: profile.clone(),
            place: setup.place,
            start_scripts: setup.start_scripts,
            client: setup.client,
            script: Mutex::new(Script {
                answers: self.answers.lock().unwrap().clone(),
                ..Script::default()
            }),
        });
        self.made.lock().unwrap().push(Arc::clone(&pane));
        Reply::ready(Ok(Arc::new(PaneHandle(pane)) as Arc<dyn Pane>))
    }
    fn saved_profiles(&self) -> Result<Vec<SavedProfile>, PaneError> {
        match self.refuses.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(self.saved.lock().unwrap().clone()),
        }
    }
    fn clear_profile(&self, _profile: &ProfileName) -> Reply<()> {
        Reply::ready(Ok(()))
    }
    fn delete_profile(&self, profile: &ProfileName) -> Reply<()> {
        self.deleted.lock().unwrap().push(profile.jar().to_owned());
        Reply::ready(Ok(()))
    }
    fn processes(&self) -> Reply<Vec<PaneProcess>> {
        Reply::ready(Ok(Vec::new()))
    }
    fn shut_down(&self) -> Reply<()> {
        Reply::ready(Ok(()))
    }
}

/// The app around the pages, and the window hidden ones sit in.
#[derive(Default)]
pub struct FakeApp {
    pub heard: Mutex<Vec<PaneEvent>>,
    pub popups: Mutex<Vec<String>>,
    /// The hidden pages that failed, with the address each showed.
    pub failed: Mutex<Vec<(ProcessKind, String)>>,
    pub keyboard_taken: Mutex<usize>,
    pub downloads: Arc<FakeDownloadWindow>,
    pub has_no_window: Mutex<bool>,
    pub person_is_there: Mutex<bool>,
    /// The display's, 1.5 when a test does not say.
    pub scale: Mutex<Option<f64>>,
}

impl PaneApp for FakeApp {
    fn event(&self, event: &PaneEvent) {
        self.heard.lock().unwrap().push(event.clone());
    }
    fn popup(&self, request: PopupRequest) {
        self.popups.lock().unwrap().push(request.url);
    }
    fn person_is_there(&self) -> bool {
        *self.person_is_there.lock().unwrap()
    }
    fn window(&self) -> Option<WindowState> {
        Some(WindowState {
            minimized: true,
            visible: true,
        })
    }
    fn download_window(&self) -> Option<Arc<dyn DownloadWindow>> {
        Some(Arc::clone(&self.downloads) as Arc<dyn DownloadWindow>)
    }
    fn take_keyboard(&self) {
        *self.keyboard_taken.lock().unwrap() += 1;
    }
}

impl HiddenPageHost for FakeApp {
    fn place(&self) -> Option<HiddenPlace> {
        let has_no_window = *self.has_no_window.lock().unwrap();
        (!has_no_window).then_some(HiddenPlace {
            window: WindowHandle(7),
            scale_factor: self.scale.lock().unwrap().unwrap_or(1.5),
        })
    }
    fn popup(&self, request: PopupRequest) {
        PaneApp::popup(self, request);
    }
    fn page_failed(&self, failure: &ProcessFailure, url: &str) {
        let failed = (failure.kind, url.to_owned());
        self.failed.lock().unwrap().push(failed);
    }
}

struct NoPopup;

impl PopupOpener for NoPopup {
    fn open(self: Box<Self>, _setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        Reply::ready(Err(PaneError::Closed))
    }
}

pub fn popup(url: &str) -> PopupRequest {
    PopupRequest::new(url.to_owned(), true, None, Box::new(NoPopup))
}

/// Everything a page needs, with downloads that go to a folder of the test's.
pub struct PaneWorld {
    pub panes: Arc<FakePanes>,
    pub app: Arc<FakeApp>,
    pub pages: Arc<PanePages>,
}

impl PaneWorld {
    pub fn new() -> Self {
        let panes = Arc::new(FakePanes::default());
        let folder = std::env::temp_dir().join("downloads");
        let pages = PanePages::new(
            Arc::clone(&panes) as Arc<dyn PaneSystem>,
            Arc::new(policy(Some(&folder), &[])),
            Handle::current(),
        );
        Self {
            panes,
            app: Arc::default(),
            pages: Arc::new(pages),
        }
    }
}
