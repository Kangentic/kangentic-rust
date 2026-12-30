//! What the link and the helper need around their state machines: a connection that is read and ticked, results
//! handed out in order, and errors reported once.

use std::collections::{HashSet, VecDeque};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use jiff::Timestamp;
use kangentic_shared_domain::js::to_iso_string;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, MissedTickBehavior, interval_at};

use crate::error::RemoteError;
use crate::protocol::frame_codec::FrameError;
use crate::protocol::message_parts::MessagePartError;
use crate::protocol::messages::{JsonObject, PtyEvent};
use crate::protocol::resume_endpoint::{ConnectionId, LinkStream, ResumeEndpoint};
use crate::{Later, Millis, lock};

/// What arrives on a connection, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Data(Bytes),
    /// The peer will send no more.
    Ended,
    Closed,
    /// The stream broke, with its error's text.
    Failed(String),
}

/// An open byte stream to the other side. A channel that closes counts as [`StreamEvent::Closed`].
pub struct Connection {
    pub output: Box<dyn LinkStream>,
    pub input: mpsc::Receiver<StreamEvent>,
}

/// Opens a connection to the host.
pub type Connect = Arc<dyn Fn() -> Later<Result<Connection, RemoteError>> + Send + Sync>;

/// Gives the time now.
pub type Clock = Arc<dyn Fn() -> Millis + Send + Sync>;

/// This computer's clock.
#[must_use]
pub fn system_clock() -> Clock {
    Arc::new(|| {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Millis::try_from(since.as_millis()).unwrap_or(Millis::MAX)
    })
}

/// `new Date().toISOString()`
pub(crate) fn iso_time(clock: &Clock) -> String {
    let now = i64::try_from(clock()).unwrap_or(i64::MAX);
    to_iso_string(Timestamp::from_millisecond(now).unwrap_or(Timestamp::MAX))
}

/// Who takes what a connection brings. Both give false once the connection is no longer in use.
pub(crate) trait ConnectionOwner: Send + Sync + 'static {
    fn stream_event(self: &Arc<Self>, id: ConnectionId, event: StreamEvent) -> bool;
    fn tick(self: &Arc<Self>, id: ConnectionId) -> bool;
}

/// Read a connection and tick it, until its owner is done with it.
pub(crate) fn drive(
    runtime: &Handle,
    owner: Arc<impl ConnectionOwner>,
    id: ConnectionId,
    mut input: mpsc::Receiver<StreamEvent>,
    every: Duration,
) {
    runtime.spawn(async move {
        let mut ticks = interval_at(Instant::now() + every, every);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let in_use = tokio::select! {
                event = input.recv() => owner.stream_event(id, event.unwrap_or(StreamEvent::Closed)),
                _ = ticks.tick() => owner.tick(id),
            };
            if !in_use {
                return;
            }
        }
    });
}

/// Hand the endpoint what arrived.
pub(crate) fn feed(endpoint: &mut ResumeEndpoint, id: ConnectionId, event: StreamEvent) {
    match event {
        StreamEvent::Data(chunk) => endpoint.receive(id, &chunk),
        StreamEvent::Ended => endpoint.stream_ended(id),
        StreamEvent::Closed => endpoint.stream_closed(id),
        StreamEvent::Failed(message) => endpoint.stream_failed(id, &message),
    }
}

/// Results on their way out of a state machine, handed out in order and with no lock held.
///
/// Whoever adds one hands them out. When someone else is at it, that one takes these too. So a receiver may
/// call straight back in, and what that brings follows what it is handling.
pub(crate) struct Outbox<T>(Mutex<Waiting<T>>);

struct Waiting<T> {
    items: VecDeque<T>,
    being_handed_out: bool,
}

impl<T> Default for Outbox<T> {
    fn default() -> Self {
        Self(Mutex::new(Waiting {
            items: VecDeque::new(),
            being_handed_out: false,
        }))
    }
}

impl<T> Outbox<T> {
    /// Add results, with the state machine's lock still held so two threads cannot swap theirs.
    pub(crate) fn add(&self, items: impl IntoIterator<Item = T>) {
        lock(&self.0).items.extend(items);
    }

    /// Hand out what waits. Call it with no lock held.
    pub(crate) fn hand_out(&self, mut give: impl FnMut(T)) {
        if std::mem::replace(&mut lock(&self.0).being_handed_out, true) {
            return;
        }
        let _turn = Turn(self);
        while let Some(item) = self.next() {
            give(item);
        }
    }

    /// The next result, or the end of this turn, decided under one lock so none is left behind.
    fn next(&self) -> Option<T> {
        let mut waiting = lock(&self.0);
        let item = waiting.items.pop_front();
        waiting.being_handed_out = item.is_some();
        item
    }
}

/// Ends a turn that a panicking receiver cut short.
struct Turn<'a, T>(&'a Outbox<T>);

impl<T> Drop for Turn<'_, T> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            lock(&self.0.0).being_handed_out = false;
        }
    }
}

/// An answer on its way. The work goes on when this is dropped.
#[must_use = "an answer has to be awaited to be seen"]
pub struct Awaited<T>(oneshot::Receiver<Result<T, RemoteError>>);

pub(crate) type Answering<T> = oneshot::Sender<Result<T, RemoteError>>;

impl<T> Awaited<T> {
    pub(crate) fn new() -> (Answering<T>, Self) {
        let (sender, receiver) = oneshot::channel();
        (sender, Self(receiver))
    }

    pub(crate) fn ready(answer: Result<T, RemoteError>) -> Self {
        let (sender, waiting) = Self::new();
        // Its receiver is right here.
        let _ = sender.send(answer);
        waiting
    }
}

impl<T> Future for Awaited<T> {
    type Output = Result<T, RemoteError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let answer = std::task::ready!(Pin::new(&mut self.0).poll(context));
        // Whoever owed the answer is gone, which only the end of the runtime does.
        Poll::Ready(answer.unwrap_or_else(|_| Err(RemoteError::new("the link is gone"))))
    }
}

/// Run work to its end whether or not its caller waits for it.
pub(crate) fn run_to_end<T: Send + 'static>(
    runtime: &Handle,
    work: impl Future<Output = Result<T, RemoteError>> + Send + 'static,
) -> Awaited<T> {
    let (caller, answer) = Awaited::new();
    runtime.spawn(async move {
        // A caller that stopped waiting needs no answer.
        let _ = caller.send(work.await);
    });
    answer
}

/// Which errors were already sent to the main process, which reports them. Each code goes once.
#[derive(Default)]
pub(crate) struct HandledErrors(HashSet<&'static str>);

impl HandledErrors {
    /// The `handledError` event for this error, unless its code was sent before.
    pub(crate) fn event(&mut self, code: &'static str, error: &RemoteError) -> Option<PtyEvent> {
        self.0.insert(code).then(|| {
            event(json!({ "type": "handledError", "code": code, "error": error.to_wire() }))
        })
    }
}

impl From<&FrameError> for RemoteError {
    fn from(error: &FrameError) -> Self {
        Self::named(FrameError::NAME, &error.message).with_code(error.code.as_str())
    }
}

impl From<&MessagePartError> for RemoteError {
    fn from(error: &MessagePartError) -> Self {
        Self::named(MessagePartError::NAME, error.to_string())
    }
}

/// An event written with `json!`.
pub(crate) fn event(value: Value) -> PtyEvent {
    match value {
        Value::Object(members) => PtyEvent(members),
        _ => PtyEvent(JsonObject::new()),
    }
}

#[cfg(test)]
mod part_errors {
    use super::*;

    /// The name is what tells a broken stream of parts from another failure.
    #[test]
    fn a_part_that_breaks_the_protocol_keeps_its_name() {
        let error = RemoteError::from(&MessagePartError::NoLengthPrefix);
        assert_eq!(error.name, "MessagePartError");
        assert_eq!(
            error.message,
            "a message in parts is shorter than its length prefix"
        );
    }
}

#[cfg(test)]
mod outbox {
    use super::*;

    /// A receiver that panics must not leave every later result waiting for a turn that never ends.
    #[test]
    fn results_still_go_out_after_a_receiver_panicked() {
        let outbox = Outbox::default();
        outbox.add([1]);
        let cut_short = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            outbox.hand_out(|_| std::panic::resume_unwind(Box::new("the receiver broke")));
        }));
        assert!(cut_short.is_err());
        outbox.add([2]);
        let mut given = Vec::new();
        outbox.hand_out(|item| given.push(item));
        assert_eq!(given, [2]);
    }
}
