//! Tells a pane when an agent drives it, so the pane can give the user's keyboard back.
//!
//! The unit is a burst of calls, not a call. An agent's calls are tens of milliseconds apart, and an end after
//! each one would move the keyboard to and fro.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use crate::registry::guest_stores::GuestId;
use crate::sync::lock;

/// How long a burst stays open after its last call.
pub const AGENT_INPUT_BURST_QUIET: Duration = Duration::from_millis(400);

/// How long the first call of a burst waits for the pane to answer. The input goes out then anyway.
pub const AGENT_INPUT_ARM_WAIT: Duration = Duration::from_secs(2);

/// Says to a page's pane that a burst began (`true`) or ended.
pub type AgentInputSender = Arc<dyn Fn(GuestId, bool) + Send + Sync>;

/// The pane's answer. No input goes out before it ends, because a click can move the keyboard before a busy
/// window has read who has it.
pub struct ArmWait(oneshot::Receiver<()>);

impl ArmWait {
    pub async fn wait(self) {
        // An answer, and a burst that was dropped, both end it.
        let _ = tokio::time::timeout(AGENT_INPUT_ARM_WAIT, self.0).await;
    }
}

type AfterBurst = Box<dyn FnOnce() + Send>;

/// A burst the pane was told about, and not yet that it ended.
#[derive(Default)]
struct Burst {
    calls: usize,
    ending: Option<AbortHandle>,
    waiting_for_answer: Option<oneshot::Sender<()>>,
    after: Option<AfterBurst>,
}

#[derive(Default)]
struct State {
    bursts: HashMap<GuestId, Burst>,
    /// What the panes still have to hear, in order.
    news: VecDeque<(GuestId, bool)>,
    is_sending: bool,
    sender: Option<AgentInputSender>,
}

/// Sends the news outside the lock, by one thread at a time so an end never overtakes the next beginning.
fn send_news(state: &Mutex<State>) {
    let mut held = lock(state);
    if held.is_sending {
        return;
    }
    held.is_sending = true;
    while let Some((guest, is_active)) = held.news.pop_front() {
        let sender = held.sender.clone();
        drop(held);
        if let Some(send) = sender {
            send(guest, is_active);
        }
        held = lock(state);
    }
    held.is_sending = false;
}

pub struct AgentInputSignal {
    state: Arc<Mutex<State>>,
    runtime: Handle,
}

impl AgentInputSignal {
    #[must_use]
    pub fn new(runtime: Handle) -> Self {
        Self {
            state: Arc::default(),
            runtime,
        }
    }

    pub fn set_sender(&self, sender: Option<AgentInputSender>) {
        lock(&self.state).sender = sender;
    }

    /// The pane has seen that a burst began.
    pub fn note_armed(&self, guest: GuestId) {
        let waiting = lock(&self.state)
            .bursts
            .get_mut(&guest)
            .and_then(|burst| burst.waiting_for_answer.take());
        if let Some(waiting) = waiting {
            // The caller may have stopped waiting.
            let _ = waiting.send(());
        }
    }

    /// A call begins. `end` belongs to it, also when it fails. `has_pane` is false for a page in a hidden
    /// window, where nobody can answer.
    #[must_use]
    pub fn begin(&self, guest: GuestId, has_pane: bool) -> Option<ArmWait> {
        let mut state = lock(&self.state);
        if let Some(burst) = state.bursts.get_mut(&guest) {
            burst.calls += 1;
            if let Some(ending) = burst.ending.take() {
                ending.abort();
            }
            return None;
        }
        let mut burst = Burst {
            calls: 1,
            ..Burst::default()
        };
        let answer = (state.sender.is_some() && has_pane).then(|| {
            let (waiting, answer) = oneshot::channel();
            burst.waiting_for_answer = Some(waiting);
            ArmWait(answer)
        });
        state.bursts.insert(guest, burst);
        state.news.push_back((guest, true));
        drop(state);
        send_news(&self.state);
        answer
    }

    /// A call ended. One without a `begin` does nothing.
    pub fn end(&self, guest: GuestId) {
        let mut state = lock(&self.state);
        let Some(burst) = state.bursts.get_mut(&guest).filter(|burst| burst.calls > 0) else {
            return;
        };
        burst.calls -= 1;
        if burst.calls > 0 {
            return;
        }
        let shared = Arc::clone(&self.state);
        let ending = self.runtime.spawn(async move {
            tokio::time::sleep(AGENT_INPUT_BURST_QUIET).await;
            let after = {
                let mut state = lock(&shared);
                // A call that began just now came too late to stop this, and owns the burst.
                if state.bursts.get(&guest).is_none_or(|burst| burst.calls > 0) {
                    return;
                }
                let ended = state.bursts.remove(&guest);
                state.news.push_back((guest, false));
                ended.and_then(|burst| burst.after)
            };
            send_news(&shared);
            if let Some(after) = after {
                after();
            }
        });
        burst.ending = Some(ending.abort_handle());
    }

    /// Runs `after` once the page's burst is over, and the pane knows it. `false` when none is open, and then it
    /// never runs. The last one asked for takes the place of the one before.
    pub fn after_burst(&self, guest: GuestId, after: impl FnOnce() + Send + 'static) -> bool {
        let mut state = lock(&self.state);
        let Some(burst) = state.bursts.get_mut(&guest) else {
            return false;
        };
        burst.after = Some(Box::new(after));
        true
    }

    /// True for the whole burst, its quiet end included. A key that arrives then is the user's.
    #[must_use]
    pub fn is_driving(&self, guest: GuestId) -> bool {
        lock(&self.state).bursts.contains_key(&guest)
    }
}
