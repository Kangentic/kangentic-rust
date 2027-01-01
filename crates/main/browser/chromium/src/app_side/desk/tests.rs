//! The desk with a helper, windows and an app that are not real. No process starts here.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;

use kangentic_browser_pane::{PaneSystem, Reply, WindowHandle};
use serde_json::{Value, json};

use super::super::ChromiumPanes;
use super::*;
use crate::own_page::{OWN_ORIGIN, Word};
use std::path::Path;

mod asked;

const LIMIT: Duration = Duration::from_secs(10);

fn next<T>(from: &Receiver<T>) -> T {
    from.recv_timeout(LIMIT).expect("nothing came")
}

/// A thread that does what it is given in its order, as a window's thread does.
struct OneThread(Mutex<Sender<Box<dyn FnOnce() + Send>>>);

impl OneThread {
    fn start() -> Arc<Self> {
        let (sender, jobs) = channel::<Box<dyn FnOnce() + Send>>();
        thread::spawn(move || jobs.into_iter().for_each(|job| job()));
        Arc::new(Self(Mutex::new(sender)))
    }
}

impl WindowThread for OneThread {
    fn run(&self, work: Box<dyn FnOnce() + Send>) {
        let _ = lock(&self.0).send(work);
    }
}

#[derive(Debug, PartialEq)]
enum Window {
    Destroyed(Host),
    Shown(Host, bool),
    Cut(Host, Vec<Rect>),
    /// The areas that move the window, and those in them that do not.
    Framed(Host, Vec<(bool, Rect)>, f64),
    TakesInput(Host, bool),
    Tinted(Host, [u8; 3]),
    KeepsPicture(Host),
    Covered(Host, [u8; 3]),
    LetsPictureGo(Host, Duration),
}

struct FakeWindows {
    next: AtomicIsize,
    done: Mutex<Sender<Window>>,
    /// No window takes a pane any more.
    refuses: AtomicBool,
    /// Holds back the next window that belongs to none of the app's.
    gate: Mutex<Option<Receiver<()>>>,
    /// What runs when a window goes by itself.
    gone: Mutex<HashMap<Host, Box<dyn FnOnce() + Send>>>,
}

impl FakeWindows {
    fn note(&self, what: Window) {
        let _ = lock(&self.done).send(what);
    }
}

impl HostWindows for FakeWindows {
    fn create(
        &self,
        parent: Option<WindowHandle>,
        _: Rect,
        gone: Box<dyn FnOnce() + Send>,
    ) -> Result<Host, PaneError> {
        let gate = lock(&self.gate).take_if(|_| parent.is_none());
        if let Some(gate) = gate {
            next(&gate);
        }
        let host = Host(self.next.fetch_add(1, Ordering::Relaxed));
        lock(&self.gone).insert(host, gone);
        Ok(host)
    }
    fn destroy(&self, host: Host) {
        self.note(Window::Destroyed(host));
    }
    fn place(&self, _: Host, _: Rect) -> Result<(), PaneError> {
        Ok(())
    }
    fn raise(&self, _: Host) -> Result<(), PaneError> {
        if self.refuses.load(Ordering::Relaxed) {
            return Err(PaneError::BadWindow);
        }
        Ok(())
    }
    fn show(&self, host: Host, is_shown: bool) {
        self.note(Window::Shown(host, is_shown));
    }
    fn take_input(&self, host: Host, takes: bool) -> Result<(), PaneError> {
        self.note(Window::TakesInput(host, takes));
        Ok(())
    }
    fn tint(&self, host: Host, tint: Tint) -> Result<(), PaneError> {
        self.note(Window::Tinted(host, tint.color));
        Ok(())
    }
    fn keep_picture(&self, host: Host) {
        self.note(Window::KeepsPicture(host));
    }
    fn cover(&self, host: Host, color: [u8; 3]) {
        self.note(Window::Covered(host, color));
    }
    fn let_picture_go(&self, host: Host, after: Duration) {
        self.note(Window::LetsPictureGo(host, after));
    }
    fn set_parent(&self, _: Host, _: WindowHandle) -> Result<(), PaneError> {
        if self.refuses.load(Ordering::Relaxed) {
            return Err(PaneError::BadWindow);
        }
        Ok(())
    }
    fn cut(&self, host: Host, _: Rect, holes: &[Rect]) -> Result<(), PaneError> {
        self.note(Window::Cut(host, holes.to_owned()));
        Ok(())
    }
    fn frame(
        &self,
        host: Host,
        _: Rect,
        areas: &[(bool, Rect)],
        scale: f64,
    ) -> Result<(), PaneError> {
        if self.refuses.load(Ordering::Relaxed) {
            return Err(PaneError::BadWindow);
        }
        self.note(Window::Framed(host, areas.to_owned(), scale));
        Ok(())
    }
}

/// A helper the test plays: it reads what the desk sends and says what it wants.
struct Played {
    heard: Receiver<(ToHelper, Vec<u8>)>,
    said: Box<dyn Fn(Said) + Send>,
}

impl Played {
    fn hear(&self) -> ToHelper {
        next(&self.heard).0
    }
    fn say(&self, message: ToApp) {
        (self.said)(Said::Message(message, Vec::new()));
    }
    /// The next page it is asked to make, which is there at once.
    fn make(&self) -> NewPage {
        let ToHelper::Create(page) = self.hear() else {
            panic!("no page was asked for");
        };
        self.say(ToApp::Created { pane: page.pane });
        page
    }
    fn end(&self) {
        (self.said)(Said::Ended { exit_code: Some(7) });
    }
    fn ask(&self, pane: PaneId, question: Question) -> Answer {
        self.say(ToApp::Ask {
            ask: 5,
            pane,
            question,
        });
        loop {
            if let ToHelper::Answer { ask: 5, answer } = self.hear() {
                return answer;
            }
        }
    }
}

struct FakeHelper(Sender<(ToHelper, Vec<u8>)>);

impl Helper for FakeHelper {
    fn send(&mut self, message: &ToHelper, body: &[u8]) {
        let _ = self.0.send((message.clone(), body.to_owned()));
    }
    fn process(&self) -> Option<u32> {
        None
    }
}

struct FakeLauncher {
    started: Sender<Played>,
    fails: Arc<AtomicBool>,
    keeps_files: Arc<AtomicBool>,
}

impl Launcher for FakeLauncher {
    fn start(&self, said: Box<dyn Fn(Said) + Send>) -> Result<Box<dyn Helper>, PaneError> {
        if self.fails.load(Ordering::Relaxed) {
            return Err(PaneError::Unavailable);
        }
        let (sender, heard) = channel();
        let _ = self.started.send(Played { heard, said });
        Ok(Box::new(FakeHelper(sender)))
    }

    fn keeps_files(&self) -> bool {
        self.keeps_files.load(Ordering::Relaxed)
    }
}

struct App {
    events: Mutex<Sender<PaneEvent>>,
    keeps_popups: bool,
    popups: Mutex<Sender<PopupRequest>>,
    saves_to: Option<PathBuf>,
    /// Opens a popup with this inside the callback.
    opens_with: Mutex<Option<PaneSetup>>,
    opened: Mutex<Sender<Reply<Arc<dyn Pane>>>>,
}

impl PaneClient for App {
    fn event(&self, event: PaneEvent) {
        let _ = lock(&self.events).send(event);
    }
    fn popup(&self, request: PopupRequest) {
        if let Some(setup) = lock(&self.opens_with).take() {
            let _ = lock(&self.opened).send(request.open(setup));
        } else if self.keeps_popups {
            let _ = lock(&self.popups).send(request);
        }
    }
    fn download(&self, _: &DownloadRequest) -> Option<PathBuf> {
        self.saves_to.clone()
    }
}

struct Heard {
    events: Receiver<PaneEvent>,
    popups: Receiver<PopupRequest>,
    opened: Receiver<Reply<Arc<dyn Pane>>>,
}

fn setup(keeps_popups: bool, saves_to: Option<&Path>) -> (PaneSetup, Heard) {
    setup_that_opens(keeps_popups, saves_to, None)
}

fn setup_that_opens(
    keeps_popups: bool,
    saves_to: Option<&Path>,
    opens_with: Option<PaneSetup>,
) -> (PaneSetup, Heard) {
    let (events, heard_events) = channel();
    let (popups, heard_popups) = channel();
    let (opened, heard_opened) = channel();
    let setup = PaneSetup {
        place: Place {
            window: WindowHandle(1),
            bounds: Rect::new(100, 50, 400, 300),
            is_shown: true,
        },
        client: Arc::new(App {
            events: Mutex::new(events),
            keeps_popups,
            popups: Mutex::new(popups),
            saves_to: saves_to.map(PathBuf::from),
            opens_with: Mutex::new(opens_with),
            opened: Mutex::new(opened),
        }),
        user_agent: None,
        start_scripts: Vec::new(),
        shows_dialogs: false,
    };
    let heard = Heard {
        events: heard_events,
        popups: heard_popups,
        opened: heard_opened,
    };
    (setup, heard)
}

struct Rig {
    panes: ChromiumPanes,
    helpers: Receiver<Played>,
    windows: Receiver<Window>,
    data: tempfile::TempDir,
    thread: Arc<OneThread>,
    system: Arc<FakeWindows>,
    launches_fail: Arc<AtomicBool>,
    keeps_files: Arc<AtomicBool>,
}

impl Rig {
    /// Everything asked for so far is done, also what goes from the desk to the window's thread and back.
    async fn is_quiet(&self) {
        for _ in 0..3 {
            let (done, waits) = channel();
            self.panes.processes().await.unwrap();
            self.thread.run(Box::new(move || {
                let _ = done.send(());
            }));
            next(&waits);
        }
        self.panes.processes().await.unwrap();
    }
}

fn rig() -> Rig {
    rig_in(tempfile::tempdir().unwrap())
}

/// An app that starts in a folder.
fn rig_in(data: tempfile::TempDir) -> Rig {
    let (started, helpers) = channel();
    let (done, windows) = channel();
    let system = Arc::new(FakeWindows {
        next: AtomicIsize::new(1),
        done: Mutex::new(done),
        refuses: AtomicBool::new(false),
        gate: Mutex::default(),
        gone: Mutex::default(),
    });
    let (thread, launches_fail) = (OneThread::start(), Arc::new(AtomicBool::new(false)));
    let keeps_files = Arc::new(AtomicBool::new(false));
    let launcher = FakeLauncher {
        started,
        fails: Arc::clone(&launches_fail),
        keeps_files: Arc::clone(&keeps_files),
    };
    let line = start(
        Arc::<OneThread>::clone(&thread),
        Arc::<FakeWindows>::clone(&system),
        Box::new(launcher),
        data.path().to_owned(),
    );
    Rig {
        panes: ChromiumPanes {
            line,
            data_dir: data.path().to_owned(),
        },
        helpers,
        windows,
        data,
        thread,
        system,
        launches_fail,
        keeps_files,
    }
}

fn profile() -> ProfileName {
    ProfileName::from_jar("kng-one").unwrap()
}

/// A pane, the helper that made it, and its page.
async fn opened(rig: &Rig, setup: PaneSetup) -> (Arc<dyn Pane>, Played, NewPage) {
    let pane = rig.panes.create(&profile(), setup);
    let helper = next(&rig.helpers);
    assert!(matches!(helper.hear(), ToHelper::Start { .. }));
    let page = helper.make();
    (pane.await.unwrap(), helper, page)
}

fn failed(kind: ProcessKind, exit_code: Option<i32>) -> PaneEvent {
    PaneEvent::ProcessFailed(ProcessFailure {
        kind,
        reason: ProcessFailureReason::Crashed,
        exit_code,
    })
}

#[test]
fn the_saved_profiles_are_the_folders_with_their_name() {
    let rig = rig();
    let names = |panes: &ChromiumPanes| -> Vec<ProfileName> {
        let profiles = panes.saved_profiles().unwrap();
        profiles.into_iter().map(|profile| profile.name).collect()
    };
    assert!(names(&rig.panes).is_empty());
    for folder in [profile().folder(), "Crashpad".to_owned()] {
        std::fs::create_dir(rig.data.path().join(folder)).unwrap();
    }
    assert_eq!(names(&rig.panes), [profile()]);

    // Before the first pane the folder is not there. What cannot be read is no empty list.
    let at = |path: PathBuf| ChromiumPanes {
        line: Arc::clone(&rig.panes.line),
        data_dir: path,
    };
    assert!(names(&at(rig.data.path().join("gone"))).is_empty());
    let file = rig.data.path().join("file");
    std::fs::write(&file, "text").unwrap();
    let refused = at(file).saved_profiles();
    assert!(matches!(refused, Err(PaneError::ProfilesUnreadable { .. })));
}

#[tokio::test]
async fn nothing_starts_before_the_first_pane() {
    let rig = rig();
    assert!(rig.panes.processes().await.unwrap().is_empty());
    assert_eq!(rig.panes.shut_down().await, Ok(()));
    assert!(rig.helpers.try_recv().is_err());
    let (_pane, _helper, page) = opened(&rig, setup(false, None).0).await;
    assert_eq!(
        (page.folder.as_str(), page.width),
        (profile().folder().as_str(), 400)
    );
    assert_eq!(next(&rig.windows), Window::Shown(Host(page.window), true));
}

#[tokio::test]
async fn a_command_gets_its_own_answer_and_a_crash_of_the_page_answers_the_rest() {
    let rig = rig();
    let (pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let (one, two) = (
        pane.send(None, "A.a", Value::Null),
        pane.send(None, "B.b", Value::Null),
    );
    for _ in 0..2 {
        assert_eq!(helper.hear(), ToHelper::DevTools { pane: page.pane });
    }
    (helper.said)(Said::Message(
        ToApp::DevTools { pane: page.pane },
        br#"{"id":2,"result":{"is":"two"}}"#.to_vec(),
    ));
    assert_eq!(two.await, Ok(json!({"is": "two"})));
    helper.say(ToApp::Event {
        pane: page.pane,
        event: failed(ProcessKind::Page, None),
    });
    assert_eq!(one.await, Err(PaneError::PageCrashed));
    // The pane itself lives on.
    assert_eq!(pane.reload().await, Ok(()));
}

#[tokio::test]
async fn what_should_follow_an_answer_is_not_said_to_the_page_after_a_crash() {
    let rig = rig();
    let (pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let command = ToHelper::DevTools { pane: page.pane };
    let past_the_viewport = json!({"captureBeyondViewport": true});
    let picture = pane.send(None, "Page.captureScreenshot", past_the_viewport);
    let first = next(&helper.heard);
    assert_eq!(first.0, command);
    let id = serde_json::from_slice::<Value>(&first.1).unwrap()["id"].clone();
    helper.say(ToApp::Event {
        pane: page.pane,
        event: failed(ProcessKind::Page, None),
    });
    assert_eq!(picture.await, Err(PaneError::PageCrashed));
    // The next page answers under the same number.
    let late = json!({"id": id, "result": {}}).to_string();
    let from = ToApp::DevTools { pane: page.pane };
    (helper.said)(Said::Message(from, late.into_bytes()));
    let _next = pane.send(None, "A.a", Value::Null);
    let (_, body) = next(&helper.heard);
    let said: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(said["method"], "A.a");
}

#[tokio::test]
async fn the_scroll_bars_come_back_before_a_picture_past_the_viewport_is_heard() {
    let rig = rig();
    let (pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let command = ToHelper::DevTools { pane: page.pane };
    let answer = |id: u64| {
        let text = json!({"id": id, "result": {}}).to_string();
        (helper.said)(Said::Message(
            ToApp::DevTools { pane: page.pane },
            text.into_bytes(),
        ));
    };
    let past = json!({"captureBeyondViewport": true});
    let picture = pane.send(None, "Page.captureScreenshot", past);
    assert_eq!(helper.hear(), command);
    answer(1);
    assert_eq!(picture.await, Ok(json!({})));
    assert_eq!(helper.hear(), command);
    // Nobody waits for the second one, and it brings no other.
    answer(2);
    let plain = pane.send(None, "Page.captureScreenshot", Value::Null);
    assert_eq!(helper.hear(), command);
    answer(3);
    assert_eq!(plain.await, Ok(json!({})));
    assert_eq!(pane.reload().await, Ok(()));
    assert_eq!(helper.hear(), ToHelper::Reload { pane: page.pane });
}

#[tokio::test]
async fn a_browser_that_ends_by_itself_closes_every_pane_and_the_next_pane_starts_another() {
    let rig = rig();
    let (setup_one, heard) = setup(false, None);
    let (pane, helper, page) = opened(&rig, setup_one).await;
    let waits = pane.send(None, "A.a", Value::Null);
    helper.hear();
    helper.end();
    assert_eq!(waits.await, Err(PaneError::BrowserCrashed));
    assert_eq!(next(&heard.events), failed(ProcessKind::Browser, Some(7)));
    assert_eq!(next(&heard.events), PaneEvent::Closed);
    assert_eq!(pane.reload().await, Err(PaneError::Closed));
    // Nobody else will say that its window is free.
    let host = Host(page.window);
    for expected in [
        Window::Shown(host, true),
        Window::Shown(host, false),
        Window::Destroyed(host),
    ] {
        assert_eq!(next(&rig.windows), expected);
    }
    opened(&rig, setup(false, None).0).await;
}

#[tokio::test]
async fn a_new_browser_waits_until_the_last_one_has_let_go_of_its_files() {
    let rig = rig();
    let (_pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let ended = rig.panes.shut_down();
    assert_eq!(helper.hear(), ToHelper::Close { pane: page.pane });
    assert_eq!(helper.hear(), ToHelper::Quit);
    let second = rig.panes.create(&profile(), setup(false, None).0);
    rig.is_quiet().await;
    assert!(rig.helpers.try_recv().is_err());
    helper.end();
    assert_eq!(ended.await, Ok(()));
    let helper = next(&rig.helpers);
    helper.hear();
    helper.make();
    assert!(second.await.is_ok());
}

fn opens(url: &str) -> Question {
    Question::Popup {
        url: url.into(),
        is_user_initiated: true,
        size: Some((300, 200)),
    }
}

#[tokio::test]
async fn a_popup_the_app_drops_is_refused() {
    let rig = rig();
    let (_pane, helper, page) = opened(&rig, setup(false, None).0).await;
    assert_eq!(helper.ask(page.pane, opens("http://a/")), Answer::No);
}

#[tokio::test]
async fn a_kept_popup_opens_until_the_page_that_asked_is_gone() {
    let rig = rig();
    let (opener_setup, opener) = setup(true, None);
    let (first, helper, page) = opened(&rig, opener_setup).await;
    // What the page says before that is told when the app takes the popup.
    for is_opener_gone in [false, true] {
        let Answer::Popup { pane, .. } = helper.ask(page.pane, opens("http://a/")) else {
            panic!("refused");
        };
        helper.say(ToApp::Event {
            pane,
            event: PaneEvent::DomReady,
        });
        let request = next(&opener.popups);
        if is_opener_gone {
            assert_eq!(first.close().await, Ok(()));
        }
        let (taken, popup) = setup(false, None);
        let opened = request.open(taken).await;
        if is_opener_gone {
            assert_eq!(opened.err(), Some(PaneError::Closed));
        } else {
            assert!(opened.is_ok());
            assert_eq!(next(&popup.events), PaneEvent::DomReady);
        }
    }
}

#[tokio::test]
async fn a_pane_of_a_profile_that_is_being_deleted_waits_for_the_end_of_it() {
    let rig = rig();
    let (_pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let deleted = rig.panes.delete_profile(&profile());
    let second = rig.panes.create(&profile(), setup(false, None).0);
    assert_eq!(helper.hear(), ToHelper::Close { pane: page.pane });
    let ToHelper::ClearProfile { clear, .. } = helper.hear() else {
        panic!("not cleared");
    };
    rig.is_quiet().await;
    assert!(helper.heard.try_recv().is_err());
    helper.say(ToApp::Cleared { clear, error: None });
    assert_eq!(deleted.await, Ok(()));
    helper.make();
    assert!(second.await.is_ok());
}

#[tokio::test]
async fn a_profile_no_browser_holds_is_deleted_with_its_folder() {
    let rig = rig();
    let folder = rig.data.path().join(profile().folder());
    std::fs::create_dir(&folder).unwrap();
    assert_eq!(rig.panes.delete_profile(&profile()).await, Ok(()));
    assert!(!folder.exists() && rig.helpers.try_recv().is_err());
}

#[tokio::test]
async fn a_cut_stays_where_it_is_on_the_window_when_the_pane_moves() {
    let rig = rig();
    let (pane, _helper, page) = opened(&rig, setup(false, None).0).await;
    let host = Host(page.window);
    next(&rig.windows);
    pane.cut(vec![Rect::new(120, 60, 50, 50)]).await.unwrap();
    pane.place(Rect::new(110, 50, 400, 300)).await.unwrap();
    for x in [20, 10] {
        let hole = Rect::new(x, 10, 50, 50);
        assert_eq!(next(&rig.windows), Window::Cut(host, vec![hole]));
    }
}

#[tokio::test]
async fn the_users_mouse_is_held_back_from_the_page_and_given_again() {
    let rig = rig();
    let (pane, _helper, page) = opened(&rig, setup(false, None).0).await;
    let host = Host(page.window);
    next(&rig.windows);
    for takes in [false, true] {
        pane.take_input(takes).await.unwrap();
        assert_eq!(next(&rig.windows), Window::TakesInput(host, takes));
    }
}

#[tokio::test]
async fn a_color_lies_over_the_window_of_its_own_pane() {
    let rig = rig();
    let (pane, _helper, page) = opened(&rig, setup(false, None).0).await;
    next(&rig.windows);
    let tint = Tint {
        color: [9, 8, 7],
        opacity: 0.5,
        fade: Duration::ZERO,
    };
    pane.tint(tint).await.unwrap();
    let tinted = Window::Tinted(Host(page.window), [9, 8, 7]);
    assert_eq!(next(&rig.windows), tinted);
}

#[tokio::test]
async fn a_pane_that_is_still_being_made_closes_with_the_others() {
    let rig = rig();
    let (goes_on, held) = channel();
    rig.thread.run(Box::new(move || next(&held)));
    // Its window waits for the thread of the windows.
    let pane = rig.panes.create(&profile(), setup(false, None).0);
    let closed = rig.panes.shut_down();
    assert!(pane.await.is_err());
    goes_on.send(()).unwrap();
    assert_eq!(closed.await, Ok(()));
    assert_eq!(next(&rig.windows), Window::Destroyed(Host(1)));
    assert!(rig.helpers.try_recv().is_err(), "no browser starts for it");
}

fn file() -> Question {
    Question::Download {
        url: "http://a/file".into(),
        file_name: "file".into(),
        mime_type: String::new(),
        total: None,
    }
}

#[tokio::test]
async fn a_download_goes_to_a_whole_path_or_nowhere() {
    let rig = rig();
    let path = rig.data.path().join("file");
    // Chromium takes its paths as text, and this is none.
    #[cfg(windows)]
    let name = <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&[0xD800]);
    #[cfg(unix)]
    let name = <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(vec![0xFF]);
    let no_text = rig.data.path().join(name);
    for (saves_to, is_saved) in [
        (Some(path.as_path()), true),
        (Some(Path::new("file")), false),
        (Some(no_text.as_path()), false),
        (None, false),
    ] {
        let (pane_setup, heard) = setup(false, saves_to);
        let pane = rig.panes.create(&profile(), pane_setup);
        let helper = next(&rig.helpers);
        helper.hear();
        let page = helper.make();
        let pane = pane.await.unwrap();
        let answer = helper.ask(page.pane, file());
        pane.close().await.unwrap();
        let mut told = Vec::new();
        while told.last() != Some(&PaneEvent::Closed) {
            told.push(next(&heard.events));
        }
        if is_saved {
            assert_eq!(answer, Answer::SaveTo(path.clone()));
        } else {
            assert_eq!(answer, Answer::No);
        }
        // One that had a path ends with the pane, whoever ended it.
        let ends = told.iter().filter(|event| {
            matches!(
                event,
                PaneEvent::DownloadFinished {
                    completed: false,
                    ..
                }
            )
        });
        assert_eq!(ends.count(), usize::from(saves_to.is_some()));
        rig.panes.shut_down();
        helper.end();
    }
}

#[tokio::test]
async fn two_downloads_to_one_path_both_end_with_the_pane() {
    let rig = rig();
    let path = rig.data.path().join("file");
    let (pane_setup, heard) = setup(false, Some(&path));
    let (pane, helper, page) = opened(&rig, pane_setup).await;
    for _ in 0..2 {
        assert_eq!(helper.ask(page.pane, file()), Answer::SaveTo(path.clone()));
    }
    let ended = |completed| PaneEvent::DownloadFinished {
        path: path.clone(),
        completed,
    };
    helper.say(ToApp::Event {
        pane: page.pane,
        event: ended(true),
    });
    assert_eq!(next(&heard.events), ended(true));
    pane.close().await.unwrap();
    assert_eq!(next(&heard.events), ended(false));
    assert_eq!(next(&heard.events), PaneEvent::Closed);
}

/// The browser of `rig` was asked to end, and has not ended.
async fn ending(rig: &Rig) -> (Played, NewPage, Reply<()>) {
    let (_pane, helper, page) = opened(rig, setup(false, None).0).await;
    let ended = rig.panes.shut_down();
    assert_eq!(helper.hear(), ToHelper::Close { pane: page.pane });
    assert_eq!(helper.hear(), ToHelper::Quit);
    (helper, page, ended)
}

#[tokio::test]
async fn a_page_that_asks_while_the_browser_ends_hears_no_at_once() {
    let rig = rig();
    let (helper, page, _ended) = ending(&rig).await;
    assert_eq!(helper.ask(page.pane, opens("http://a/")), Answer::No);
}

#[tokio::test]
async fn a_question_of_the_last_browser_is_not_answered_to_the_next_one() {
    let rig = rig();
    let (opener_setup, opener) = setup(true, None);
    let (_pane, first, page) = opened(&rig, opener_setup).await;
    let (open, gate) = channel();
    *lock(&rig.system.gate) = Some(gate);
    first.say(ToApp::Ask {
        ask: 5,
        pane: page.pane,
        question: opens("http://a/"),
    });
    // Dropping it here would wait for the gate.
    let _request = next(&opener.popups);
    first.end();
    let second = rig.panes.create(&profile(), setup(false, None).0);
    open.send(()).unwrap();
    let helper = next(&rig.helpers);
    helper.hear();
    helper.make();
    let _second = second.await.unwrap();
    rig.is_quiet().await;
    let rest: Vec<_> = helper
        .heard
        .try_iter()
        .map(|(message, _)| message)
        .collect();
    assert_eq!(rest, []);
}

fn clear_asked_of(helper: &Played) -> u64 {
    let ToHelper::ClearProfile { clear, .. } = helper.hear() else {
        panic!("not cleared");
    };
    clear
}

#[tokio::test]
async fn a_profile_is_cleared_by_the_next_browser_when_the_last_one_is_ending() {
    let rig = rig();
    let (helper, _, _ended) = ending(&rig).await;
    let cleared = rig.panes.clear_profile(&profile());
    rig.is_quiet().await;
    helper.end();
    let helper = next(&rig.helpers);
    helper.hear();
    let clear = clear_asked_of(&helper);
    helper.say(ToApp::Cleared { clear, error: None });
    assert_eq!(cleared.await, Ok(()));
}

/// On macOS, where Chromium stays in the app.
#[tokio::test]
async fn a_profile_is_deleted_through_a_page_while_chromium_keeps_its_files() {
    let rig = rig();
    let folder = rig.data.path().join(profile().folder());
    std::fs::create_dir(&folder).unwrap();
    rig.keeps_files.store(true, Ordering::Relaxed);
    let deleted = rig.panes.delete_profile(&profile());
    let helper = next(&rig.helpers);
    helper.hear();
    let clear = clear_asked_of(&helper);
    helper.say(ToApp::Cleared { clear, error: None });
    assert_eq!(deleted.await, Ok(()));
    assert!(folder.exists());
    assert_eq!(rig.panes.saved_profiles(), Ok(Vec::new()));
}

/// The browser that draws the app holds the folder of each profile it opened.
#[tokio::test]
async fn a_profile_deleted_in_the_browser_of_the_app_goes_at_the_next_start_unless_it_is_used_again()
 {
    let rig = rig();
    let names = ["kng-gone", "kng-again"].map(|name| ProfileName::from_jar(name).unwrap());
    let folders = names
        .each_ref()
        .map(|name| rig.data.path().join(name.folder()));
    rig.panes.keep_warm();
    let helper = next(&rig.helpers);
    helper.hear();
    for (name, folder) in names.iter().zip(&folders) {
        std::fs::create_dir(folder).unwrap();
        let deleted = rig.panes.delete_profile(name);
        let clear = clear_asked_of(&helper);
        helper.say(ToApp::Cleared { clear, error: None });
        assert_eq!(deleted.await, Ok(()));
        assert!(folder.exists());
    }
    assert_eq!(rig.panes.saved_profiles(), Ok(Vec::new()));
    let used = rig.panes.create(&names[1], setup(false, None).0);
    helper.make();
    let _pane = used.await.unwrap();
    assert_eq!(rig.panes.saved_profiles().unwrap().len(), 1);

    // A crash of the browser is no start of the app.
    helper.end();
    rig.is_quiet().await;
    rig.panes.keep_warm();
    next(&rig.helpers);
    assert!(folders[0].exists());
    let next_start = rig_in(rig.data);
    next_start.panes.keep_warm();
    next(&next_start.helpers);
    assert!(!folders[0].exists() && folders[1].exists());
}

#[tokio::test]
async fn a_profile_whose_delete_nobody_can_note_says_so() {
    let rig = rig();
    std::fs::create_dir(rig.data.path().join("deleted-profiles.new")).unwrap();
    rig.panes.keep_warm();
    let helper = next(&rig.helpers);
    helper.hear();
    let deleted = rig.panes.delete_profile(&profile());
    let clear = clear_asked_of(&helper);
    helper.say(ToApp::Cleared { clear, error: None });
    assert!(matches!(deleted.await, Err(PaneError::System { .. })));
    // One that is on the list for ever would lose what it holds at each start.
    std::fs::create_dir(rig.data.path().join("deleted-profiles.json")).unwrap();
    let refused = rig.panes.create(&profile(), setup(false, None).0).await;
    assert!(matches!(refused.err(), Some(PaneError::System { .. })));
}

#[tokio::test]
async fn a_shut_down_closes_the_panes_and_leaves_the_app_its_page() {
    let rig = rig();
    rig.panes.keep_warm();
    let (_own, helper, own) = own_opened(&rig, Own::that_hears_nothing(None)).await;
    let other = ProfileName::from_jar("kng-two").unwrap();
    let pane = rig.panes.create(&other, setup(false, None).0);
    let page = helper.make();
    let pane = pane.await.unwrap();
    assert_eq!(rig.panes.shut_down().await, Ok(()));
    assert!(pane.state().is_closed);
    assert_eq!(helper.hear(), ToHelper::Close { pane: page.pane });
    rig.is_quiet().await;
    assert!(
        helper.heard.try_recv().is_err(),
        "only the pane, not {}",
        own.pane
    );
}

/// The driver answers the boxes of a pane, and the person those of a window that a page opened.
#[tokio::test]
async fn the_person_answers_the_boxes_of_a_page_that_is_opened_so() {
    let rig = rig();
    let (mut with_boxes, _heard) = setup(true, None);
    with_boxes.shows_dialogs = true;
    let (_pane, helper, page) = opened(&rig, with_boxes).await;
    assert_eq!(helper.hear(), ToHelper::ShowBoxes { pane: page.pane });

    let (opener, heard) = setup(true, None);
    let opener = rig.panes.create(&profile(), opener);
    let page = helper.make();
    let _opener = opener.await.unwrap();
    let Answer::Popup { pane, .. } = helper.ask(page.pane, opens("https://one.example/")) else {
        panic!("refused");
    };
    let (mut with_boxes, _heard) = setup(false, None);
    with_boxes.shows_dialogs = true;
    let popup = next(&heard.popups).open(with_boxes).await;
    assert!(popup.is_ok());
    // Its place goes first.
    let mut said = std::iter::repeat_with(|| helper.hear());
    assert!(said.any(|word| word == ToHelper::ShowBoxes { pane }));
}

/// On macOS too. The delete comes first, whether a browser ends at that moment or none runs.
#[tokio::test]
async fn a_shut_down_right_after_such_a_delete_waits_for_it() {
    for is_one_ending in [false, true] {
        let rig = rig();
        rig.keeps_files.store(true, Ordering::Relaxed);
        let last = if is_one_ending {
            Some(ending(&rig).await)
        } else {
            None
        };
        let deleted = rig.panes.delete_profile(&profile());
        let ended = rig.panes.shut_down();
        rig.is_quiet().await;
        if let Some((last, _, last_ended)) = last {
            assert!(rig.helpers.try_recv().is_err(), "one at a time");
            last.end();
            assert_eq!(last_ended.await, Ok(()));
        }
        let helper = next(&rig.helpers);
        helper.hear();
        let clear = clear_asked_of(&helper);
        rig.is_quiet().await;
        assert!(helper.heard.try_recv().is_err());
        helper.say(ToApp::Cleared { clear, error: None });
        assert_eq!(deleted.await, Ok(()));
        assert_eq!(helper.hear(), ToHelper::Quit);
        helper.end();
        assert_eq!(ended.await, Ok(()));
    }
}

#[tokio::test]
async fn such_a_delete_with_no_browser_to_do_it_says_so_and_holds_up_nothing() {
    let rig = rig();
    rig.keeps_files.store(true, Ordering::Relaxed);
    rig.launches_fail.store(true, Ordering::Relaxed);
    let deleted = rig.panes.delete_profile(&profile());
    assert_eq!(deleted.await, Err(PaneError::Unavailable));
    rig.launches_fail.store(false, Ordering::Relaxed);
    opened(&rig, setup(false, None).0).await;
}

#[tokio::test]
async fn a_browser_that_deletes_a_profile_ends_after_that() {
    let rig = rig();
    let (_pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let deleted = rig.panes.delete_profile(&profile());
    let ended = rig.panes.shut_down();
    assert_eq!(helper.hear(), ToHelper::Close { pane: page.pane });
    let clear = clear_asked_of(&helper);
    rig.is_quiet().await;
    assert!(helper.heard.try_recv().is_err());
    helper.say(ToApp::Cleared { clear, error: None });
    assert_eq!(deleted.await, Ok(()));
    assert_eq!(helper.hear(), ToHelper::Quit);
    helper.end();
    assert_eq!(ended.await, Ok(()));
}

#[tokio::test]
async fn a_profile_that_was_not_cleared_says_so() {
    let rig = rig();
    let (_pane, helper, _) = opened(&rig, setup(false, None).0).await;
    let refused = rig.panes.clear_profile(&profile());
    let error = Some("no".to_owned());
    helper.say(ToApp::Cleared {
        clear: clear_asked_of(&helper),
        error,
    });
    assert!(matches!(refused.await, Err(PaneError::System { message, .. }) if message == "no"));
    let cut_off = rig.panes.clear_profile(&profile());
    clear_asked_of(&helper);
    helper.end();
    assert_eq!(cut_off.await, Err(PaneError::BrowserCrashed));
}

#[tokio::test]
async fn a_popup_opened_on_another_thread_waits_until_its_page_is_known() {
    let rig = rig();
    let (opener_setup, opener) = setup(true, None);
    let (_pane, helper, page) = opened(&rig, opener_setup).await;
    let (open, gate) = channel();
    *lock(&rig.system.gate) = Some(gate);
    helper.say(ToApp::Ask {
        ask: 5,
        pane: page.pane,
        question: opens("http://a/"),
    });
    let request = next(&opener.popups);
    // From here on the window is being made. An `open` before that is kept for the desk and comes back at once.
    let until = Instant::now() + LIMIT;
    while lock(&rig.system.gate).is_some() {
        assert!(Instant::now() < until, "no window was asked for");
        thread::yield_now();
    }
    let (asked, was_asked) = channel();
    thread::spawn(move || {
        let _ = asked.send(request.open(setup(false, None).0));
    });
    // Its window is not there yet. An `open` that comes through now would find no popup.
    assert!(was_asked.recv_timeout(Duration::from_millis(200)).is_err());
    open.send(()).unwrap();
    assert!(next(&was_asked).await.is_ok());
}

#[tokio::test]
async fn a_popup_opened_at_once_starts_with_what_it_is_opened_with() {
    let rig = rig();
    let mut own = setup(false, None).0;
    own.user_agent = Some("Popup/1.0".to_owned());
    own.start_scripts = vec!["1".to_owned()];
    let (opener_setup, opener) = setup_that_opens(false, None, Some(own));
    let (_pane, helper, page) = opened(&rig, opener_setup).await;
    let Answer::Popup { start, .. } = helper.ask(page.pane, opens("http://a/")) else {
        panic!("refused");
    };
    let expected = PopupStart {
        user_agent: Some("Popup/1.0".to_owned()),
        start_scripts: vec!["1".to_owned()],
    };
    assert_eq!(start, Some(expected));
    assert!(next(&opener.opened).await.is_ok());
}

#[tokio::test]
async fn a_pane_no_window_takes_stays_as_it_was_and_a_later_move_counts() {
    let rig = rig();
    let (pane, _helper, page) = opened(&rig, setup(false, None).0).await;
    let host = Host(page.window);
    pane.cut(vec![Rect::new(120, 60, 50, 50)]).await.unwrap();
    rig.system.refuses.store(true, Ordering::Relaxed);
    let elsewhere = Place {
        window: WindowHandle(2),
        bounds: Rect::new(0, 0, 40, 30),
        is_shown: true,
    };
    assert_eq!(pane.move_to(elsewhere).await, Err(PaneError::BadWindow));
    pane.place(Rect::new(110, 50, 400, 300)).await.unwrap();
    // The window's thread waits until the desk has both, so the first is refused after the second was asked for.
    let (go_on, held) = channel();
    rig.thread.run(Box::new(move || next(&held)));
    let refused = pane.move_to(elsewhere);
    let cut = pane.cut(vec![Rect::new(10, 10, 5, 5)]);
    rig.panes.processes().await.unwrap();
    go_on.send(()).unwrap();
    cut.await.unwrap();
    assert_eq!(refused.await, Err(PaneError::BadWindow));
    rig.is_quiet().await;
    pane.place(Rect::new(5, 5, 40, 30)).await.unwrap();
    let cuts: Vec<_> = rig
        .windows
        .try_iter()
        .filter(|done| matches!(done, Window::Cut(..)))
        .collect();
    let expected = [
        Rect::new(20, 10, 50, 50),
        Rect::new(10, 10, 50, 50),
        Rect::new(10, 10, 5, 5),
        Rect::new(5, 5, 5, 5),
    ];
    assert_eq!(cuts, expected.map(|hole| Window::Cut(host, vec![hole])));
}

#[tokio::test]
async fn a_zoom_that_is_none_is_refused_and_a_good_one_is_told_before_its_answer() {
    let rig = rig();
    let (pane_setup, heard) = setup(false, None);
    let (pane, helper, page) = opened(&rig, pane_setup).await;
    for factor in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
        assert!(pane.set_zoom(factor).await.is_err(), "{factor}");
    }
    assert_eq!(pane.set_zoom(2.0).await, Ok(()));
    assert_eq!(
        heard.events.try_recv(),
        Ok(PaneEvent::ZoomChanged { factor: 2.0 })
    );
    let zoom = ToHelper::Zoom {
        pane: page.pane,
        factor: 2.0,
    };
    assert_eq!(helper.hear(), zoom);
}

#[tokio::test]
async fn a_pane_that_cannot_be_made_says_so_and_leaves_no_window() {
    let rig = rig();
    rig.launches_fail.store(true, Ordering::Relaxed);
    let pane = rig.panes.create(&profile(), setup(false, None).0);
    assert_eq!(pane.await.err(), Some(PaneError::Unavailable));
    assert!(matches!(next(&rig.windows), Window::Destroyed(_)));
    rig.launches_fail.store(false, Ordering::Relaxed);
    let pane = rig.panes.create(&profile(), setup(false, None).0);
    let helper = next(&rig.helpers);
    helper.hear();
    let ToHelper::Create(page) = helper.hear() else {
        panic!("no page was asked for");
    };
    helper.say(ToApp::NotCreated {
        pane: page.pane,
        message: "no".into(),
    });
    assert!(matches!(pane.await, Err(PaneError::System { message, .. }) if message == "no"));
    assert_eq!(next(&rig.windows), Window::Destroyed(Host(page.window)));
}

#[tokio::test]
async fn a_page_that_goes_by_itself_closes_its_pane() {
    let rig = rig();
    let (pane_setup, heard) = setup(false, None);
    let (pane, helper, page) = opened(&rig, pane_setup).await;
    helper.say(ToApp::Gone { pane: page.pane });
    assert_eq!(next(&heard.events), PaneEvent::Closed);
    assert!(pane.state().is_closed);
    assert_eq!(pane.reload().await, Err(PaneError::Closed));
}

#[tokio::test]
async fn a_link_for_a_tab_opens_beside_the_page_that_asked_and_not_after_it_is_gone() {
    let rig = rig();
    let (opener_setup, opener) = setup(true, None);
    let (first, helper, page) = opened(&rig, opener_setup).await;
    for is_opener_gone in [false, true] {
        let question = Question::Link {
            url: "http://a/".into(),
            is_user_initiated: true,
        };
        assert_eq!(helper.ask(page.pane, question), Answer::No);
        let request = next(&opener.popups);
        if is_opener_gone {
            assert_eq!(first.close().await, Ok(()));
        }
        let opened = request.open(setup(false, None).0);
        if is_opener_gone {
            assert_eq!(opened.await.err(), Some(PaneError::Closed));
        } else {
            let tab = helper.make();
            assert!(opened.await.is_ok());
            assert_eq!(tab.url.as_deref(), Some("http://a/"));
            assert_eq!(tab.folder, page.folder);
        }
    }
}

#[tokio::test]
async fn a_word_about_a_page_that_nobody_has_changes_nothing() {
    let rig = rig();
    let (pane, helper, page) = opened(&rig, setup(false, None).0).await;
    helper.say(ToApp::Gone {
        pane: page.pane + 1,
    });
    helper.say(ToApp::Cleared {
        clear: 99,
        error: None,
    });
    rig.is_quiet().await;
    let destroyed = |window| matches!(window, Window::Destroyed(_));
    assert!(!rig.windows.try_iter().any(destroyed));
    assert_eq!(pane.reload().await, Ok(()));
}

#[tokio::test]
async fn a_browser_that_is_kept_warm_starts_without_a_page_and_stays_without_one() {
    let rig = rig();
    rig.panes.keep_warm();
    let helper = next(&rig.helpers);
    assert!(matches!(helper.hear(), ToHelper::Start { .. }));
    let pane = rig.panes.create(&profile(), setup(false, None).0);
    let page = helper.make();
    assert_eq!(pane.await.unwrap().close().await, Ok(()));
    assert_eq!(helper.hear(), ToHelper::Close { pane: page.pane });
    let told = helper.heard.recv_timeout(IDLE_LIMIT * 2);
    assert!(told.is_err(), "{told:?}");
}

/// The app's end of its own page.
struct Own {
    calls: Mutex<Sender<String>>,
    dragged: Mutex<Sender<Vec<PathBuf>>>,
    /// Says that a file is asked for, and holds it back.
    gate: Option<Mutex<(Sender<()>, Receiver<()>)>>,
}

impl Own {
    fn that_hears_nothing(gate: Option<(Sender<()>, Receiver<()>)>) -> OwnPage {
        OwnPage {
            url: format!("{OWN_ORIGIN}index.html"),
            bridge: String::new(),
            background: None,
            client: Arc::new(Self {
                calls: Mutex::new(channel().0),
                dragged: Mutex::new(channel().0),
                gate: gate.map(Mutex::new),
            }),
        }
    }
}

/// The app's own page, the helper that made it, and its handle.
async fn own_opened(rig: &Rig, own: OwnPage) -> (Arc<dyn Pane>, Played, NewPage) {
    let shown = rig.panes.open_own(&profile(), setup(false, None).0, own);
    let helper = next(&rig.helpers);
    assert!(matches!(helper.hear(), ToHelper::Start { .. }));
    let page = helper.make();
    (shown.await.unwrap(), helper, page)
}

impl OwnPageClient for Own {
    fn file(&self, path: &str) -> Option<OwnFile> {
        if let Some(gate) = &self.gate {
            let gate = lock(gate);
            let _ = gate.0.send(());
            next(&gate.1);
        }
        (path == "/index.html").then(|| OwnFile {
            mime_type: "text/html".into(),
            headers: vec![("x-one".into(), "1".into())],
            bytes: b"page".to_vec(),
        })
    }
    fn called(&self, text: &str, speaker: &Speaker) {
        let word = Word {
            kind: 1,
            number: 2,
            index: 3,
        };
        speaker.say(word, true, format!("heard {text}").into_bytes());
        let _ = lock(&self.calls).send(text.to_owned());
    }
    fn dragged(&self, files: Vec<PathBuf>) {
        let _ = lock(&self.dragged).send(files);
    }
}

#[tokio::test]
async fn a_page_of_the_app_is_behind_its_color_until_it_has_drawn_itself() {
    let rig = rig();
    let own = OwnPage {
        background: Some([24, 24, 27]),
        ..Own::that_hears_nothing(None)
    };
    let (_shown, helper, page) = own_opened(&rig, own).await;
    let host = Host(page.window);
    // It is there before the window shows.
    assert_eq!(next(&rig.windows), Window::Covered(host, [24, 24, 27]));
    let late = Window::LetsPictureGo(host, LONGEST_COVER);
    assert_eq!(
        next(&rig.windows),
        late,
        "one that never speaks is seen too"
    );
    assert_eq!(next(&rig.windows), Window::Shown(host, true));

    let calls = || {
        let called = ToApp::Called { pane: page.pane };
        (helper.said)(Said::Message(called, b"begins".to_vec()));
    };
    let answers = |what: &str| {
        let answer = format!(r#"{{"id":{FIRST_FRAME},{what}}}"#);
        let message = ToApp::DevTools { pane: page.pane };
        (helper.said)(Said::Message(message, answer.into_bytes()));
    };
    calls();
    let (message, body) = next(&helper.heard);
    assert_eq!(message, ToHelper::DevTools { pane: page.pane });
    let command: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(command["id"], FIRST_FRAME);
    assert_eq!(command["params"], second_frame());
    assert!(matches!(helper.hear(), ToHelper::Say { .. }));
    rig.is_quiet().await;
    assert!(rig.windows.try_recv().is_err(), "it has not drawn yet");
    answers(r#""result":{}"#);
    let at_once = Window::LetsPictureGo(host, Duration::ZERO);
    assert_eq!(next(&rig.windows), at_once);

    // Only the first word asks.
    calls();
    assert!(matches!(helper.hear(), ToHelper::Say { .. }));
    rig.is_quiet().await;
    assert!(helper.heard.try_recv().is_err());
}

#[tokio::test]
async fn a_page_of_the_app_is_closed_once_chromium_is_out_of_its_window() {
    // By a word of Chromium, or by its end.
    for has_ended in [false, true] {
        let rig = rig();
        let (shown, helper, page) = own_opened(&rig, Own::that_hears_nothing(None)).await;
        let mut closed = shown.close();
        assert_eq!(helper.hear(), ToHelper::Close { pane: page.pane });
        rig.is_quiet().await;
        let early = tokio::time::timeout(Duration::ZERO, &mut closed).await;
        assert!(early.is_err(), "Chromium still has the window");
        if has_ended {
            helper.end();
        } else {
            helper.say(ToApp::Gone { pane: page.pane });
        }
        assert_eq!(closed.await, Ok(()));
        let windows: Vec<_> = rig.windows.try_iter().collect();
        assert!(windows.contains(&Window::Destroyed(Host(page.window))));
        // One that is gone has nothing to wait for.
        assert_eq!(shown.close().await, Ok(()));
    }
}

#[tokio::test]
async fn a_page_of_the_app_whose_window_goes_first_is_closed_too() {
    let rig = rig();
    let (shown, helper, page) = own_opened(&rig, Own::that_hears_nothing(None)).await;
    let closed = shown.close();
    assert_eq!(helper.hear(), ToHelper::Close { pane: page.pane });
    let gone = lock(&rig.system.gone).remove(&Host(page.window));
    gone.unwrap()();
    assert_eq!(closed.await, Ok(()));
}

#[tokio::test]
async fn what_the_last_browser_asked_for_does_not_go_to_the_next_one() {
    let rig = rig();
    let ((asked, was_asked), (go_on, held)) = (channel(), channel());
    let own = Own::that_hears_nothing(Some((asked, held)));
    let (_shown, first, page) = own_opened(&rig, own).await;
    first.say(ToApp::File {
        file: 7,
        path: "/index.html".into(),
    });
    next(&was_asked);
    first.end();
    let (_pane, second, _) = opened(&rig, setup(false, None).0).await;
    (first.said)(Said::Message(
        ToApp::Called { pane: page.pane },
        b"one".to_vec(),
    ));
    go_on.send(()).unwrap();
    let told = second.heard.recv_timeout(Duration::from_millis(300));
    assert!(told.is_err(), "{told:?}");
}

/// Keeps the way back to the page, as an answer that takes long does.
struct Keeps(Mutex<Sender<Speaker>>);

impl OwnPageClient for Keeps {
    fn file(&self, _: &str) -> Option<OwnFile> {
        None
    }
    fn called(&self, _: &str, speaker: &Speaker) {
        let _ = lock(&self.0).send(speaker.clone());
    }
    fn dragged(&self, _: Vec<PathBuf>) {}
}

#[tokio::test]
async fn an_answer_that_is_still_under_way_does_not_keep_the_browser() {
    let rig = rig();
    let (keep, kept) = channel();
    let own = OwnPage {
        client: Arc::new(Keeps(Mutex::new(keep))),
        ..Own::that_hears_nothing(None)
    };
    let (shown, helper, page) = own_opened(&rig, own).await;
    let called = ToApp::Called { pane: page.pane };
    (helper.said)(Said::Message(called, b"one".to_vec()));
    let speaker = next(&kept);
    drop((shown, rig));
    let limit = Duration::from_secs(10);
    let end = loop {
        if let Err(end) = helper.heard.recv_timeout(limit) {
            break end;
        }
    };
    assert_eq!(end, RecvTimeoutError::Disconnected);
    let word = Word {
        kind: 1,
        number: 2,
        index: 3,
    };
    speaker.say(word, true, b"late".to_vec());
}

/// How the process for the graphics ended, as the thread that watches it says it.
#[cfg(windows)]
fn graphics_end(rig: &Rig, generation: Option<u64>) {
    rig.panes.line.post(move |desk| {
        let Browser::Running {
            generation: now, ..
        } = &desk.browser
        else {
            panic!("no browser runs");
        };
        let generation = generation.unwrap_or(*now);
        let failure = ProcessFailure {
            kind: ProcessKind::Gpu,
            reason: ProcessFailureReason::Crashed,
            exit_code: Some(5),
        };
        desk.graphics_ended(generation, failure);
    });
}

#[cfg(windows)]
fn graphics_heard(heard: &Heard) -> usize {
    let is_graphics = |event: &PaneEvent| matches!(event, PaneEvent::ProcessFailed(failure) if failure.kind == ProcessKind::Gpu);
    heard.events.try_iter().filter(is_graphics).count()
}

#[cfg(windows)]
#[tokio::test]
async fn the_app_s_own_pages_hear_of_the_graphics_and_no_pane_does() {
    let rig = rig();
    // The browser of the app runs before there is a window, and its graphics can fail that early.
    rig.panes.keep_warm();
    let helper = next(&rig.helpers);
    assert!(matches!(helper.hear(), ToHelper::Start { .. }));
    graphics_end(&rig, None);
    graphics_end(&rig, None);
    let (pane, of_pane) = setup(false, None);
    let pane = rig.panes.create(&profile(), pane);
    helper.make();
    let _pane = pane.await.unwrap();
    let (own, of_own) = setup(false, None);
    let own = rig
        .panes
        .open_own(&profile(), own, Own::that_hears_nothing(None));
    helper.make();
    let _own = own.await.unwrap();
    rig.is_quiet().await;
    assert_eq!(graphics_heard(&of_own), 2, "it hears what came before it");
    graphics_end(&rig, None);
    // One of an earlier browser.
    graphics_end(&rig, Some(0));
    // This helper is no process, so nobody watches one.
    helper.say(ToApp::GraphicsStarts);
    rig.is_quiet().await;
    assert_eq!([graphics_heard(&of_own), graphics_heard(&of_pane)], [1, 0]);
}

#[tokio::test]
async fn a_title_bar_that_no_window_takes_leaves_the_page_as_it_is() {
    let rig = rig();
    let (shown, helper, page) = own_opened(&rig, Own::that_hears_nothing(None)).await;
    rig.system.refuses.store(true, Ordering::Relaxed);
    helper.say(ToApp::TitleBar {
        pane: page.pane,
        areas: Vec::new(),
        scale: 1.0,
    });
    rig.is_quiet().await;
    assert_eq!(shown.reload().await, Ok(()));
}

#[tokio::test]
async fn the_app_s_own_page_gets_files_and_answers_and_no_pane_does() {
    let rig = rig();
    let (calls, called) = channel();
    let (dragged, drags) = channel();
    let own = OwnPage {
        url: format!("{OWN_ORIGIN}index.html"),
        bridge: "a script".into(),
        background: Some([1, 2, 3]),
        client: Arc::new(Own {
            calls: Mutex::new(calls),
            dragged: Mutex::new(dragged),
            gate: None,
        }),
    };
    let shown = rig.panes.open_own(&profile(), setup(false, None).0, own);
    let helper = next(&rig.helpers);
    assert!(matches!(helper.hear(), ToHelper::Start { .. }));
    let page = helper.make();
    let _shown = shown.await.unwrap();
    let expected = NewOwnPage {
        bridge: "a script".into(),
        background: Some([1, 2, 3]),
    };
    assert_eq!(page.own, Some(expected));
    assert_eq!(
        page.url.as_deref(),
        Some("http://tauri.localhost/index.html")
    );
    let other = rig.panes.create(&profile(), setup(false, None).0);
    let pane = helper.make();
    let _other = other.await.unwrap();
    assert_eq!(pane.own, None);

    for (file, path) in [(7, "/index.html"), (8, "/none")] {
        helper.say(ToApp::File {
            file,
            path: path.into(),
        });
        let (answer, body) = next(&helper.heard);
        let head = (file == 7).then(|| FileHead {
            mime_type: "text/html".into(),
            headers: vec![("x-one".into(), "1".into())],
        });
        let bytes: &[u8] = if file == 7 { b"page" } else { b"" };
        assert_eq!(
            (answer, body.as_slice()),
            (ToHelper::File { file, head }, bytes)
        );
    }

    // What a pane says of the kind is let go.
    let of_app = Host(page.window);
    for from in [pane.pane, page.pane] {
        (helper.said)(Said::Message(ToApp::Called { pane: from }, b"one".to_vec()));
        helper.say(ToApp::Dragged {
            pane: from,
            files: vec!["/a/b.txt".into()],
        });
        helper.say(ToApp::TitleBar {
            pane: from,
            areas: vec![TitleArea {
                moves: true,
                x: 1,
                y: 2,
                width: 30,
                height: 4,
            }],
            scale: 2.0,
        });
    }
    assert_eq!(next(&called), "one");
    let word = Word {
        kind: 1,
        number: 2,
        index: 3,
    };
    let said = ToHelper::Say {
        pane: page.pane,
        word,
        is_text: true,
    };
    // Its first word also asks when it has drawn.
    assert_eq!(helper.hear(), ToHelper::DevTools { pane: page.pane });
    assert_eq!(next(&helper.heard), (said, b"heard one".to_vec()));
    assert_eq!(next(&drags), [PathBuf::from("/a/b.txt")]);
    rig.is_quiet().await;
    assert!(called.try_recv().is_err() && drags.try_recv().is_err());
    let framed: Vec<_> = rig
        .windows
        .try_iter()
        .filter(|what| matches!(what, Window::Framed(..)))
        .collect();
    let area = (true, Rect::new(1, 2, 30, 4));
    assert_eq!(framed, [Window::Framed(of_app, vec![area], 2.0)]);
}
