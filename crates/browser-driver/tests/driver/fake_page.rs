//! A page made of a script: rules for its answers, and a list of the commands it was sent.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use kangentic_browser_driver::{
    CommandError, CpuSpeedLimit, DevTools, EventListener, FocusedFrame, FrameOptions, FrameReply, Host,
    HostGapMark, Machine, Page, PageEvent, Reply, Subscription, Surface, WindowState,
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

#[derive(Default)]
struct PageState {
    rules: Vec<ReplyRule>,
    commands: Vec<Value>,
    listener: Option<Arc<EventListener>>,
    /// Counts the connections, so an old subscription cannot close a new one.
    connections: u64,
    connected: bool,
    destroyed: bool,
    refuses_attach: bool,
    host_has_keyboard: bool,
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
            rules,
            ..PageState::default()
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

    pub fn destroy(&self) {
        self.lock().destroyed = true;
    }

    pub fn refuse_attach(&self, refuses: bool) {
        self.lock().refuses_attach = refuses;
    }

    pub fn give_host_the_keyboard(&self, has_it: bool) {
        self.lock().host_has_keyboard = has_it;
    }
}

impl DevTools for FakePage {
    fn send(&self, session: &str, method: &str, params: Option<Value>) -> Reply {
        let at = self.at();
        let mut state = self.lock();
        if !state.connected {
            return Box::pin(async { Err(CommandError::new("No target available")) });
        }
        let mut command = json!({ "at": at, "session": session, "method": method });
        if let Some(params) = params {
            command["params"] = params;
        }
        state.commands.push(command);
        let in_frame = format!("{session}:{method}");
        let rule = state
            .rules
            .iter_mut()
            .find(|rule| rule.times != Some(0) && (rule.on == method || rule.on == in_frame));
        let Some(rule) = rule else {
            return Box::pin(async { Ok(json!({})) });
        };
        rule.times = rule.times.map(|times| times - 1);
        let rule = rule.clone();
        if rule.never {
            return Box::pin(std::future::pending());
        }
        // The page's own time runs from the command, not from the moment somebody waits for the answer.
        let ready = rule.after_ms.map(|after| sleep(Duration::from_millis(after)));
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
        None
    }
    fn take_frame(&self, _: FrameOptions) -> FrameReply {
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
        None
    }
    fn take_frame(&self, _: FrameOptions) -> FrameReply {
        Box::pin(async {})
    }
}

impl Host for FakeHost {
    fn focused_frame(&self) -> Result<Option<FocusedFrame>, CommandError> {
        Ok(Some(FocusedFrame {
            path: vec![if self.0.lock().host_has_keyboard { 1 } else { 2 }],
            host_main_frame: 1,
        }))
    }
}

impl Page for FakePage {
    fn host(&self) -> Option<Arc<dyn Host>> {
        Some(Arc::new(FakeHost(self.clone())))
    }
    fn zoom_factor(&self) -> f64 {
        1.0
    }
    fn is_loading_main_frame(&self) -> Result<bool, CommandError> {
        Ok(false)
    }
    fn on_document_commit(&self, _: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
}

impl Machine for FakePage {
    fn now(&self) -> Timestamp {
        let start: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
        start + SignedDuration::try_from(self.began.elapsed()).unwrap()
    }
    fn cpu_speed_limit(&self) -> CpuSpeedLimit {
        CpuSpeedLimit::Unknown
    }
    fn host_gap_mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }
}
