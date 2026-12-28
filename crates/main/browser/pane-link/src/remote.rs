//! The core's end.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_browser_pane::{
    Answer, CdpEventSender, CdpEvents, Pane, PaneClient, PaneError, PaneEvent, PaneProcess,
    PaneSetup, PaneState, PaneSystem, Place, PopupOpener, PopupRequest, ProfileName, Rect, Reply,
    SavedProfile, WindowHandle, cdp_events, reply,
};
use serde_json::Value;

use crate::lock;
use crate::wire::{
    Answered, Decision, Opening, PaneAct, PaneAsk, PaneAsked, PaneNews, Question, Said,
};

/// The way to the window's program.
pub trait Line: Send + Sync {
    /// Sends it on. What was told first arrives first. `false` when there is no window's program, and the call then
    /// fails.
    fn tell(&self, asked: PaneAsked) -> bool;
}

type Waiting = Box<dyn FnOnce(Result<Answered, PaneError>) + Send>;

/// A pane that is there, or is being made.
#[derive(Clone)]
struct Listening {
    client: Arc<dyn PaneClient>,
    state: Arc<Mutex<PaneState>>,
}

struct Shared {
    line: Arc<dyn Line>,
    /// The name of the line. It changes when a window's program is gone.
    name: Mutex<String>,
    last: AtomicU64,
    waiting: Mutex<HashMap<u64, Waiting>>,
    panes: Mutex<HashMap<u64, Listening>>,
    streams: Mutex<HashMap<u64, CdpEventSender>>,
}

fn new_name() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Shared {
    fn next(&self) -> u64 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// `false` when nobody hears it.
    fn tell(&self, ask: PaneAsk) -> bool {
        // Held until it is on the line, so that nothing goes out under the name of a line that has ended.
        let name = lock(&self.name);
        self.line.tell(PaneAsked {
            line: name.clone(),
            ask,
        })
    }

    fn call(&self, ask: impl FnOnce(u64) -> PaneAsk, answered: Waiting) {
        let call = self.next();
        lock(&self.waiting).insert(call, answered);
        if !self.tell(ask(call)) {
            self.answered(call, Err(PaneError::Closed));
        }
    }

    fn answered(&self, call: u64, answer: Result<Answered, PaneError>) {
        let waiting = lock(&self.waiting).remove(&call);
        if let Some(waiting) = waiting {
            waiting(answer);
        }
    }

    /// A call whose answer says only that it is done.
    fn call_for_done(&self, ask: impl FnOnce(u64) -> PaneAsk) -> Reply<()> {
        let (to, done) = reply();
        self.call(ask, Box::new(move |answer| to.send(answer.map(drop))));
        done
    }

    /// Makes a pane, by either way there is.
    fn open(
        self: &Arc<Self>,
        setup: PaneSetup,
        ask: impl FnOnce(u64, u64, Opening) -> PaneAsk,
    ) -> Reply<Arc<dyn Pane>> {
        let opening = Opening {
            place: setup.place,
            user_agent: setup.user_agent,
            start_scripts: setup.start_scripts,
            shows_dialogs: setup.shows_dialogs,
        };
        self.take(setup.client, |call, pane| ask(call, pane, opening))
    }

    fn take(
        self: &Arc<Self>,
        client: Arc<dyn PaneClient>,
        ask: impl FnOnce(u64, u64) -> PaneAsk,
    ) -> Reply<Arc<dyn Pane>> {
        let pane = self.next();
        let state = Arc::new(Mutex::new(PaneState::default()));
        let listening = Listening {
            client,
            state: Arc::clone(&state),
        };
        // It can speak before it is there.
        lock(&self.panes).insert(pane, listening);
        let (to, made) = reply();
        let shared = Arc::clone(self);
        let answered = move |answer: Result<Answered, PaneError>| match answer {
            // Dropped when nobody waits any more, and it closes with that.
            Ok(_) => to.send(Ok(Arc::new(RemotePane {
                shared,
                pane,
                state,
            }) as Arc<dyn Pane>)),
            Err(error) => {
                lock(&shared.panes).remove(&pane);
                to.send(Err(error));
            }
        };
        self.call(|call| ask(call, pane), Box::new(answered));
        made
    }

    fn event(&self, pane: u64, event: PaneEvent) {
        let listening = {
            let mut panes = lock(&self.panes);
            if event == PaneEvent::Closed {
                panes.remove(&pane)
            } else {
                panes.get(&pane).cloned()
            }
        };
        if let Some(listening) = listening {
            lock(&listening.state).apply(&event);
            listening.client.event(event);
        }
    }

    fn decide(&self, pane: u64, what: &Question) -> Decision {
        let listening = lock(&self.panes).get(&pane).cloned();
        let Some(Listening { client, .. }) = listening else {
            return what.least();
        };
        match what {
            Question::Navigation(request) => Decision::May(client.navigation(request)),
            Question::Permission(request) => Decision::May(client.permission(request)),
            Question::Key(key) => Decision::May(client.key(key)),
            Question::Dialog(request) => Decision::Dialog(client.dialog(request)),
            Question::Download(request) => Decision::Download(client.download(request)),
        }
    }

    fn popup(
        self: &Arc<Self>,
        pane: u64,
        popup: u64,
        request: impl FnOnce(RemotePopup) -> PopupRequest,
    ) {
        // Dropped without a client, it refuses.
        let request = request(RemotePopup {
            shared: Arc::clone(self),
            popup: Some(popup),
        });
        let listening = lock(&self.panes).get(&pane).cloned();
        if let Some(listening) = listening {
            listening.client.popup(request);
        }
    }
}

/// The panes of the window's program. Every copy is the same.
#[derive(Clone)]
pub struct RemotePanes {
    shared: Arc<Shared>,
    /// The same browser with no window, for what needs none.
    here: Arc<dyn PaneSystem>,
}

impl RemotePanes {
    /// `here` is the browser of the window's program, over the same folder and with no window. It says whether there are
    /// panes on this computer and which profiles are saved, and makes no pane.
    #[must_use]
    pub fn new(line: Arc<dyn Line>, here: Arc<dyn PaneSystem>) -> Self {
        let shared = Shared {
            line,
            name: Mutex::new(new_name()),
            last: AtomicU64::new(0),
            waiting: Mutex::default(),
            panes: Mutex::default(),
            streams: Mutex::default(),
        };
        Self {
            shared: Arc::new(shared),
            here,
        }
    }

    /// The window's program is there, or there again.
    pub fn window_came(&self) {
        self.shared.tell(PaneAsk::Begin);
    }

    /// The page of one of the app's own windows, as a pane. It stays when the pane closes. A window's program that is not
    /// for developers refuses it.
    pub fn adopt(&self, window: WindowHandle, client: Arc<dyn PaneClient>) -> Reply<Arc<dyn Pane>> {
        self.shared
            .take(client, |call, pane| PaneAsk::Adopt { call, pane, window })
    }

    /// The window's program is gone, and every pane with it.
    pub fn window_gone(&self) {
        *lock(&self.shared.name) = new_name();
        let waiting = std::mem::take(&mut *lock(&self.shared.waiting));
        for answered in waiting.into_values() {
            answered(Err(PaneError::Closed));
        }
        lock(&self.shared.streams).clear();
        let panes: Vec<u64> = lock(&self.shared.panes).keys().copied().collect();
        for pane in panes {
            self.shared.event(pane, PaneEvent::Closed);
        }
    }

    /// Takes in what the panes said, and answers with the decisions. Call it with one piece of news after another,
    /// and never on a thread that waits for a pane.
    #[must_use]
    pub fn hear(&self, news: PaneNews) -> Vec<(u64, Decision)> {
        let shared = &self.shared;
        if *lock(&shared.name) != news.line {
            return Vec::new();
        }
        let mut decisions = Vec::new();
        for said in news.said {
            match said {
                Said::Answered { call, answer } => shared.answered(call, answer),
                Said::Event { pane, event } => shared.event(pane, event),
                Said::DevTools { stream, event } => {
                    let sender = lock(&shared.streams).get(&stream).cloned();
                    if let Some(sender) = sender {
                        sender.send(event.method.into(), event.session, event.params);
                    }
                }
                Said::StreamEnded { stream } => drop(lock(&shared.streams).remove(&stream)),
                Said::Popup {
                    pane,
                    popup,
                    url,
                    is_user_initiated,
                    size,
                } => shared.popup(pane, popup, |opener| {
                    PopupRequest::new(url, is_user_initiated, size, Box::new(opener))
                }),
                Said::Asks {
                    pane,
                    question,
                    what,
                } => decisions.push((question, shared.decide(pane, &what))),
            }
        }
        decisions
    }
}

impl PaneSystem for RemotePanes {
    fn is_available(&self) -> bool {
        self.here.is_available()
    }

    fn browser_version(&self) -> Option<String> {
        self.here.browser_version()
    }

    fn create(&self, profile: &ProfileName, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        let profile = profile.clone();
        self.shared
            .open(setup, |call, pane, opening| PaneAsk::Create {
                call,
                pane,
                profile,
                opening,
            })
    }

    fn saved_profiles(&self) -> Result<Vec<SavedProfile>, PaneError> {
        self.here.saved_profiles()
    }

    fn clear_profile(&self, profile: &ProfileName) -> Reply<()> {
        let profile = profile.clone();
        self.shared
            .call_for_done(|call| PaneAsk::ClearProfile { call, profile })
    }

    fn delete_profile(&self, profile: &ProfileName) -> Reply<()> {
        let profile = profile.clone();
        self.shared
            .call_for_done(|call| PaneAsk::DeleteProfile { call, profile })
    }

    fn processes(&self) -> Reply<Vec<PaneProcess>> {
        let (to, processes) = reply();
        let answered = move |answer: Result<Answered, PaneError>| {
            to.send(answer.map(|answer| match answer {
                Answered::Processes(processes) => processes,
                Answered::Done | Answered::Text(_) => Vec::new(),
            }));
        };
        self.shared
            .call(|call| PaneAsk::Processes { call }, Box::new(answered));
        processes
    }

    fn shut_down(&self) -> Reply<()> {
        self.shared.call_for_done(|call| PaneAsk::ShutDown { call })
    }
}

impl fmt::Debug for RemotePanes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemotePanes")
            .finish_non_exhaustive()
    }
}

struct RemotePopup {
    shared: Arc<Shared>,
    /// None once it is opened.
    popup: Option<u64>,
}

impl PopupOpener for RemotePopup {
    fn open(mut self: Box<Self>, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        let Some(popup) = self.popup.take() else {
            return Reply::ready(Err(PaneError::Closed));
        };
        self.shared
            .open(setup, |call, pane, opening| PaneAsk::OpenPopup {
                call,
                popup,
                pane,
                opening,
            })
    }
}

impl Drop for RemotePopup {
    fn drop(&mut self) {
        if let Some(popup) = self.popup.take() {
            self.shared.tell(PaneAsk::RefusePopup { popup });
        }
    }
}

struct RemotePane {
    shared: Arc<Shared>,
    pane: u64,
    state: Arc<Mutex<PaneState>>,
}

impl RemotePane {
    fn act(&self, act: PaneAct) -> Reply<()> {
        let pane = self.pane;
        self.shared
            .call_for_done(|call| PaneAsk::Act { call, pane, act })
    }
}

impl Drop for RemotePane {
    fn drop(&mut self) {
        self.shared.tell(PaneAsk::Forget { pane: self.pane });
    }
}

impl Pane for RemotePane {
    fn state(&self) -> PaneState {
        lock(&self.state).clone()
    }

    fn place(&self, bounds: Rect) -> Reply<()> {
        self.act(PaneAct::Place(bounds))
    }

    fn cut(&self, holes: Vec<Rect>) -> Reply<()> {
        self.act(PaneAct::Cut(holes))
    }

    fn show(&self) -> Reply<()> {
        self.act(PaneAct::Show)
    }

    fn take_input(&self, takes: bool) -> Reply<()> {
        self.act(PaneAct::TakeInput(takes))
    }

    fn number(&self) -> Option<u64> {
        Some(self.pane)
    }

    fn hide(&self) -> Reply<()> {
        self.act(PaneAct::Hide)
    }

    fn raise(&self) -> Reply<()> {
        self.act(PaneAct::Raise)
    }

    fn focus(&self) -> Reply<()> {
        self.act(PaneAct::Focus)
    }

    fn tab_into(&self, backward: bool) -> Reply<()> {
        self.act(PaneAct::TabInto { backward })
    }

    fn move_to(&self, place: Place) -> Reply<()> {
        self.act(PaneAct::MoveTo(place))
    }

    fn window_moved(&self) -> Reply<()> {
        self.act(PaneAct::WindowMoved)
    }

    fn close(&self) -> Reply<()> {
        self.act(PaneAct::Close)
    }

    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Answer {
        let (to, text) = reply();
        let act = PaneAct::Send {
            session: session.map(str::to_owned),
            method: method.to_owned(),
            params,
        };
        let answered = move |answer: Result<Answered, PaneError>| {
            to.send(answer.map(|answer| match answer {
                Answered::Text(text) => text,
                Answered::Done | Answered::Processes(_) => String::new(),
            }));
        };
        let pane = self.pane;
        self.shared
            .call(|call| PaneAsk::Act { call, pane, act }, Box::new(answered));
        Answer::from_text(text)
    }

    fn events(&self, methods: &[&str]) -> Reply<CdpEvents> {
        let stream = self.shared.next();
        let shared = Arc::downgrade(&self.shared);
        let (sender, events) = cdp_events(move || {
            // The streams of a line that has ended are forgotten already.
            if let Some(shared) = shared.upgrade()
                && lock(&shared.streams).remove(&stream).is_some()
            {
                shared.tell(PaneAsk::StopEvents { stream });
            }
        });
        lock(&self.shared.streams).insert(stream, sender);
        let act = PaneAct::Events {
            stream,
            methods: methods.iter().map(|method| (*method).to_owned()).collect(),
        };
        let (to, listening) = reply();
        let pane = self.pane;
        self.shared.call(
            |call| PaneAsk::Act { call, pane, act },
            Box::new(move |answer| to.send(answer.map(|_| events))),
        );
        listening
    }

    fn navigate(&self, url: &str) -> Reply<()> {
        self.act(PaneAct::Navigate(url.to_owned()))
    }

    fn reload(&self) -> Reply<()> {
        self.act(PaneAct::Reload)
    }

    fn stop(&self) -> Reply<()> {
        self.act(PaneAct::Stop)
    }

    fn go_back(&self) -> Reply<()> {
        self.act(PaneAct::GoBack)
    }

    fn go_forward(&self) -> Reply<()> {
        self.act(PaneAct::GoForward)
    }

    fn set_zoom(&self, factor: f64) -> Reply<()> {
        self.act(PaneAct::SetZoom(factor))
    }

    fn set_muted(&self, is_muted: bool) -> Reply<()> {
        self.act(PaneAct::SetMuted(is_muted))
    }

    fn set_user_agent(&self, user_agent: &str) -> Reply<()> {
        self.act(PaneAct::SetUserAgent(user_agent.to_owned()))
    }
}
