//! Which window started each dictation session.
//!
//! Every window has its own push-to-talk, and a session's text goes only to the window that started
//! it. One engine serves them all, so a press is refused while another window has a session.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime};

use kangentic_shared_types::{
    DictationStartOutcome, DictationStartRefusal, DictationStartRefusalRefused,
    DictationStartResult,
};

use crate::locks::lock;

/// How long a session may keep other windows out. The worker ends one after ten minutes, and a
/// finalize may take 30 seconds more, but the app never hears of that end. After this the session
/// still gets its text, and no longer blocks a press.
pub const OTHER_WINDOW_HOLD_LIMIT: Duration = Duration::from_secs(11 * 60);

/// What this needs from the dictation service.
pub trait DictationSessions: Send + Sync {
    fn is_active(&self, dictation_session_id: &str) -> bool;
    fn cancel(&self, dictation_session_id: &str);
}

/// A window. Two values are equal when they are the same window.
pub trait DictationWindow: Clone + PartialEq + Send + Sync + 'static {
    type Message;
    /// Whether the window is closed.
    fn is_gone(&self) -> bool;
    fn send(&self, message: Self::Message);
    /// Calls `left` when the window closes, crashes or loads a new page. It can do so more than once.
    ///
    /// `left` holds a clone of the window. Drop it once the window has closed, or neither is ever freed.
    fn on_left(&self, left: Box<dyn Fn() + Send + Sync>);
}

struct Owned<Window> {
    dictation_session_id: String,
    window: Window,
    started_at: SystemTime,
}

struct State<Window> {
    owned: Vec<Owned<Window>>,
    /// The windows that wait for the engine, one entry for each start.
    starting: Vec<Window>,
    watched: Vec<Window>,
}

pub struct SessionOwners<Window> {
    sessions: Arc<dyn DictationSessions>,
    now: Box<dyn Fn() -> SystemTime + Send + Sync>,
    state: Arc<Mutex<State<Window>>>,
}

impl<Window: DictationWindow> SessionOwners<Window> {
    pub fn new(sessions: Arc<dyn DictationSessions>) -> Self {
        Self::with_clock(sessions, SystemTime::now)
    }

    /// `now` is the time of day, as in the original, so the time a computer sleeps counts.
    pub fn with_clock(
        sessions: Arc<dyn DictationSessions>,
        now: impl Fn() -> SystemTime + Send + Sync + 'static,
    ) -> Self {
        Self {
            sessions,
            now: Box::new(now),
            state: Arc::new(Mutex::new(State {
                owned: Vec::new(),
                starting: Vec::new(),
                watched: Vec::new(),
            })),
        }
    }

    /// Starts a session for `window`, or refuses while another window has one.
    pub async fn start<Failure>(
        &self,
        window: &Window,
        begin: impl AsyncFnOnce() -> Result<DictationStartResult, Failure>,
    ) -> Result<DictationStartOutcome, Failure> {
        let starting = {
            let mut state = lock(&self.state);
            if self.is_held(&mut state, window) {
                return Ok(DictationStartOutcome::DictationStartRefusal(
                    DictationStartRefusal {
                        refused: DictationStartRefusalRefused::OtherWindow,
                    },
                ));
            }
            state.starting.push(window.clone());
            Starting {
                state: &self.state,
                window,
            }
        };
        self.watch(window);
        let result = begin().await?;
        // Owned before it stops counting as a start, so no other window gets in between.
        lock(&self.state).owned.push(Owned {
            dictation_session_id: result.dictation_session_id.clone(),
            window: window.clone(),
            started_at: (self.now)(),
        });
        drop(starting);
        // A window that closed while the engine started cannot stop this session. It is asked last, so
        // one that closes later finds the session among its own.
        if window.is_gone() && self.forget(&result.dictation_session_id) {
            self.sessions.cancel(&result.dictation_session_id);
        }
        Ok(DictationStartOutcome::DictationStartResult(result))
    }

    /// Sends something of a session to the window that started it.
    pub fn send_to_owner(&self, dictation_session_id: &str, message: Window::Message) {
        let owner = lock(&self.state)
            .owned
            .iter()
            .find(|owned| owned.dictation_session_id == dictation_session_id)
            .map(|owned| owned.window.clone());
        if let Some(window) = owner.filter(|window| !window.is_gone()) {
            window.send(message);
        }
    }

    /// Forgets a session that was stopped or cancelled.
    pub fn release(&self, dictation_session_id: &str) {
        self.forget(dictation_session_id);
    }

    /// Whether the session was still a window's own.
    fn forget(&self, dictation_session_id: &str) -> bool {
        let mut state = lock(&self.state);
        let before = state.owned.len();
        state
            .owned
            .retain(|owned| owned.dictation_session_id != dictation_session_id);
        state.owned.len() < before
    }

    /// Whether another window has a session, or is starting one.
    pub fn held_by_another_window(&self, window: &Window) -> bool {
        self.is_held(&mut lock(&self.state), window)
    }

    fn is_held(&self, state: &mut State<Window>, window: &Window) -> bool {
        // The service can end a session by itself, and nobody releases it then. One whose window has
        // closed stays, because it still has to be cancelled.
        state
            .owned
            .retain(|owned| self.sessions.is_active(&owned.dictation_session_id));
        let now = (self.now)();
        let is_stuck = |owned: &Owned<Window>| {
            now.duration_since(owned.started_at)
                .is_ok_and(|held| held > OTHER_WINDOW_HOLD_LIMIT)
        };
        state
            .owned
            .iter()
            .any(|owned| owned.window != *window && !owned.window.is_gone() && !is_stuck(owned))
            || state
                .starting
                .iter()
                .any(|starting| starting != window && !starting.is_gone())
    }

    /// Cancels the window's sessions when it goes away, since it cannot do so itself.
    fn watch(&self, window: &Window) {
        {
            let mut state = lock(&self.state);
            state.watched.retain(|watched| !watched.is_gone());
            if state.watched.contains(window) {
                return;
            }
            state.watched.push(window.clone());
        }
        let (state, sessions) = (Arc::downgrade(&self.state), Arc::downgrade(&self.sessions));
        let left = window.clone();
        window.on_left(Box::new(move || cancel_all(&state, &sessions, &left)));
    }
}

fn cancel_all<Window: DictationWindow>(
    state: &Weak<Mutex<State<Window>>>,
    sessions: &Weak<dyn DictationSessions>,
    window: &Window,
) {
    let (Some(state), Some(sessions)) = (state.upgrade(), sessions.upgrade()) else {
        return;
    };
    let ended: Vec<Owned<Window>> = lock(&state)
        .owned
        .extract_if(.., |owned| owned.window == *window)
        .collect();
    for owned in ended {
        sessions.cancel(&owned.dictation_session_id);
    }
}

/// Counts as a start until it is dropped.
struct Starting<'owners, Window: DictationWindow> {
    state: &'owners Mutex<State<Window>>,
    window: &'owners Window,
}

impl<Window: DictationWindow> Drop for Starting<'_, Window> {
    fn drop(&mut self) {
        let mut state = lock(self.state);
        if let Some(position) = state
            .starting
            .iter()
            .position(|window| window == self.window)
        {
            state.starting.remove(position);
        }
    }
}
