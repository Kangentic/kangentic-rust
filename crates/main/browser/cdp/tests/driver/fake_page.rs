//! A page made of a script: rules for its answers, and a list of the commands it was sent.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use kangentic_browser_cdp::{
    CommandError, CpuSpeedLimit, DevTools, EventListener, FocusedFrame, FrameOptions, FrameReply,
    Host, HostGapMark, Machine, Page, PageEvent, Reply, ShotFolder, Subscription, Surface,
    WindowState,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

/// How the page answers a command. The first rule that matches and has turns left wins.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReplyRule {
    /// A method, or `session:method` for one frame's.
    pub on: String,
    pub value: Option<Value>,
    pub refuse: Option<String>,
    pub never: bool,
    pub after_ms: Option<u64>,
    /// How many commands it answers. Every one when missing.
    pub times: Option<u64>,
}

/// Answers a command from what was asked, ahead of the rules. `None` leaves it to them.
pub type Script = Arc<dyn Fn(&str, &Value) -> Option<ReplyRule> + Send + Sync>;

/// One frame a side was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameCall {
    pub of_host: bool,
    pub options: FrameOptions,
    /// How many commands had gone out before it.
    pub commands_before: usize,
}

/// The parts a test sets, and what it reads back.
pub struct PageState {
    pub script: Option<Script>,
    pub zoom: f64,
    /// `Err` for a page being torn down.
    pub loading: Result<bool, CommandError>,
    pub has_host: bool,
    /// The host's window, or the page's own when it has no host.
    pub window: Option<WindowState>,
    pub host_draws: bool,
    pub page_draws: bool,
    /// Runs each time the page is asked for a frame.
    pub on_draw: Option<Arc<dyn Fn() + Send + Sync>>,
    pub frames: Vec<FrameCall>,
    pub cpu_speed_limit: CpuSpeedLimit,
    /// What the next gap mark holds, and how many were taken.
    pub gap: u64,
    pub gap_marks: u64,
    pub shot_folder: Option<ShotFolder>,
    pub destroyed: bool,
    pub refuses_attach: bool,
    pub host_has_keyboard: bool,
    commit_listeners: BTreeMap<u64, Arc<dyn Fn() + Send + Sync>>,
    commit_listeners_made: u64,
    rules: Vec<ReplyRule>,
    commands: Vec<Value>,
    listener: Option<Arc<EventListener>>,
    /// Counts the connections, so an old subscription cannot close a new one.
    connections: u64,
    connected: bool,
}

/// Stops telling one listener of new documents.
struct Committing {
    page: FakePage,
    number: u64,
}

impl Drop for Committing {
    fn drop(&mut self) {
        self.page.lock().commit_listeners.remove(&self.number);
    }
}

/// The page, its window, and the computer around them. A clone is the same one.
#[derive(Clone)]
pub struct FakePage {
    began: Instant,
    state: Arc<Mutex<PageState>>,
}

struct Connected {
    page: FakePage,
    number: u64,
}

impl Drop for Connected {
    fn drop(&mut self) {
        let mut state = self.page.lock();
        if state.connections == self.number {
            state.connected = false;
        }
    }
}

impl FakePage {
    pub fn new(rules: Vec<ReplyRule>) -> Self {
        let state = PageState {
            script: None,
            zoom: 1.0,
            loading: Ok(false),
            has_host: true,
            window: None,
            host_draws: true,
            page_draws: true,
            on_draw: None,
            frames: Vec::new(),
            cpu_speed_limit: CpuSpeedLimit::Unknown,
            gap: 0,
            gap_marks: 0,
            shot_folder: None,
            destroyed: false,
            refuses_attach: false,
            host_has_keyboard: false,
            commit_listeners: BTreeMap::new(),
            commit_listeners_made: 0,
            rules,
            commands: Vec::new(),
            listener: None,
            connections: 0,
            connected: false,
        };
        Self {
            began: Instant::now(),
            state: Arc::new(Mutex::new(state)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, PageState> {
        self.state.lock().unwrap()
    }

    /// Milliseconds since the page was made.
    pub fn at(&self) -> u64 {
        u64::try_from(self.began.elapsed().as_millis()).unwrap()
    }

    pub fn commands(&self) -> Vec<Value> {
        self.lock().commands.clone()
    }

    pub fn emit(&self, session: &str, method: &str, params: Value) {
        let listener = self.lock().listener.clone();
        if let Some(listener) = listener.filter(|_| self.lock().connected) {
            listener(PageEvent::Message {
                session: session.to_owned(),
                method: method.to_owned(),
                params,
            });
        }
    }

    /// The connection ends from the other side.
    pub fn drop_connection(&self) {
        let listener = {
            let mut state = self.lock();
            if !std::mem::take(&mut state.connected) {
                return;
            }
            state.listener.clone()
        };
        listener.unwrap()(PageEvent::Detached);
    }

    pub fn change<Answer>(&self, change: impl FnOnce(&mut PageState) -> Answer) -> Answer {
        change(&mut self.lock())
    }

    /// What every `method` was sent with, oldest first.
    pub fn sent(&self, method: &str) -> Vec<Value> {
        let state = self.lock();
        let of_method = state
            .commands
            .iter()
            .filter(|command| command["method"] == method);
        of_method.map(|command| command["params"].clone()).collect()
    }

    /// A new document takes over the page.
    pub fn commit_document(&self) {
        let listeners: Vec<_> = self.lock().commit_listeners.values().cloned().collect();
        for listener in listeners {
            listener();
        }
    }

    /// One of them, as a thread that was about to call it holds it.
    pub fn commit_listener(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        self.lock().commit_listeners.values().next().cloned()
    }

    /// The listener of the latest connection, which a late event of it still reaches.
    pub fn listener(&self) -> Option<Arc<EventListener>> {
        self.lock().listener.clone()
    }

    pub fn commit_listeners(&self) -> usize {
        self.lock().commit_listeners.len()
    }

    fn draw(&self, of_host: bool, options: FrameOptions) -> FrameReply {
        let (draws, on_draw) = {
            let mut state = self.lock();
            let commands_before = state.commands.len();
            state.frames.push(FrameCall {
                of_host,
                options,
                commands_before,
            });
            if of_host {
                (state.host_draws, None)
            } else {
                (state.page_draws, state.on_draw.clone())
            }
        };
        if !draws {
            return Box::pin(std::future::pending());
        }
        if let Some(on_draw) = on_draw {
            on_draw();
        }
        Box::pin(async {})
    }
}

impl DevTools for FakePage {
    fn send(&self, session: &str, method: &str, params: Option<Value>) -> Reply {
        let at = self.at();
        let script = {
            let state = self.lock();
            if !state.connected {
                return Box::pin(async { Err(CommandError::new("No target available")) });
            }
            state.script.clone()
        };
        let mut command = json!({ "at": at, "session": session, "method": method });
        if let Some(params) = &params {
            command["params"] = params.clone();
        }
        // The script may read or change the page, so the page is not locked while it runs.
        self.lock().commands.push(command);
        let scripted = script.and_then(|script| script(method, &params.unwrap_or_default()));
        let mut state = self.lock();
        let in_frame = format!("{session}:{method}");
        let rule = state
            .rules
            .iter_mut()
            .find(|rule| rule.times != Some(0) && (rule.on == method || rule.on == in_frame));
        let rule = match (scripted, rule) {
            (Some(scripted), _) => scripted,
            (None, Some(rule)) => {
                rule.times = rule.times.map(|times| times - 1);
                rule.clone()
            }
            (None, None) => return Box::pin(async { Ok(json!({})) }),
        };
        if rule.never {
            return Box::pin(std::future::pending());
        }
        // The page's own time runs from the command, not from the moment somebody waits for the answer.
        let ready = rule
            .after_ms
            .map(|after| sleep(Duration::from_millis(after)));
        Box::pin(async move {
            if let Some(ready) = ready {
                ready.await;
            }
            match rule.refuse {
                Some(message) => Err(CommandError::new(message)),
                None => Ok(rule.value.unwrap_or_else(|| json!({}))),
            }
        })
    }

    fn listen(&self, listener: EventListener) -> Result<Subscription, CommandError> {
        let mut state = self.lock();
        if state.refuses_attach {
            return Err(CommandError::new("Another debugger is already attached"));
        }
        state.connected = true;
        state.connections += 1;
        state.listener = Some(Arc::new(listener));
        Ok(Subscription::new(Connected {
            page: self.clone(),
            number: state.connections,
        }))
    }
}

impl Surface for FakePage {
    fn is_destroyed(&self) -> bool {
        self.lock().destroyed
    }
    fn window(&self) -> Option<WindowState> {
        let state = self.lock();
        state.window.filter(|_| !state.has_host)
    }
    fn take_frame(&self, options: FrameOptions) -> FrameReply {
        self.draw(false, options)
    }
}

/// The window around the page.
struct FakeHost(FakePage);

impl Surface for FakeHost {
    fn is_destroyed(&self) -> bool {
        false
    }
    fn window(&self) -> Option<WindowState> {
        self.0.lock().window
    }
    fn take_frame(&self, options: FrameOptions) -> FrameReply {
        self.0.draw(true, options)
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
        self.lock().loading.clone()
    }
    fn on_document_commit(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        let mut state = self.lock();
        state.commit_listeners_made += 1;
        let number = state.commit_listeners_made;
        state.commit_listeners.insert(number, Arc::from(listener));
        Subscription::new(Committing {
            page: self.clone(),
            number,
        })
    }
}

impl Machine for FakePage {
    fn now(&self) -> Timestamp {
        let start: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
        start + SignedDuration::try_from(self.began.elapsed()).unwrap()
    }
    fn cpu_speed_limit(&self) -> CpuSpeedLimit {
        self.lock().cpu_speed_limit
    }
    fn host_gap_mark(&self) -> HostGapMark {
        let mut state = self.lock();
        state.gap_marks += 1;
        HostGapMark(Arc::new(state.gap))
    }
    fn shot_folder(&self) -> Option<ShotFolder> {
        self.lock().shot_folder.clone()
    }
}
