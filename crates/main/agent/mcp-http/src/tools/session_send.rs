//! `session-send.ts`: puts a message from one agent into the session of another.
//!
//! Messages to one session go in one after the other. A sender that loops is stopped by a limit per session
//! and by the length of a chain of agents that steer each other.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::clock::Clock;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_types::{ActivityState, SentSessionMessageStatus};
use serde::Serialize;
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::blocking::steps_may_block;
use crate::error::ToolError;
use crate::tools::agent_sessions::AgentSessions;
use crate::tools::answer_searches::lock;

/// How long a message that goes out now waits for its session to take keys.
pub const NOW_SEND_CLEARANCE: Duration = Duration::from_secs(30);

/// `terminalSubmit.submitContent`, with the source `mcp`, for a paste nobody watches (`automated`).
pub trait MessagePaste: Send + Sync {
    /// Pastes the text and presses Enter. `clearance` is the longest wait for the session to take keys, and
    /// without one there is no end to it. `entered` runs when Enter was pressed.
    fn submit(
        &self,
        session_id: &str,
        text: &str,
        clearance: Option<Duration>,
        entered: Box<dyn FnOnce() + Send>,
    ) -> BoxFuture<'static, Result<(), ToolError>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliverWhen {
    Now,
    /// When the turn of the agent has ended.
    Idle,
}

/// What became of one message, for the log of sent messages.
#[derive(Debug, Clone, Copy)]
pub struct SentMessage<'a> {
    pub target_session_id: &'a str,
    pub caller_session_id: Option<&'a str>,
    pub message: &'a str,
    pub status: SentSessionMessageStatus,
    pub error: Option<&'a str>,
}

/// Writes down what became of a message. One that fails is logged and changes nothing.
pub type Recorder = Arc<dyn Fn(&SentMessage<'_>) -> Result<(), ToolError> + Send + Sync>;

#[derive(Clone)]
pub struct SendRequest {
    pub target_session_id: String,
    pub message: String,
    pub caller_session_id: Option<String>,
    pub deliver_when: DeliverWhen,
    pub record: Recorder,
}

/// A message that went in, or that waits for the turn to end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// `delivered` or `queued`.
    pub status: SentSessionMessageStatus,
    pub session_id: String,
    pub target_activity: Option<ActivityState>,
    pub hop_depth: u32,
}

/// The error is what the sender reads.
pub type SendOutcome = Result<Sent, String>;

/// Where a runaway sender is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendLimits {
    pub sends_per_window: usize,
    pub window_ms: i64,
    pub hop_depth: u32,
}

impl Default for SendLimits {
    fn default() -> Self {
        Self {
            sends_per_window: 30,
            window_ms: 5 * 60 * 1000,
            hop_depth: 25,
        }
    }
}

/// How much is remembered, for a test that nothing piles up: `_stateSizesForTesting`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateSizes {
    pub queues: usize,
    pub pending: usize,
    pub hops: usize,
    pub windows: usize,
    pub refusal_notices: usize,
}

/// A message on its way, and what to undo when it does not arrive.
struct Sending {
    request: SendRequest,
    hop_depth_before: Option<u32>,
}

/// The pastes to one session that have not ended.
struct Queue {
    unfinished: usize,
    /// Ends when the last of them has.
    last: oneshot::Receiver<()>,
}

#[derive(Default)]
struct State {
    queues: HashMap<String, Queue>,
    /// When messages went to a session, or were held for a task (`task:<id>`).
    windows: HashMap<String, Vec<i64>>,
    /// How many agents steered each other up to this session's last message.
    hop_depths: HashMap<String, u32>,
    /// The messages that wait for a session's turn to end.
    waiting: HashMap<String, Vec<Sending>>,
    /// When a refusal was last written down, by session and reason.
    refusals: HashMap<(String, &'static str), i64>,
    entered_at: HashMap<String, i64>,
}

/// `createSessionSendCoordinator`. The app has one of these for as long as its server runs.
///
/// Whoever has the session manager tells it of each `activity` and `exit` event.
pub struct SessionSends {
    sessions: Arc<dyn AgentSessions>,
    paste: Arc<dyn MessagePaste>,
    clock: Arc<dyn Clock>,
    /// Where a message that waited is delivered.
    runtime: Handle,
    limits: SendLimits,
    state: Mutex<State>,
}

/// A place in the line of pastes to one session.
struct Place {
    sends: Arc<SessionSends>,
    session_id: String,
    before: Option<oneshot::Receiver<()>>,
    /// Dropped with the place, which lets the next one go.
    _ended: oneshot::Sender<()>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut state = lock(&self.sends.state);
        if let Some(queue) = state.queues.get_mut(&self.session_id) {
            queue.unfinished -= 1;
            if queue.unfinished == 0 {
                state.queues.remove(&self.session_id);
            }
        }
    }
}

/// Whether the agent is at its input box. One whose state nobody knows counts as if it were.
fn is_ready_for_prompt(state: Option<ActivityState>) -> bool {
    state != Some(ActivityState::Permission) && !is_active(state)
}

impl Sending {
    fn record(&self, status: SentSessionMessageStatus, error: Option<&str>) {
        let request = &self.request;
        let recorded = (request.record)(&SentMessage {
            target_session_id: &request.target_session_id,
            caller_session_id: request.caller_session_id.as_deref(),
            message: &request.message,
            status,
            error,
        });
        if let Err(caught) = recorded {
            tracing::error!(
                "[session-send] Failed to record sent message {status} for {}: {caught}",
                request.target_session_id
            );
        }
    }
}

impl SessionSends {
    #[must_use]
    pub fn new(
        sessions: Arc<dyn AgentSessions>,
        paste: Arc<dyn MessagePaste>,
        clock: Arc<dyn Clock>,
        runtime: Handle,
        limits: SendLimits,
    ) -> Arc<Self> {
        Arc::new(Self {
            sessions,
            paste,
            clock,
            runtime,
            limits,
            state: Mutex::default(),
        })
    }

    /// Takes the next place in the line to a session. The lock is held, so nobody sees the message in between.
    fn take_place(self: &Arc<Self>, state: &mut State, session_id: &str) -> Place {
        let (ended, last) = oneshot::channel();
        let before = match state.queues.get_mut(session_id) {
            Some(queue) => {
                queue.unfinished += 1;
                Some(std::mem::replace(&mut queue.last, last))
            }
            None => {
                let queue = Queue {
                    unfinished: 1,
                    last,
                };
                state.queues.insert(session_id.to_owned(), queue);
                None
            }
        };
        Place {
            sends: Arc::clone(self),
            session_id: session_id.to_owned(),
            before,
            _ended: ended,
        }
    }

    async fn deliver(
        self: &Arc<Self>,
        mut place: Place,
        text: &str,
        clearance: Option<Duration>,
    ) -> Result<(), ToolError> {
        if let Some(before) = place.before.take() {
            // An error only says that the one before is gone, which is what this waits for.
            drop(before.await);
        }
        let (sends, session_id) = (Arc::clone(self), place.session_id.clone());
        let entered = Box::new(move || {
            let now = sends.clock.now_ms();
            lock(&sends.state).entered_at.insert(session_id, now);
        });
        self.paste
            .submit(&place.session_id, text, clearance, entered)
            .await
    }

    /// Undoes what the send counted, and writes down why it did not arrive.
    fn failed(&self, sending: &Sending, detail: &str) {
        let target = &sending.request.target_session_id;
        let mut state = lock(&self.state);
        match sending.hop_depth_before {
            Some(depth) => state.hop_depths.insert(target.clone(), depth),
            None => state.hop_depths.remove(target),
        };
        drop(state);
        sending.record(SentSessionMessageStatus::Failed, Some(detail));
    }

    /// Writes a refusal down once for each reason in a window, so a loop cannot fill the log.
    fn refuse(&self, sending: &Sending, reason: &'static str, error: String) -> SendOutcome {
        let now = self.clock.now_ms();
        let key = (sending.request.target_session_id.clone(), reason);
        let mut state = lock(&self.state);
        let is_due = state
            .refusals
            .get(&key)
            .is_none_or(|last| now - last >= self.limits.window_ms);
        if is_due {
            state.refusals.insert(key, now);
        }
        drop(state);
        if is_due {
            sending.record(SentSessionMessageStatus::Refused, Some(&error));
        }
        Err(error)
    }

    /// Counts one more message, or answers `false` when the window is full.
    fn reserve_slot(&self, state: &mut State, key: &str) -> bool {
        let now = self.clock.now_ms();
        let window = state.windows.entry(key.to_owned()).or_default();
        window.retain(|at| *at > now - self.limits.window_ms);
        if window.len() >= self.limits.sends_per_window {
            return false;
        }
        window.push(now);
        true
    }

    /// How long the chain of agents is with this message, and the message counted for its session. Otherwise
    /// the kind of refusal, and what to tell the sender.
    fn count(
        &self,
        state: &mut State,
        request: &SendRequest,
        blocker: Option<&str>,
    ) -> Result<u32, (&'static str, String)> {
        let target = &request.target_session_id;
        let caller = request.caller_session_id.as_ref();
        let hops_before = caller.and_then(|caller| state.hop_depths.get(caller));
        let hop_depth = hops_before.unwrap_or(&0) + 1;
        let most_hops = self.limits.hop_depth;
        if hop_depth > most_hops {
            return Err((
                "hop-depth",
                format!(
                    "Refused: steer chain depth {hop_depth} exceeds the {most_hops}-hop backstop, which indicates a send loop rather than an orchestration. Break the chain before sending again."
                ),
            ));
        }
        if !self.reserve_slot(state, target) {
            let (most, minutes) = (
                self.limits.sends_per_window,
                (self.limits.window_ms + 30_000) / 60_000,
            );
            return Err((
                "rate-limit",
                format!(
                    "Rate limit: session {target} has already received {most} messages in the last {minutes} minutes. This ceiling exists to stop runaway send loops; wait for the window to roll off before sending again."
                ),
            ));
        }
        if let Some(blocker) = blocker {
            return Err((
                "target-at-prompt",
                format!(
                    "Session {target} cannot take your message right now ({blocker}): the submit path's Enter could confirm a prompt instead of sending it. Re-send with deliverWhen: \"idle\" to hold until it clears, or resolve the prompt first."
                ),
            ));
        }
        Ok(hop_depth)
    }

    /// Sends a message, and answers when it went in, or when it waits.
    ///
    /// # Errors
    /// What to tell the sender: why it is refused, or why the message did not go in.
    pub async fn send(self: &Arc<Self>, request: SendRequest) -> SendOutcome {
        let mut sending = Sending {
            request,
            hop_depth_before: None,
        };
        let target = sending.request.target_session_id.clone();
        let deliver_when = sending.request.deliver_when;
        if sending.request.caller_session_id.as_ref() == Some(&target) {
            let error = "Refused: a session cannot send a message to itself. To continue your own work, just keep going - this tool is for steering a DIFFERENT session.";
            return self.refuse(&sending, "self-send", error.to_owned());
        }
        if !self.sessions.is_writable(&target) {
            let error = format!(
                "Session {target} is not accepting input (no live PTY - it has exited, been suspended, or is still queued). Use kangentic_list_sessions to check its status. For a paused agent, kangentic_resume_task resumes it with your message in its opening message; opening the task resumes it without sending anything."
            );
            return self.refuse(&sending, "not-writable", error);
        }
        let target_activity = self.sessions.activity(&target);
        let blocker = match deliver_when {
            DeliverWhen::Now => self.sessions.automated_keys_blocker(&target),
            DeliverWhen::Idle => None,
        };
        // From the count to the place in line is one step, as in the original, so two sends that cross each see
        // the other's hop.
        let (hop_depth, place) = {
            let mut state = lock(&self.state);
            let hop_depth = match self.count(&mut state, &sending.request, blocker.as_deref()) {
                Ok(hop_depth) => hop_depth,
                Err((reason, error)) => {
                    drop(state);
                    return self.refuse(&sending, reason, error);
                }
            };
            sending.hop_depth_before = state.hop_depths.insert(target.clone(), hop_depth);
            if deliver_when == DeliverWhen::Idle && !is_ready_for_prompt(target_activity) {
                state
                    .waiting
                    .entry(target.clone())
                    .or_default()
                    .push(sending);
                drop(state);
                // The turn may have ended, or the session with it, since its state was read. The original
                // reads and queues in one step.
                self.on_activity(&target, self.sessions.activity(&target));
                return Ok(Sent {
                    status: SentSessionMessageStatus::Queued,
                    session_id: target,
                    target_activity,
                    hop_depth,
                });
            }
            (hop_depth, self.take_place(&mut state, &target))
        };
        let message = &sending.request.message;
        if let Err(error) = self.deliver(place, message, Some(NOW_SEND_CLEARANCE)).await {
            let detail = error.to_string();
            self.failed(&sending, &detail);
            return Err(format!("Delivery to session {target} failed: {detail}"));
        }
        sending.record(SentSessionMessageStatus::Delivered, None);
        Ok(Sent {
            status: SentSessionMessageStatus::Delivered,
            session_id: target,
            target_activity,
            hop_depth,
        })
    }

    /// An agent's state changed. What waited for its turn to end goes in. When the session takes nothing any
    /// more, this writes that down before it returns.
    pub fn on_activity(self: &Arc<Self>, session_id: &str, state: Option<ActivityState>) {
        if !is_ready_for_prompt(state) || !lock(&self.state).waiting.contains_key(session_id) {
            return;
        }
        let is_writable = self.sessions.is_writable(session_id);
        let waiting: Vec<(Sending, Option<Place>)> = {
            let mut state = lock(&self.state);
            let waiting = state.waiting.remove(session_id).unwrap_or_default();
            waiting
                .into_iter()
                .map(|sending| {
                    let place = is_writable.then(|| self.take_place(&mut state, session_id));
                    (sending, place)
                })
                .collect()
        };
        for (sending, place) in waiting {
            let Some(place) = place else {
                self.failed(
                    &sending,
                    "target session stopped accepting input before the deferred delivery flushed",
                );
                continue;
            };
            let sends = Arc::clone(self);
            self.runtime.spawn(steps_may_block(move || async move {
                match sends.deliver(place, &sending.request.message, None).await {
                    Ok(()) => sending.record(SentSessionMessageStatus::Queued, None),
                    Err(error) => {
                        let detail = error.to_string();
                        sends.failed(&sending, &detail);
                        let target = &sending.request.target_session_id;
                        tracing::error!(
                            "[session-send] Deferred delivery to {target} failed: {detail}"
                        );
                    }
                }
            }));
        }
    }

    /// A session ended. What waited for it does not arrive, and what was counted for it is forgotten. Writes
    /// down what did not arrive before it returns.
    pub fn on_exit(&self, session_id: &str) {
        let abandoned = lock(&self.state)
            .waiting
            .remove(session_id)
            .unwrap_or_default();
        for sending in &abandoned {
            self.failed(
                sending,
                "target session exited before the deferred delivery flushed",
            );
        }
        let mut state = lock(&self.state);
        state.hop_depths.remove(session_id);
        state.windows.remove(session_id);
        state.entered_at.remove(session_id);
        state
            .refusals
            .retain(|(refused, _), _| refused != session_id);
    }

    /// Counts one more message held for a task, or answers `false` when its window is full.
    #[must_use]
    pub fn reserve_hold_slot(&self, task_id: &str) -> bool {
        let cutoff = self.clock.now_ms() - self.limits.window_ms;
        let mut state = lock(&self.state);
        state.windows.retain(|key, sent_at| {
            !key.starts_with("task:") || sent_at.iter().any(|at| *at > cutoff)
        });
        self.reserve_slot(&mut state, &format!("task:{task_id}"))
    }

    /// How many messages are still on their way to a session, waiting ones included.
    #[must_use]
    pub fn pending_for(&self, session_id: &str) -> usize {
        let state = lock(&self.state);
        let waiting = state.waiting.get(session_id).map_or(0, Vec::len);
        let unfinished = state
            .queues
            .get(session_id)
            .map_or(0, |queue| queue.unfinished);
        waiting + unfinished
    }

    /// When the last message to a session was entered, in milliseconds since 1970.
    #[must_use]
    pub fn last_entered_at(&self, session_id: &str) -> Option<i64> {
        lock(&self.state).entered_at.get(session_id).copied()
    }

    /// The server stops. What still waits is dropped, and nothing is written down about it.
    pub fn dispose(&self) {
        *lock(&self.state) = State::default();
    }

    #[must_use]
    pub fn state_sizes(&self) -> StateSizes {
        let state = lock(&self.state);
        StateSizes {
            queues: state.queues.len(),
            pending: state.waiting.len(),
            hops: state.hop_depths.len(),
            windows: state.windows.len(),
            refusal_notices: state.refusals.len(),
        }
    }
}
