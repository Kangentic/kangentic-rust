//! The desk: one thread of the app that owns everything about its Chromium panes and decides what happens in
//! which order.
//!
//! Three others work with it, and it waits for none of them:
//!
//! - **The window's thread** makes and moves the windows and runs the app's callbacks. It gets one piece of work
//!   after another, in the order the desk gave them.
//! - **The helper** holds Chromium. A thread of its own reads what it says and passes it on.
//! - **The callers** hold handles, which only post work here.
//!
//! So a page that hangs, or a helper that is busy, never holds up the app's screen.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use kangentic_browser_pane::{
    CdpEventSender, CdpEvents, DialogAnswer, DialogRequest, DownloadRequest, NavigationRequest,
    Pane, PaneClient, PaneError, PaneEvent, PaneSetup, PaneState, PermissionRequest, Place,
    PopupRequest, ProcessFailure, ProcessFailureReason, ProcessKind, ProfileName, Rect, ReplyTo,
    Tint, WindowThread,
};
use serde_json::{Value, json};

use super::devtools::{self, Message};
#[cfg(windows)]
use super::graphics::Graphics;
use super::pane::{ChromiumPane, Fate, HeldPopup};
use super::window::{Host, HostWindows, holes_in_pane};
use super::{as_pane_error, deleted, remove_folder};
use crate::link::{
    Answer, AskId, FileHead, FileId, NewOwnPage, NewPage, PaneId, PopupStart, Question, TitleArea,
    ToApp, ToHelper,
};
use crate::own_page::{OwnFile, OwnPage, OwnPageClient, Speaker};

/// How long a browser with no page stays.
const IDLE_LIMIT: Duration = Duration::from_millis(1000);
/// The board is there long before.
const AFTER_THE_START: Duration = Duration::from_secs(5);

pub(super) type Job = Box<dyn FnOnce(&mut Desk) + Send>;

/// Posts work to the desk. The desk ends when the last one is gone.
pub(super) struct Line(Mutex<Sender<Job>>);

impl Line {
    pub(super) fn post(&self, job: impl FnOnce(&mut Desk) + Send + 'static) {
        // A desk that ended drops the work, and whoever waits for it hears `PaneError::Closed`.
        let _ = lock(&self.0).send(Box::new(job));
    }
}

/// A helper that runs. Dropping it closes the helper's input, which ends it. On macOS the Chromium in the app stands for
/// one.
pub(crate) trait Helper: Send {
    fn send(&mut self, message: &ToHelper, body: &[u8]);
    fn process(&self) -> Option<u32>;
}

/// What a helper says, and that it ended.
pub(crate) enum Said {
    Message(ToApp, Vec<u8>),
    /// Its process has ended and let go of its files. On macOS Chromium stays: see [`Launcher::keeps_files`].
    Ended {
        exit_code: Option<i32>,
    },
}

/// Starts the helper program, or what stands for it.
pub(crate) trait Launcher: Send {
    fn start(&self, said: Box<dyn Fn(Said) + Send>) -> Result<Box<dyn Helper>, PaneError>;

    /// Whether Chromium may still hold the files of a browser that ended.
    fn keeps_files(&self) -> bool {
        false
    }
}

enum Browser {
    None,
    Running {
        generation: u64,
        helper: Box<dyn Helper>,
    },
    /// It was asked to end. Another one may only start once it has, because it holds the data folder.
    Ending {
        generation: u64,
        helper: Box<dyn Helper>,
        /// Whether it knows. It hears of it once the profiles it clears are clear.
        is_told: bool,
        then: Vec<Job>,
    },
}

/// A handler for the pane's events and questions. A popup has none until the app opens it.
enum Client {
    App(Arc<dyn PaneClient>),
    /// Until then its page is answered as the page that opened it, and its events wait.
    Held {
        opener: Arc<dyn PaneClient>,
        events: Vec<PaneEvent>,
    },
}

/// How long the last picture of a page that rested stays, when the page does not say that it has drawn.
const LONGEST_FIRST_FRAME: Duration = Duration::from_millis(500);

/// How long a page that has not drawn yet stays behind its color, when it never says that it has. One that cannot be loaded says
/// nothing, and a slow computer needs seconds for its first start.
const LONGEST_COVER: Duration = Duration::from_secs(5);

/// The number of the command that is answered once the app's own page has drawn for the first time. A pane counts its own from 1.
const FIRST_FRAME: u64 = i32::MAX as u64;

/// Answers when the page has drawn once and begins its next frame.
fn second_frame() -> Value {
    json!({
        "expression": "new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(() => drawn())))",
        "awaitPromise": true,
    })
}

struct LivePane {
    profile: ProfileName,
    client: Client,
    host: Host,
    state: Arc<Mutex<PaneState>>,
    bounds: Rect,
    /// Measured from the window's corner, so a cut stays put when the pane moves.
    holes: Vec<Rect>,
    /// Counts the changes of the two above.
    moves: u64,
    waiting: HashMap<u64, ReplyTo<String>>,
    /// What goes to the page once the command of this number is answered, before anybody hears the answer.
    afterwards: HashMap<u64, Vec<u8>>,
    subscriptions: HashMap<u64, (HashSet<Arc<str>>, CdpEventSender)>,
    downloads: Vec<PathBuf>,
    /// The number of the command that is answered once the page has drawn after a rest.
    has_drawn: Option<u64>,
    /// What covers the app's own page until it has drawn. None once the page has spoken.
    cover: Option<[u8; 3]>,
    /// Who hears that the pane is there, and whether it is shown then.
    opening: Option<(ReplyTo<Arc<dyn Pane>>, bool)>,
    /// The pane whose page opened this one, while the app has not taken it.
    held_by: Option<PaneId>,
    /// The app's end, for the app's own page.
    own: Option<Arc<dyn OwnPageClient>>,
}

struct Making {
    profile: ProfileName,
    setup: PaneSetup,
    first: First,
    to: ReplyTo<Arc<dyn Pane>>,
}

/// What a new pane shows first.
pub(super) enum First {
    Nothing,
    Link(String),
    Own(OwnPage),
}

/// A profile whose data is being cleared by the helper.
struct Clearing {
    /// Missing until the window's thread has made it.
    host: Option<Host>,
    /// The browser that clears it, or none while it waits for the next one.
    by: Option<u64>,
    held: Option<ProfileName>,
    to: ReplyTo<()>,
}

pub(super) struct Desk {
    line: Weak<Line>,
    window: Arc<dyn WindowThread>,
    windows: Arc<dyn HostWindows>,
    launcher: Box<dyn Launcher>,
    data_dir: PathBuf,
    next: u64,
    browser: Browser,
    making: HashMap<PaneId, Making>,
    panes: HashMap<PaneId, LivePane>,
    /// The windows of closed panes, until Chromium is out of them.
    leaving: HashMap<PaneId, Host>,
    /// Who waits until Chromium is out of the window of a page of the app's own.
    left: HashMap<PaneId, ReplyTo<()>>,
    clearing: HashMap<u64, Clearing>,
    /// Profiles being deleted, with what waits for the end of it.
    held: HashMap<ProfileName, Vec<Job>>,
    idle_since: Option<Instant>,
    /// The browser draws the app too, and stays as long as it.
    keeps_warm: bool,
    /// No browser ran yet, so nothing holds the folder of a profile.
    is_first: bool,
    #[cfg(windows)]
    graphics: Graphics,
    /// The ends of a process for the graphics that no page of the app's own was there to hear.
    #[cfg(windows)]
    untold: Vec<ProcessFailure>,
}

pub(super) fn start(
    window: Arc<dyn WindowThread>,
    windows: Arc<dyn HostWindows>,
    launcher: Box<dyn Launcher>,
    data_dir: PathBuf,
) -> Arc<Line> {
    let (sender, jobs) = channel();
    let line = Arc::new(Line(Mutex::new(sender)));
    let desk = Desk {
        line: Arc::downgrade(&line),
        window,
        windows,
        launcher,
        data_dir,
        next: 1,
        browser: Browser::None,
        making: HashMap::new(),
        panes: HashMap::new(),
        leaving: HashMap::new(),
        left: HashMap::new(),
        clearing: HashMap::new(),
        held: HashMap::new(),
        idle_since: None,
        keeps_warm: false,
        is_first: true,
        #[cfg(windows)]
        graphics: Graphics::default(),
        #[cfg(windows)]
        untold: Vec::new(),
    };
    thread::spawn(move || desk.run(&jobs));
    line
}

pub(super) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    // Everything behind these locks is whole after every change, so a panic elsewhere does not make it wrong.
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Answers a question with the least when nobody else does, so a page never waits for a window that is gone.
struct Asked {
    line: Weak<Line>,
    /// The browser whose page asks. The next one counts its questions from 1 again.
    generation: u64,
    ask: AskId,
    is_answered: bool,
}

impl Asked {
    fn answer(mut self, answer: Answer) {
        self.is_answered = true;
        self.post(answer);
    }

    fn post(&self, answer: Answer) {
        let (generation, ask) = (self.generation, self.ask);
        if let Some(line) = self.line.upgrade() {
            line.post(move |desk| desk.tell_browser(generation, &ToHelper::Answer { ask, answer }));
        }
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        if !self.is_answered {
            self.post(Answer::No);
        }
    }
}

impl Desk {
    fn run(mut self, jobs: &Receiver<Job>) {
        loop {
            let job = match self.idle_since {
                Some(since) => {
                    match jobs.recv_timeout(IDLE_LIMIT.saturating_sub(since.elapsed())) {
                        Ok(job) => job,
                        Err(RecvTimeoutError::Timeout) => {
                            self.idle_since = None;
                            self.end_browser(None);
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                None => match jobs.recv() {
                    Ok(job) => job,
                    Err(_) => return,
                },
            };
            job(&mut self);
            self.look_idle();
        }
    }

    /// A browser that nothing uses ends after a moment.
    fn look_idle(&mut self) {
        let is_idle = !self.keeps_warm
            && matches!(self.browser, Browser::Running { .. })
            && self.making.is_empty()
            && self.panes.is_empty()
            && self.clearing.is_empty();
        self.idle_since = match self.idle_since {
            Some(since) if is_idle => Some(since),
            _ => is_idle.then(Instant::now),
        };
    }

    pub(super) fn keep_warm(&mut self) {
        self.keeps_warm = true;
        self.with_browser(|_| true, |_, _| {});
    }

    fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Work for the window's thread, which gets it after everything it was given before.
    fn on_window(&self, work: impl FnOnce(&dyn HostWindows) + Send + 'static) {
        let windows = Arc::clone(&self.windows);
        self.window.run(Box::new(move || work(&*windows)));
    }

    /// Work for the window's thread that has a result for the desk.
    fn ask_window<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn HostWindows) -> T + Send + 'static,
        then: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let line = self.line.clone();
        self.on_window(move |windows| {
            let result = work(windows);
            if let Some(line) = line.upgrade() {
                line.post(move |desk| then(desk, result));
            }
        });
    }

    fn tell_helper(&mut self, message: &ToHelper) {
        self.tell_helper_with(message, &[]);
    }

    fn tell_helper_with(&mut self, message: &ToHelper, body: &[u8]) {
        if let Browser::Running { helper, .. } = &mut self.browser {
            helper.send(message, body);
        }
    }

    /// Tell this one browser something, also while it ends. What a page waits for holds up the end of it.
    fn tell_browser(&mut self, generation: u64, message: &ToHelper) {
        match &mut self.browser {
            Browser::Running {
                generation: this,
                helper,
            }
            | Browser::Ending {
                generation: this,
                helper,
                ..
            } if *this == generation => helper.send(message, &[]),
            _ => {}
        }
    }

    // ---- The browser ----

    /// Run `then` once a helper runs, starting it when none does. A failed start is told to `then` too. When
    /// it has to wait and nobody wants it any more by then, nothing starts.
    fn with_browser(
        &mut self,
        is_wanted: impl Fn(&Self) -> bool + Send + 'static,
        then: impl FnOnce(&mut Self, Result<(), PaneError>) + Send + 'static,
    ) {
        if !is_wanted(self) {
            return;
        }
        match &mut self.browser {
            Browser::Running { .. } => then(self, Ok(())),
            Browser::Ending { then: waiting, .. } => {
                waiting.push(Box::new(move |desk| desk.with_browser(is_wanted, then)));
            }
            Browser::None => {
                let started = self.start_browser();
                then(self, started);
            }
        }
    }

    /// The folders of profiles that were deleted while an earlier browser held them.
    fn tidy(&self) {
        // One that cannot be moved or deleted now is on the list or in the folder for the next start.
        let _ = deleted::set_aside(&self.data_dir);
        if deleted::has_aside(&self.data_dir) {
            let data_dir = self.data_dir.clone();
            thread::spawn(move || {
                // The app starts meanwhile, and needs the disk for itself.
                thread::sleep(AFTER_THE_START);
                // What stays lies in the folder still, and the next start takes it.
                let _ = deleted::remove_aside(&data_dir);
            });
        }
    }

    fn start_browser(&mut self) -> Result<(), PaneError> {
        if std::mem::take(&mut self.is_first) {
            self.tidy();
        }
        let generation = self.next_id();
        let line = self.line.clone();
        let mut helper = self.launcher.start(Box::new(move |said| {
            let Some(line) = line.upgrade() else { return };
            match said {
                Said::Message(ToApp::DevTools { pane }, body) => {
                    if let Some(message) = devtools::read(&body) {
                        line.post(move |desk| desk.devtools(generation, pane, message));
                    }
                }
                Said::Message(ToApp::Called { pane }, body) => {
                    line.post(move |desk| desk.called(generation, pane, &body));
                }
                Said::Message(message, _) => line.post(move |desk| desk.heard(generation, message)),
                Said::Ended { exit_code } => {
                    line.post(move |desk| desk.browser_ended(generation, exit_code))
                }
            }
        }))?;
        helper.send(
            &ToHelper::Start {
                data_dir: self.data_dir.clone(),
            },
            &[],
        );
        self.browser = Browser::Running { generation, helper };
        Ok(())
    }

    /// Let the browser end, and run `then` once it has. Its panes are closed already.
    fn end_browser(&mut self, then: Option<Job>) {
        match std::mem::replace(&mut self.browser, Browser::None) {
            Browser::None => {
                if let Some(then) = then {
                    then(self);
                }
            }
            Browser::Running { generation, helper } => {
                self.browser = Browser::Ending {
                    generation,
                    helper,
                    is_told: false,
                    then: then.into_iter().collect(),
                };
                self.tell_the_end();
            }
            Browser::Ending {
                generation,
                helper,
                is_told,
                then: mut waiting,
            } => {
                waiting.extend(then);
                self.browser = Browser::Ending {
                    generation,
                    helper,
                    is_told,
                    then: waiting,
                };
            }
        }
    }

    /// Tell a browser that has to end, unless it still clears a profile. The data would stay on the disk.
    fn tell_the_end(&mut self) {
        if let Browser::Ending {
            generation,
            helper,
            is_told,
            ..
        } = &mut self.browser
            && !*is_told
            && self
                .clearing
                .values()
                .all(|clearing| clearing.by != Some(*generation))
        {
            *is_told = true;
            helper.send(&ToHelper::Quit, &[]);
        }
    }

    fn is_running(&self, generation: u64) -> bool {
        matches!(&self.browser, Browser::Running { generation: running, .. } if *running == generation)
    }

    fn browser_ended(&mut self, generation: u64, exit_code: Option<i32>) {
        let is_this = match &self.browser {
            Browser::Running {
                generation: this, ..
            }
            | Browser::Ending {
                generation: this, ..
            } => *this == generation,
            Browser::None => false,
        };
        if !is_this {
            return;
        }
        // Forgotten first, so a pane asked for inside a callback below starts another.
        let ended = std::mem::replace(&mut self.browser, Browser::None);
        for host in std::mem::take(&mut self.leaving).into_values() {
            self.on_window(move |windows| windows.destroy(host));
        }
        for to in std::mem::take(&mut self.left).into_values() {
            self.answer_last(to);
        }
        // The ones that wait for the next browser go on.
        let cut_off = self.clearings(|clearing| clearing.by == Some(generation));
        for clear in cut_off {
            self.end_clearing(clear, Err(PaneError::BrowserCrashed));
        }
        match ended {
            Browser::Ending { then, .. } => {
                for work in then {
                    work(self);
                }
            }
            _ => {
                let failure = ProcessFailure {
                    kind: ProcessKind::Browser,
                    reason: ProcessFailureReason::Crashed,
                    exit_code,
                };
                let panes: Vec<PaneId> = self.panes.keys().copied().collect();
                for pane in &panes {
                    self.tell(*pane, PaneEvent::ProcessFailed(failure.clone()));
                }
                for pane in panes {
                    self.close(pane, &PaneError::BrowserCrashed);
                }
                // Chromium is gone, so nobody will say that the windows are free.
                for host in std::mem::take(&mut self.leaving).into_values() {
                    self.on_window(move |windows| windows.destroy(host));
                }
            }
        }
    }

    /// Watches the process for the graphics that starts now. Chromium starts another when it ends, and tells nobody.
    #[cfg(windows)]
    fn watch_graphics(&self, generation: u64) {
        let Browser::Running { helper, .. } = &self.browser else {
            return;
        };
        let Some(browser) = helper.process() else {
            return;
        };
        let line = self.line.clone();
        self.graphics.watch(browser, move |failure| {
            if let Some(line) = line.upgrade() {
                line.post(move |desk| desk.graphics_ended(generation, failure));
            }
        });
    }

    /// Only the app's own pages hear of it. One that ends with its browser is a part of that end.
    #[cfg(windows)]
    fn graphics_ended(&mut self, generation: u64, failure: ProcessFailure) {
        if !self.is_running(generation) {
            return;
        }
        let own = self.panes.iter().filter(|(_, live)| live.own.is_some());
        let own: Vec<PaneId> = own.map(|(pane, _)| *pane).collect();
        if own.is_empty() {
            return self.untold.push(failure);
        }
        for pane in own {
            self.tell(pane, PaneEvent::ProcessFailed(failure.clone()));
        }
    }

    // ---- Panes ----

    pub(super) fn create(
        &mut self,
        profile: ProfileName,
        setup: PaneSetup,
        first: First,
        to: ReplyTo<Arc<dyn Pane>>,
    ) {
        if let Some(waiting) = self.held.get_mut(&profile) {
            waiting.push(Box::new(move |desk| desk.create(profile, setup, first, to)));
            return;
        }
        // Before the profile is made, so no crash in between can cost what it will hold.
        if let Err(error) = deleted::keep(&self.data_dir, &profile) {
            return to.send(Err(as_pane_error(&error)));
        }
        let pane = self.next_id();
        let place = setup.place;
        self.making.insert(
            pane,
            Making {
                profile,
                setup,
                first,
                to,
            },
        );
        let gone = self.when_window_goes(pane);
        self.ask_window(
            move |windows| windows.create(Some(place.window), place.bounds, gone),
            move |desk, host| desk.host_made(pane, host),
        );
    }

    /// Windows takes a pane's window away with the window around it.
    fn when_window_goes(&self, pane: PaneId) -> Box<dyn FnOnce() + Send> {
        let line = self.line.clone();
        Box::new(move || {
            if let Some(line) = line.upgrade() {
                line.post(move |desk| {
                    desk.close(pane, &PaneError::Closed);
                    desk.leaving.remove(&pane);
                    desk.answer_left(pane);
                });
            }
        })
    }

    fn host_made(&mut self, pane: PaneId, host: Result<Host, PaneError>) {
        let Some(making) = self.making.remove(&pane) else {
            // Closed while its window was made.
            if let Ok(host) = host {
                self.on_window(move |windows| windows.destroy(host));
            }
            return;
        };
        let host = match host {
            Ok(host) => host,
            Err(error) => return making.to.send(Err(error)),
        };
        let place = making.setup.place;
        let mut cover = None;
        let (url, own, client) = match making.first {
            First::Nothing => (None, None, None),
            First::Link(url) => (Some(url), None, None),
            First::Own(page) => {
                cover = page.background;
                let own = NewOwnPage {
                    bridge: page.bridge,
                    background: page.background,
                };
                (Some(page.url), Some(own), Some(page.client))
            }
        };
        let shows_boxes = making.setup.shows_dialogs;
        let page = NewPage {
            pane,
            folder: making.profile.folder(),
            window: host.0,
            width: place.bounds.width,
            height: place.bounds.height,
            url,
            user_agent: making.setup.user_agent,
            start_scripts: making.setup.start_scripts,
            own,
        };
        let live = LivePane {
            opening: Some((making.to, place.is_shown)),
            own: client,
            cover,
            ..LivePane::new(
                making.profile,
                Client::App(making.setup.client),
                host,
                place.bounds,
            )
        };
        #[cfg(windows)]
        let is_own = live.own.is_some();
        self.panes.insert(pane, live);
        #[cfg(windows)]
        if is_own {
            for failure in std::mem::take(&mut self.untold) {
                self.tell(pane, PaneEvent::ProcessFailed(failure));
            }
        }
        self.with_browser(
            move |desk| desk.panes.contains_key(&pane),
            move |desk, started| match started {
                Ok(()) => {
                    desk.tell_helper(&ToHelper::Create(page));
                    if shows_boxes {
                        desk.tell_helper(&ToHelper::ShowBoxes { pane });
                    }
                }
                Err(error) => desk.give_up(pane, error),
            },
        );
    }

    /// A pane that could not be made.
    fn give_up(&mut self, pane: PaneId, error: PaneError) {
        if let Some(live) = self.panes.remove(&pane) {
            let host = live.host;
            self.on_window(move |windows| windows.destroy(host));
            if let Some((to, _)) = live.opening {
                to.send(Err(error));
            }
        }
    }

    fn created(&mut self, pane: PaneId) {
        let line = self.line.upgrade();
        let Some(live) = self.panes.get_mut(&pane) else {
            return;
        };
        // A popup is there before the app asked for it.
        let (Some((to, is_shown)), Some(line)) = (live.opening.take(), line) else {
            return;
        };
        let (host, state, cover) = (live.host, Arc::clone(&live.state), live.cover);
        self.on_window(move |windows| {
            let raised = windows.raise(host);
            if let Some(color) = cover {
                windows.cover(host, color);
                windows.let_picture_go(host, LONGEST_COVER);
            }
            windows.show(host, is_shown);
            let handle: Arc<dyn Pane> = Arc::new(ChromiumPane::new(pane, line, state));
            to.send(raised.map(|()| handle));
        });
    }

    /// Tell the app, after the state it can read already says so.
    fn tell(&mut self, pane: PaneId, event: PaneEvent) {
        let Some(live) = self.panes.get_mut(&pane) else {
            return;
        };
        lock(&live.state).apply(&event);
        if let PaneEvent::DownloadFinished { path, .. } = &event {
            // Two may go to one path.
            if let Some(at) = live.downloads.iter().position(|download| download == path) {
                live.downloads.remove(at);
            }
        }
        match &mut live.client {
            Client::App(client) => {
                let client = Arc::clone(client);
                self.on_window(move |_| client.event(event));
            }
            Client::Held { events, .. } => events.push(event),
        }
    }

    /// Close a pane and answer everything that waits on it with `error`. Closing it again does nothing.
    pub(super) fn close(&mut self, pane: PaneId, error: &PaneError) {
        self.making.remove(&pane);
        let Some(live) = self.panes.remove(&pane) else {
            return;
        };
        // First, so whoever hears an answer below can already read that the pane is closed.
        lock(&live.state).apply(&PaneEvent::Closed);
        for to in live.waiting.into_values() {
            to.send(Err(error.clone()));
        }
        drop(live.subscriptions);
        if let Some((to, _)) = live.opening {
            to.send(Err(error.clone()));
        }
        let host = live.host;
        self.leaving.insert(pane, host);
        let downloads = live.downloads;
        let client = match live.client {
            Client::App(client) => Some(client),
            Client::Held { .. } => None,
        };
        self.on_window(move |windows| {
            windows.show(host, false);
            let Some(client) = client else { return };
            for path in downloads {
                client.event(PaneEvent::DownloadFinished {
                    path,
                    completed: false,
                });
            }
            client.event(PaneEvent::Closed);
        });
        self.tell_helper(&ToHelper::Close { pane });
        // A popup nobody took goes with the page that asked.
        let popups: Vec<PaneId> = self
            .panes
            .iter()
            .filter(|(_, popup)| popup.held_by == Some(pane))
            .map(|(popup, _)| *popup)
            .collect();
        for popup in popups {
            self.close(popup, &PaneError::Closed);
        }
    }

    /// Close a pane for its owner. A page of the app's own fills its window, which waits until Chromium is out of it:
    /// Chromium does not notice a window that goes with the one around it, and would hold its files five seconds longer.
    pub(super) fn close_and_answer(&mut self, pane: PaneId, to: ReplyTo<()>) {
        let is_own = self.panes.get(&pane).is_some_and(|live| live.own.is_some());
        self.close(pane, &PaneError::Closed);
        if is_own && matches!(self.browser, Browser::Running { .. }) {
            self.left.insert(pane, to);
        } else {
            self.answer_last(to);
        }
    }

    fn answer_left(&mut self, pane: PaneId) {
        if let Some(to) = self.left.remove(&pane) {
            self.answer_last(to);
        }
    }

    /// All panes when no profile is named. A browser that draws the app keeps the app's own pages.
    fn close_profile(&mut self, profile: Option<&ProfileName>) {
        let keeps_own = self.keeps_warm;
        let is_closing = |of: &ProfileName, is_own: bool| {
            !(is_own && keeps_own) && profile.is_none_or(|profile| profile == of)
        };
        self.making.retain(|_, making| {
            !is_closing(&making.profile, matches!(making.first, First::Own(_)))
        });
        let closing: Vec<PaneId> = self
            .panes
            .iter()
            .filter(|(_, pane)| is_closing(&pane.profile, pane.own.is_some()))
            .map(|(pane, _)| *pane)
            .collect();
        for pane in closing {
            self.close(pane, &PaneError::Closed);
        }
    }

    /// Do something to a pane, and answer when it is there no more.
    fn with_pane<T>(
        &mut self,
        pane: PaneId,
        to: ReplyTo<T>,
        work: impl FnOnce(&mut Self, &mut LivePane, ReplyTo<T>),
    ) {
        // Taken out, so the work can use the desk too.
        let Some(mut live) = self.panes.remove(&pane) else {
            return to.send(Err(PaneError::Closed));
        };
        work(self, &mut live, to);
        self.panes.insert(pane, live);
    }

    /// Answer behind everything the window's thread was given, so the events of a call come before its answer.
    pub(super) fn answer_last(&self, to: ReplyTo<()>) {
        self.on_window(move |_| to.send(Ok(())));
    }

    /// Give the page the keyboard, once the window's thread has done what came before.
    pub(super) fn focus(&mut self, pane: PaneId, to: ReplyTo<()>) {
        self.ask_window(
            |_| (),
            move |desk, ()| desk.page(pane, &ToHelper::Focus { pane }, to),
        );
    }

    /// Send the helper a message about a pane.
    pub(super) fn page(&mut self, pane: PaneId, message: &ToHelper, to: ReplyTo<()>) {
        self.with_pane(pane, to, |desk, _, to| {
            desk.tell_helper(message);
            to.send(Ok(()));
        });
    }

    pub(super) fn place(&mut self, pane: PaneId, bounds: Rect, to: ReplyTo<()>) {
        self.with_pane(pane, to, |desk, live, to| {
            live.moves += 1;
            let before = std::mem::replace(&mut live.bounds, bounds);
            let (host, cut) = (live.host, live.cut());
            let is_cut = !live.holes.is_empty();
            desk.on_window(move |windows| {
                let placed = windows.place(host, bounds);
                let cut = if is_cut {
                    windows.cut(host, bounds, &cut)
                } else {
                    Ok(())
                };
                to.send(placed.and(cut));
            });
            if (before.width, before.height) != (bounds.width, bounds.height) {
                desk.tell_helper(&ToHelper::Size {
                    pane,
                    width: bounds.width,
                    height: bounds.height,
                });
            }
        });
    }

    pub(super) fn cut(&mut self, pane: PaneId, holes: Vec<Rect>, to: ReplyTo<()>) {
        self.with_pane(pane, to, |desk, live, to| {
            live.moves += 1;
            let before = std::mem::replace(&mut live.holes, holes);
            if before.is_empty() && live.holes.is_empty() {
                return to.send(Ok(()));
            }
            let (host, bounds, cut) = (live.host, live.bounds, live.cut());
            desk.on_window(move |windows| to.send(windows.cut(host, bounds, &cut)));
        });
    }

    pub(super) fn show(&mut self, pane: PaneId, is_shown: bool, to: ReplyTo<()>) {
        self.with_pane(pane, to, |desk, live, to| {
            let host = live.host;
            desk.on_window(move |windows| {
                windows.show(host, is_shown);
                to.send(Ok(()));
            });
        });
    }

    pub(super) fn take_input(&mut self, pane: PaneId, takes: bool, to: ReplyTo<()>) {
        self.with_pane(pane, to, |desk, live, to| {
            let host = live.host;
            desk.on_window(move |windows| to.send(windows.take_input(host, takes)));
        });
    }

    pub(super) fn tint(&mut self, pane: PaneId, tint: Tint, to: ReplyTo<()>) {
        self.with_pane(pane, to, |desk, live, to| {
            let host = live.host;
            desk.on_window(move |windows| to.send(windows.tint(host, tint)));
        });
    }

    /// Let a page rest behind its last picture, or draw again. The picture goes once the page has drawn, so that nobody sees the
    /// empty window of a page that begins to draw. `has_drawn` is the number of the command that asks for that.
    pub(super) fn rest(&mut self, pane: PaneId, rests: bool, has_drawn: u64, to: ReplyTo<()>) {
        self.with_pane(pane, to, |desk, live, to| {
            let host = live.host;
            live.has_drawn = (!rests).then_some(has_drawn);
            // Both ways go over the window's thread, so that they come to the browser in their order.
            desk.ask_window(
                move |windows| {
                    if rests {
                        windows.keep_picture(host);
                    } else {
                        windows.let_picture_go(host, LONGEST_FIRST_FRAME);
                    }
                },
                move |desk, ()| {
                    desk.tell_helper(&ToHelper::Rest { pane, rests });
                    if !rests {
                        let command =
                            devtools::command(has_drawn, None, "Runtime.evaluate", &second_frame());
                        desk.tell_helper_with(&ToHelper::DevTools { pane }, &command);
                    }
                    to.send(Ok(()));
                },
            );
        });
    }

    pub(super) fn raise(&mut self, pane: PaneId, to: ReplyTo<()>) {
        self.with_pane(pane, to, |desk, live, to| {
            let host = live.host;
            desk.on_window(move |windows| to.send(windows.raise(host)));
        });
    }

    pub(super) fn move_to(&mut self, pane: PaneId, place: Place, to: ReplyTo<()>) {
        self.with_pane(pane, to, |desk, live, to| {
            desk.settle(pane, live, place, move |moved| to.send(moved))
        });
    }

    /// Put a pane in a window, with no cut.
    fn settle(
        &mut self,
        pane: PaneId,
        live: &mut LivePane,
        place: Place,
        then: impl FnOnce(Result<(), PaneError>) + Send + 'static,
    ) {
        let before = (live.bounds, std::mem::take(&mut live.holes));
        live.bounds = place.bounds;
        live.moves += 1;
        let (host, moves, line) = (live.host, live.moves, self.line.clone());
        self.on_window(move |windows| {
            let moved = windows
                .set_parent(host, place.window)
                .and_then(|()| windows.cut(host, place.bounds, &[]))
                .and_then(|()| windows.place(host, place.bounds))
                .and_then(|()| windows.raise(host));
            if moved.is_ok() {
                windows.show(host, place.is_shown);
            } else if let Some(line) = line.upgrade() {
                line.post(move |desk| desk.stay(pane, moves, before));
            }
            then(moved);
        });
        self.tell_helper(&ToHelper::Size {
            pane,
            width: place.bounds.width,
            height: place.bounds.height,
        });
        self.tell_helper(&ToHelper::Moved { pane });
    }

    /// The window refused a move, so the pane is where it was, unless it was moved again meanwhile.
    fn stay(&mut self, pane: PaneId, moves: u64, (bounds, holes): (Rect, Vec<Rect>)) {
        let Some(live) = self.panes.get_mut(&pane).filter(|live| live.moves == moves) else {
            return;
        };
        (live.bounds, live.holes) = (bounds, holes);
        self.tell_helper(&ToHelper::Size {
            pane,
            width: bounds.width,
            height: bounds.height,
        });
    }

    pub(super) fn set_zoom(&mut self, pane: PaneId, factor: f64, to: ReplyTo<()>) {
        let Some(live) = self.panes.get(&pane) else {
            return to.send(Err(PaneError::Closed));
        };
        if !factor.is_finite() || factor <= 0.0 {
            return to.send(Err(PaneError::System {
                code: 0,
                message: format!("{factor} is no zoom"),
            }));
        }
        let is_new = lock(&live.state).zoom != factor;
        self.tell_helper(&ToHelper::Zoom { pane, factor });
        if is_new {
            self.tell(pane, PaneEvent::ZoomChanged { factor });
        }
        self.answer_last(to);
    }

    // ---- DevTools ----

    pub(super) fn send(
        &mut self,
        pane: PaneId,
        id: u64,
        command: &[u8],
        then: Option<Vec<u8>>,
        to: ReplyTo<String>,
    ) {
        let Some(live) = self.panes.get_mut(&pane) else {
            return to.send(Err(PaneError::Closed));
        };
        live.waiting.insert(id, to);
        live.afterwards.extend(then.map(|then| (id, then)));
        self.tell_helper_with(&ToHelper::DevTools { pane }, command);
    }

    pub(super) fn subscribe(
        &mut self,
        pane: PaneId,
        id: u64,
        methods: HashSet<Arc<str>>,
        sender: CdpEventSender,
        events: CdpEvents,
        to: ReplyTo<CdpEvents>,
    ) {
        self.with_pane(pane, to, |desk, live, to| {
            live.subscriptions.insert(id, (methods, sender));
            desk.tell_helper(&live.listen(pane));
            to.send(Ok(events));
        });
    }

    pub(super) fn unsubscribe(&mut self, pane: PaneId, id: u64) {
        if let Some(live) = self.panes.get_mut(&pane)
            && live.subscriptions.remove(&id).is_some()
        {
            let listen = live.listen(pane);
            self.tell_helper(&listen);
        }
    }

    fn devtools(&mut self, generation: u64, pane: PaneId, message: Message) {
        if !self.is_running(generation) {
            return;
        }
        let Some(live) = self.panes.get_mut(&pane) else {
            return;
        };
        match message {
            Message::Answer { id, answer } if live.has_drawn == Some(id) => {
                live.has_drawn = None;
                let host = live.host;
                // One that is loaded again meanwhile answers with an error, and has not drawn. The picture goes with its time then.
                if answer.is_ok() {
                    self.on_window(move |windows| windows.let_picture_go(host, Duration::ZERO));
                }
            }
            Message::Answer { id, answer } => {
                // One that comes after a crash was answered already.
                let to = live.waiting.remove(&id);
                if let Some(then) = live.afterwards.remove(&id) {
                    self.tell_helper_with(&ToHelper::DevTools { pane }, &then);
                }
                if let Some(to) = to {
                    to.send(answer);
                }
            }
            Message::Event {
                method,
                session,
                params,
            } => {
                for (methods, sender) in live.subscriptions.values() {
                    if let Some(name) = methods.get(method.as_str()) {
                        sender.send(Arc::clone(name), session.clone(), params.clone());
                    }
                }
            }
        }
    }

    // ---- The app's own page ----

    fn called(&mut self, generation: u64, pane: PaneId, body: &[u8]) {
        if !self.is_running(generation) {
            return;
        }
        let Some(live) = self.panes.get_mut(&pane) else {
            return;
        };
        let own = live.own.clone();
        // Its first word says that the page itself is there, and no longer the empty one before it.
        let is_first = live.cover.take().is_some();
        if is_first {
            live.has_drawn = Some(FIRST_FRAME);
        }
        if let (Some(own), Ok(text)) = (own, std::str::from_utf8(body)) {
            own.called(text, &self.speaker(pane));
        }
        if is_first {
            let command = devtools::command(FIRST_FRAME, None, "Runtime.evaluate", &second_frame());
            self.tell_helper_with(&ToHelper::DevTools { pane }, &command);
        }
    }

    fn speaker(&self, pane: PaneId) -> Speaker {
        let line = self.line.clone();
        Speaker(Arc::new(move |word, is_text, body| {
            if let Some(line) = line.upgrade() {
                line.post(move |desk| {
                    let say = ToHelper::Say {
                        pane,
                        word,
                        is_text,
                    };
                    desk.tell_helper_with(&say, &body);
                });
            }
        }))
    }

    /// On a thread of its own, because the file can still be on its way out of the program.
    fn give_file(&self, generation: u64, file: FileId, path: String) {
        // Every page of the app has the same files.
        let own = self.panes.values().find_map(|live| live.own.clone());
        let line = self.line.clone();
        thread::spawn(move || {
            let given = own.and_then(|own| own.file(&path));
            let Some(line) = line.upgrade() else { return };
            line.post(move |desk| {
                if !desk.is_running(generation) {
                    return;
                }
                let (head, bytes) = match given {
                    Some(OwnFile {
                        mime_type,
                        headers,
                        bytes,
                    }) => (Some(FileHead { mime_type, headers }), bytes),
                    None => (None, Vec::new()),
                };
                desk.tell_helper_with(&ToHelper::File { file, head }, &bytes);
            });
        });
    }

    /// The window moves by these areas of its page.
    fn title_bar(&self, pane: PaneId, areas: &[TitleArea], scale: f64) {
        let Some(live) = self.panes.get(&pane).filter(|live| live.own.is_some()) else {
            return;
        };
        let (host, bounds) = (live.host, live.bounds);
        let area = |area: &TitleArea| {
            let place = Rect::new(area.x, area.y, area.width, area.height);
            (area.moves, place)
        };
        let areas: Vec<_> = areas.iter().map(area).collect();
        self.on_window(move |windows| {
            if let Err(error) = windows.frame(host, bounds, &areas, scale) {
                eprintln!(
                    "kangentic-chromium-pane: the title bar does not move the window: {error}"
                );
            }
        });
    }

    // ---- What the helper says ----

    fn heard(&mut self, generation: u64, message: ToApp) {
        // One that was asked to end says this too.
        if let ToApp::Gone { pane } = message {
            if let Some(host) = self.leaving.remove(&pane) {
                self.on_window(move |windows| windows.destroy(host));
            } else {
                // Something else closed its window.
                self.close(pane, &PaneError::Closed);
                if let Some(host) = self.leaving.remove(&pane) {
                    self.on_window(move |windows| windows.destroy(host));
                }
            }
            self.answer_left(pane);
            return;
        }
        if let ToApp::Cleared { clear, error } = message {
            if self.clearing.get(&clear).and_then(|clearing| clearing.by) == Some(generation) {
                let cleared = error.map_or(Ok(()), |message| {
                    Err(PaneError::System { code: 0, message })
                });
                self.end_clearing(clear, cleared);
            }
            return;
        }
        if !self.is_running(generation) {
            // Its panes are closed, and a page that asks holds up the end until it hears something.
            if let ToApp::Ask { ask, .. } = message {
                let answer = Answer::No;
                self.tell_browser(generation, &ToHelper::Answer { ask, answer });
            }
            return;
        }
        match message {
            ToApp::Created { pane } => self.created(pane),
            ToApp::NotCreated { pane, message } => {
                self.give_up(pane, PaneError::System { code: 0, message })
            }
            ToApp::Event { pane, event } => {
                let has_crashed = matches!(&event, PaneEvent::ProcessFailed(failure)
                    if failure.kind == ProcessKind::Page && failure.reason != ProcessFailureReason::Unresponsive);
                self.tell(pane, event);
                if has_crashed && let Some(live) = self.panes.get_mut(&pane) {
                    // What should follow an answer is not said to the page that comes next.
                    live.afterwards.clear();
                    for to in std::mem::take(&mut live.waiting).into_values() {
                        to.send(Err(PaneError::PageCrashed));
                    }
                }
            }
            ToApp::Ask {
                ask,
                pane,
                question,
            } => self.asked(generation, ask, pane, question),
            ToApp::File { file, path } => self.give_file(generation, file, path),
            #[cfg(windows)]
            ToApp::GraphicsStarts => self.watch_graphics(generation),
            #[cfg(not(windows))]
            ToApp::GraphicsStarts => {}
            ToApp::TitleBar { pane, areas, scale } => self.title_bar(pane, &areas, scale),
            ToApp::Dragged { pane, files } => {
                let own = self.panes.get(&pane).and_then(|live| live.own.as_ref());
                if let Some(own) = own {
                    own.dragged(files);
                }
            }
            ToApp::Gone { .. }
            | ToApp::Called { .. }
            | ToApp::Cleared { .. }
            | ToApp::DevTools { .. } => {}
        }
    }

    fn asked(&mut self, generation: u64, ask: AskId, pane: PaneId, question: Question) {
        let asked = Asked {
            line: self.line.clone(),
            generation,
            ask,
            is_answered: false,
        };
        let Some(live) = self.panes.get(&pane) else {
            return;
        };
        let client = match &live.client {
            Client::App(client) => Arc::clone(client),
            Client::Held { opener, .. } => Arc::clone(opener),
        };
        let yes = |is_yes| if is_yes { Answer::Yes } else { Answer::No };
        match question {
            Question::Navigation {
                url,
                is_user_initiated,
                is_redirect,
            } => {
                let request = NavigationRequest {
                    url,
                    is_user_initiated,
                    is_redirect,
                };
                self.on_window(move |_| asked.answer(yes(client.navigation(&request))));
            }
            Question::Permission { url, kind } => {
                let request = PermissionRequest { url, kind };
                self.on_window(move |_| asked.answer(yes(client.permission(&request))));
            }
            Question::Key(key) => self.on_window(move |_| asked.answer(yes(client.key(&key)))),
            Question::Dialog {
                url,
                kind,
                message,
                default_text,
            } => {
                let request = DialogRequest {
                    url,
                    kind,
                    message,
                    default_text,
                };
                self.on_window(move |_| {
                    asked.answer(match client.dialog(&request) {
                        DialogAnswer::Dismiss => Answer::No,
                        DialogAnswer::Accept { text } => Answer::Text(text),
                    });
                });
            }
            Question::Download {
                url,
                file_name,
                mime_type,
                total,
            } => {
                let request = DownloadRequest {
                    url,
                    file_name,
                    mime_type,
                    total,
                };
                self.ask_window(
                    move |_| client.download(&request),
                    move |desk, path| desk.save_download(pane, path, asked),
                );
            }
            Question::Popup {
                url,
                is_user_initiated,
                size,
            } => self.popup(pane, client, url, is_user_initiated, size, asked),
            Question::Link {
                url,
                is_user_initiated,
            } => {
                drop(asked);
                let line = self.line.clone();
                self.on_window(move |_| {
                    let Some(line) = line.upgrade() else { return };
                    let held = HeldPopup::link(pane, url.clone(), line);
                    client.popup(PopupRequest::new(
                        url,
                        is_user_initiated,
                        None,
                        Box::new(held),
                    ));
                });
            }
        }
    }

    fn save_download(&mut self, pane: PaneId, path: Option<PathBuf>, asked: Asked) {
        let Some(path) = path else { return };
        // Chromium would put it in a folder of its own choice. It also takes no path that is not UTF-8.
        if !path.is_absolute() || path.to_str().is_none() {
            return self.tell(
                pane,
                PaneEvent::DownloadFinished {
                    path,
                    completed: false,
                },
            );
        }
        if let Some(live) = self.panes.get_mut(&pane) {
            live.downloads.push(path.clone());
            asked.answer(Answer::SaveTo(path));
        }
    }

    // ---- Popups ----

    /// Ask the app about a window a page's script opened. Chromium wants its answer now, so a request the app
    /// drops in its callback is refused. For one it keeps, the page opens at once in a window nobody sees.
    fn popup(
        &mut self,
        opener: PaneId,
        client: Arc<dyn PaneClient>,
        url: String,
        is_user_initiated: bool,
        size: Option<(u32, u32)>,
        asked: Asked,
    ) {
        let popup = self.next_id();
        let (line, gone) = (self.line.clone(), self.when_window_goes(popup));
        let bounds = size.map_or(Rect::new(0, 0, 800, 600), |(width, height)| {
            Rect::new(0, 0, as_length(width), as_length(height))
        });
        self.on_window(move |windows| {
            let Some(line) = line.upgrade() else { return };
            let (held, fate) = HeldPopup::new(popup, Arc::clone(&line));
            client.popup(PopupRequest::new(
                url,
                is_user_initiated,
                size,
                Box::new(held),
            ));
            // Held until the desk has the popup, because another thread of the app may open or drop it from here on,
            // and the desk would know of no such popup yet.
            let mut decided = lock(&fate);
            let fate = std::mem::replace(&mut *decided, Fate::Kept);
            if matches!(fate, Fate::Dropped) {
                return;
            }
            // `asked` answers no when there is no window for it.
            if let Ok(host) = windows.create(None, bounds, gone) {
                line.post(move |desk| match fate {
                    Fate::Opened(setup, to) => {
                        let start = PopupStart {
                            user_agent: setup.user_agent.clone(),
                            start_scripts: setup.start_scripts.clone(),
                        };
                        desk.keep_popup(popup, opener, client, (host, bounds), Some(start), asked);
                        desk.open_popup(popup, *setup, to);
                    }
                    _ => desk.keep_popup(popup, opener, client, (host, bounds), None, asked),
                });
            }
        });
    }

    fn keep_popup(
        &mut self,
        popup: PaneId,
        opener: PaneId,
        client: Arc<dyn PaneClient>,
        (host, bounds): (Host, Rect),
        start: Option<PopupStart>,
        asked: Asked,
    ) {
        let Some(profile) = self.panes.get(&opener).map(|pane| pane.profile.clone()) else {
            return self.on_window(move |windows| windows.destroy(host));
        };
        let client = Client::Held {
            opener: client,
            events: Vec::new(),
        };
        let live = LivePane {
            held_by: Some(opener),
            ..LivePane::new(profile, client, host, bounds)
        };
        self.panes.insert(popup, live);
        asked.answer(Answer::Popup {
            pane: popup,
            window: host.0,
            width: bounds.width,
            height: bounds.height,
            start,
        });
    }

    /// The app opens a link that asked for a tab of its own.
    pub(super) fn open_link(
        &mut self,
        opener: PaneId,
        url: String,
        setup: PaneSetup,
        to: ReplyTo<Arc<dyn Pane>>,
    ) {
        match self.panes.get(&opener).map(|pane| pane.profile.clone()) {
            Some(profile) => self.create(profile, setup, First::Link(url), to),
            None => to.send(Err(PaneError::Closed)),
        }
    }

    /// The app takes a popup it kept.
    pub(super) fn open_popup(
        &mut self,
        popup: PaneId,
        setup: PaneSetup,
        to: ReplyTo<Arc<dyn Pane>>,
    ) {
        let Some(line) = self.line.upgrade() else {
            return;
        };
        self.with_pane(popup, to, |desk, live, to| {
            live.held_by = None;
            let before =
                std::mem::replace(&mut live.client, Client::App(Arc::clone(&setup.client)));
            let state = Arc::clone(&live.state);
            desk.settle(popup, live, setup.place, move |settled| {
                let handle: Arc<dyn Pane> = Arc::new(ChromiumPane::new(popup, line, state));
                to.send(settled.map(|()| handle));
            });
            if let Client::Held { events, .. } = before {
                let client = setup.client;
                desk.on_window(move |_| events.into_iter().for_each(|event| client.event(event)));
            }
            if setup.shows_dialogs {
                desk.tell_helper(&ToHelper::ShowBoxes { pane: popup });
            }
            if let Some(user_agent) = setup.user_agent {
                desk.tell_helper(&ToHelper::UserAgent {
                    pane: popup,
                    user_agent,
                });
            }
        });
    }

    /// The app does not want a popup it kept.
    pub(super) fn drop_popup(&mut self, popup: PaneId) {
        if self
            .panes
            .get(&popup)
            .is_some_and(|pane| pane.held_by.is_some())
        {
            self.close(popup, &PaneError::Closed);
        }
    }

    // ---- Profiles ----

    pub(super) fn clear_profile(&mut self, profile: ProfileName, to: ReplyTo<()>) {
        if let Some(waiting) = self.held.get_mut(&profile) {
            waiting.push(Box::new(move |desk| desk.clear_profile(profile, to)));
            return;
        }
        self.clear(profile.folder(), None, to);
    }

    /// Clear a profile's folder through a page in a window nobody sees.
    fn clear(&mut self, folder: String, held: Option<ProfileName>, to: ReplyTo<()>) {
        let clear = self.next_id();
        let by = match &self.browser {
            Browser::Running { generation, .. } => Some(*generation),
            _ => None,
        };
        let clearing = Clearing {
            host: None,
            by,
            held,
            to,
        };
        self.clearing.insert(clear, clearing);
        self.ask_window(
            |windows| windows.create(None, Rect::new(0, 0, 200, 200), Box::new(|| {})),
            move |desk, host| desk.clear_in(clear, folder, host),
        );
    }

    /// The window for it is there.
    fn clear_in(&mut self, clear: u64, folder: String, host: Result<Host, PaneError>) {
        let Some(clearing) = self.clearing.get_mut(&clear) else {
            // Its browser ended while the window was made.
            if let Ok(host) = host {
                self.on_window(move |windows| windows.destroy(host));
            }
            return;
        };
        let host = match host {
            Ok(host) => host,
            Err(error) => return self.end_clearing(clear, Err(error)),
        };
        clearing.host = Some(host);
        let message = ToHelper::ClearProfile {
            clear,
            folder,
            window: host.0,
        };
        if let Some(by) = clearing.by {
            return self.tell_browser(by, &message);
        }
        self.with_browser(
            move |desk| desk.clearing.contains_key(&clear),
            move |desk, started| match (started, &desk.browser) {
                (Ok(()), Browser::Running { generation, .. }) => {
                    let by = *generation;
                    if let Some(clearing) = desk.clearing.get_mut(&clear) {
                        clearing.by = Some(by);
                    }
                    desk.tell_browser(by, &message);
                }
                (started, _) => {
                    let error = started.err().unwrap_or(PaneError::Closed);
                    desk.end_clearing(clear, Err(error));
                }
            },
        );
    }

    fn clearings(&self, is_meant: impl Fn(&Clearing) -> bool) -> Vec<u64> {
        let meant = self
            .clearing
            .iter()
            .filter(|(_, clearing)| is_meant(clearing));
        meant.map(|(clear, _)| *clear).collect()
    }

    fn end_clearing(&mut self, clear: u64, cleared: Result<(), PaneError>) {
        let Some(clearing) = self.clearing.remove(&clear) else {
            return;
        };
        if let Some(host) = clearing.host {
            self.on_window(move |windows| windows.destroy(host));
        }
        // The browser holds its folder until the app ends, and nothing is in it any more.
        let is_noted = match &clearing.held {
            Some(profile) if cleared.is_ok() && self.outlives_its_panes() => {
                deleted::note(&self.data_dir, profile).map_err(|error| as_pane_error(&error))
            }
            _ => Ok(()),
        };
        clearing.to.send(cleared.and(is_noted));
        self.release(clearing.held);
        self.tell_the_end();
    }

    fn outlives_its_panes(&self) -> bool {
        self.keeps_warm || self.launcher.keeps_files()
    }

    pub(super) fn delete_profile(&mut self, profile: ProfileName, to: ReplyTo<()>) {
        self.close_profile(Some(&profile));
        if let Some(waiting) = self.held.get_mut(&profile) {
            waiting.push(Box::new(move |desk| desk.delete_profile(profile, to)));
            return;
        }
        self.held.insert(profile.clone(), Vec::new());
        let folder = profile.folder();
        if matches!(self.browser, Browser::Running { .. }) || self.launcher.keeps_files() {
            // The browser first, and then the window for it. So a browser that is told to end meanwhile ends after this.
            return self.with_browser(
                |_| true,
                move |desk, started| match started {
                    Ok(()) => desk.clear(folder, Some(profile), to),
                    Err(error) => {
                        to.send(Err(error));
                        desk.release(Some(profile));
                    }
                },
            );
        }
        let (line, path) = (self.line.clone(), self.data_dir.join(folder));
        // Off this thread, because a profile can hold thousands of cache files.
        let remove = move |_: &mut Self| {
            thread::spawn(move || {
                to.send(remove_folder(&path));
                if let Some(line) = line.upgrade() {
                    line.post(move |desk| desk.release(Some(profile)));
                }
            });
        };
        // One that was asked to end may still hold the folder.
        self.end_browser(Some(Box::new(remove)));
    }

    /// The delete of a profile is done. What waited runs in its order, and another delete among it holds up the
    /// rest.
    fn release(&mut self, profile: Option<ProfileName>) {
        let waiting = profile.and_then(|profile| self.held.remove(&profile));
        for work in waiting.unwrap_or_default() {
            work(self);
        }
    }

    /// Every pane closes, and then the browser ends. One that draws the app goes on, and so do the app's own pages.
    pub(super) fn shut_down(&mut self, to: ReplyTo<()>) {
        self.close_profile(None);
        // What waits for a delete, or for the next browser, is not wanted any more. What this browser clears it
        // clears to the end.
        for waiting in self.held.values_mut() {
            waiting.clear();
        }
        for clear in self.clearings(|clearing| clearing.by.is_none()) {
            self.end_clearing(clear, Err(PaneError::Closed));
        }
        if self.keeps_warm {
            return self.answer_last(to);
        }
        let answer: Job = Box::new(move |_| to.send(Ok(())));
        // Where Chromium keeps its files, a delete that waited for this end starts another browser. That one ends too.
        self.end_browser(Some(Box::new(move |desk| desk.end_browser(Some(answer)))));
    }

    /// The helper's own process, while it runs or ends.
    pub(super) fn process(&self) -> Option<u32> {
        match &self.browser {
            Browser::Running { helper, .. } | Browser::Ending { helper, .. } => helper.process(),
            Browser::None => None,
        }
    }
}

impl LivePane {
    fn new(profile: ProfileName, client: Client, host: Host, bounds: Rect) -> Self {
        Self {
            profile,
            client,
            host,
            state: Arc::default(),
            bounds,
            holes: Vec::new(),
            moves: 0,
            waiting: HashMap::new(),
            afterwards: HashMap::new(),
            subscriptions: HashMap::new(),
            downloads: Vec::new(),
            has_drawn: None,
            cover: None,
            opening: None,
            held_by: None,
            own: None,
        }
    }

    fn cut(&self) -> Vec<Rect> {
        holes_in_pane(self.bounds, &self.holes)
    }

    fn listen(&self, pane: PaneId) -> ToHelper {
        let methods: HashSet<&Arc<str>> = self
            .subscriptions
            .values()
            .flat_map(|(methods, _)| methods)
            .collect();
        ToHelper::Listen {
            pane,
            methods: methods
                .into_iter()
                .map(|method| method.to_string())
                .collect(),
        }
    }
}

fn as_length(size: u32) -> i32 {
    i32::try_from(size).unwrap_or(i32::MAX)
}

/// A line whose desk is gone.
#[cfg(test)]
pub(super) fn ended_line() -> Arc<Line> {
    Arc::new(Line(Mutex::new(channel().0)))
}

#[cfg(test)]
mod tests;
