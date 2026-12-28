//! `MonitorPeekTracker`: sends the last lines of the sessions a window shows, while it shows them.
//!
//! Nothing listens and no timer runs while no window wants a session, because every byte an agent prints
//! would pass here.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::join_all;
use indexmap::{IndexMap, IndexSet};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval_at};

use super::{MonitorSessions, SessionSignal};
use crate::shared::in_order::lock;

/// How often the sessions that printed something are looked at.
pub const SAMPLE_INTERVAL: Duration = Duration::from_millis(500);

/// Gets the lines that changed, by session.
pub type PeeksChanged = Box<dyn Fn(IndexMap<String, Vec<String>>) + Send + Sync>;

/// The sessions a window wants. `None` for all of them.
type Wanted = Option<HashSet<String>>;

fn includes(wanted: &Wanted, session_id: &str) -> bool {
    wanted
        .as_ref()
        .is_none_or(|wanted| wanted.contains(session_id))
}

#[derive(Default)]
struct State {
    wanted_by_window: HashMap<u64, Wanted>,
    /// The sessions that printed something since the last look.
    dirty: IndexSet<String>,
    last_sent: HashMap<String, Vec<String>>,
    listener: Option<JoinHandle<()>>,
}

impl State {
    fn is_wanted(&self, session_id: &str) -> bool {
        self.wanted_by_window
            .values()
            .any(|wanted| includes(wanted, session_id))
    }

    fn wants_any(&self) -> bool {
        let mut wanted = self.wanted_by_window.values();
        wanted.any(|wanted| wanted.as_ref().is_none_or(|wanted| !wanted.is_empty()))
    }

    fn on_signal(&mut self, signal: SessionSignal) {
        match signal {
            SessionSignal::OutputSeen(session_id) => {
                if self.is_wanted(&session_id) {
                    self.dirty.insert(session_id);
                }
            }
            SessionSignal::Exited(session_id) => {
                self.dirty.shift_remove(&session_id);
                self.last_sent.remove(&session_id);
            }
        }
    }
}

struct Shared {
    sessions: Arc<dyn MonitorSessions>,
    changed: PeeksChanged,
    state: Mutex<State>,
    /// Held from the note of what is sent until it is sent, so that lines never overtake newer ones. Taken
    /// before `state`, which is free again while `changed` runs.
    sending: Mutex<()>,
}

/// `MonitorPeekTracker`. Its methods need a running Tokio runtime.
pub struct MonitorPeekTracker(Arc<Shared>);

impl MonitorPeekTracker {
    /// A tracker no window uses yet.
    #[must_use]
    pub fn new(sessions: Arc<dyn MonitorSessions>, changed: PeeksChanged) -> Self {
        Self(Arc::new(Shared {
            sessions,
            changed,
            state: Mutex::default(),
            sending: Mutex::default(),
        }))
    }

    /// Says which sessions a window shows, `None` for all. Those it did not show before are sent at once.
    pub fn subscribe(&self, window_id: u64, wanted: Wanted) {
        let previous = {
            let mut state = lock(&self.0.state);
            let previous = state.wanted_by_window.insert(window_id, wanted.clone());
            self.recompute(&mut state);
            previous
        };
        let live: Vec<String> = self
            .0
            .sessions
            .list()
            .into_iter()
            .map(|session| session.id)
            .collect();
        let is_new = |session_id: &String| {
            let was_wanted = previous
                .as_ref()
                .is_some_and(|previous| includes(previous, session_id));
            includes(&wanted, session_id) && !was_wanted
        };
        let new = live
            .iter()
            .filter(|session_id| is_new(session_id))
            .cloned()
            .collect();
        tokio::spawn(self.0.clone().seed(new, live.into_iter().collect()));
    }

    /// A window that closed.
    pub fn unsubscribe(&self, window_id: u64) {
        let mut state = lock(&self.0.state);
        state.wanted_by_window.remove(&window_id);
        self.recompute(&mut state);
    }

    /// Forgets every window.
    pub fn dispose(&self) {
        let mut state = lock(&self.0.state);
        state.wanted_by_window.clear();
        self.recompute(&mut state);
        state.last_sent.clear();
    }

    /// Listens as long as a window wants something.
    fn recompute(&self, state: &mut State) {
        if !state.wants_any() {
            if let Some(listener) = state.listener.take() {
                listener.abort();
            }
            state.dirty.clear();
            return;
        }
        if state.listener.is_none() {
            state.listener = Some(tokio::spawn(
                self.0.clone().listen(self.0.sessions.signals()),
            ));
        }
        let mut dirty = std::mem::take(&mut state.dirty);
        dirty.retain(|session_id| state.is_wanted(session_id));
        state.dirty = dirty;
    }
}

impl Drop for MonitorPeekTracker {
    fn drop(&mut self) {
        self.dispose();
    }
}

impl Shared {
    async fn listen(
        self: Arc<Self>,
        mut signals: tokio::sync::mpsc::UnboundedReceiver<SessionSignal>,
    ) {
        let mut ticks = interval_at(Instant::now() + SAMPLE_INTERVAL, SAMPLE_INTERVAL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                // What was printed before a tick counts for it.
                biased;
                signal = signals.recv() => match signal {
                    Some(signal) => lock(&self.state).on_signal(signal),
                    None => return,
                },
                _ = ticks.tick() => {
                    // On its own, so a slow screen does not hold up the next look.
                    tokio::spawn(self.clone().sample());
                }
            }
        }
    }

    /// `readPeek`, for several sessions at once. A screen that cannot be read counts as empty.
    async fn read(&self, session_ids: Vec<String>) -> Vec<(String, Vec<String>)> {
        let peeks = join_all(session_ids.iter().map(|id| self.sessions.output_peek(id))).await;
        let peeks = peeks.into_iter().map(Result::unwrap_or_default);
        session_ids
            .into_iter()
            .zip(peeks)
            .filter(|(_, lines)| !lines.is_empty())
            .collect()
    }

    async fn seed(self: Arc<Self>, new: Vec<String>, live: HashSet<String>) {
        let peeks: IndexMap<String, Vec<String>> = self.read(new).await.into_iter().collect();
        let _sending = lock(&self.sending);
        {
            let mut state = lock(&self.state);
            for (session_id, lines) in &peeks {
                state.last_sent.insert(session_id.clone(), lines.clone());
                state.dirty.shift_remove(session_id);
            }
            state
                .last_sent
                .retain(|session_id, _| live.contains(session_id));
        }
        self.send(peeks);
    }

    async fn sample(self: Arc<Self>) {
        let dirty: Vec<String> = {
            let mut state = lock(&self.state);
            let dirty = std::mem::take(&mut state.dirty);
            dirty.into_iter().filter(|id| state.is_wanted(id)).collect()
        };
        let peeks = self.read(dirty).await;
        let _sending = lock(&self.sending);
        let changed = {
            let mut state = lock(&self.state);
            let is_new = |(session_id, lines): &(String, Vec<String>)| {
                let is_new = state.last_sent.get(session_id) != Some(lines);
                if is_new {
                    state.last_sent.insert(session_id.clone(), lines.clone());
                }
                is_new
            };
            peeks.into_iter().filter(is_new).collect()
        };
        self.send(changed);
    }

    fn send(&self, peeks: IndexMap<String, Vec<String>>) {
        if !peeks.is_empty() {
            (self.changed)(peeks);
        }
    }
}
