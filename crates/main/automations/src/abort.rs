//! `AbortController` and `AbortSignal`: how work is told to stop, and why. Work that is told goes on until it
//! looks, as in the original.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll};

use tokio_util::sync::CancellationToken;

/// `signal.reason`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AbortReason {
    /// `abort()` with no reason, which gives a `DOMException` named `AbortError`.
    Unspecified,
    /// `abort('a text')`
    Text(Cow<'static, str>),
}

type Listener = Box<dyn FnOnce()>;

#[derive(Default)]
struct Shared {
    reason: RefCell<Option<AbortReason>>,
    next_listener: Cell<u64>,
    listeners: RefCell<BTreeMap<u64, Listener>>,
    /// For a signal made from others: what it hears them by.
    sources: RefCell<Vec<AbortListener>>,
}

impl Shared {
    fn abort(&self, reason: AbortReason) {
        if self.reason.borrow().is_some() {
            return;
        }
        *self.reason.borrow_mut() = Some(reason);
        // One by one, because a listener may take another one away.
        loop {
            let Some((_, listener)) = self.listeners.borrow_mut().pop_first() else {
                return;
            };
            listener();
        }
    }
}

/// Tells the work that has its [`signal`](Self::signal) to stop.
#[derive(Clone, Default)]
pub struct AbortController {
    signal: AbortSignal,
}

impl AbortController {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn signal(&self) -> &AbortSignal {
        &self.signal
    }

    /// `abort()`. Only the first one counts.
    pub fn abort(&self) {
        self.signal.0.abort(AbortReason::Unspecified);
    }

    /// `abort(reason)`
    pub fn abort_with(&self, reason: impl Into<Cow<'static, str>>) {
        self.signal.0.abort(AbortReason::Text(reason.into()));
    }

    /// Whether both are the same controller.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.signal.0, &other.signal.0)
    }
}

impl fmt::Debug for AbortController {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("AbortController")
            .field(&self.signal)
            .finish()
    }
}

/// What the work looks at.
#[derive(Clone, Default)]
pub struct AbortSignal(Rc<Shared>);

impl AbortSignal {
    /// `AbortSignal.any(signals)`: stopped by the first of them, for its reason.
    #[must_use]
    pub fn any(signals: &[&Self]) -> Self {
        let combined = Self::default();
        if let Some(reason) = signals.iter().find_map(|signal| signal.reason()) {
            combined.0.abort(reason);
            return combined;
        }
        let listeners = signals.iter().map(|signal| {
            let (from, to) = (Rc::downgrade(&signal.0), Rc::downgrade(&combined.0));
            signal.on_abort(move || {
                let reason = from.upgrade().and_then(|from| from.reason.borrow().clone());
                if let (Some(reason), Some(to)) = (reason, to.upgrade()) {
                    to.abort(reason);
                }
            })
        });
        let listeners = listeners.collect();
        *combined.0.sources.borrow_mut() = listeners;
        combined
    }

    #[must_use]
    pub fn is_aborted(&self) -> bool {
        self.0.reason.borrow().is_some()
    }

    #[must_use]
    pub fn reason(&self) -> Option<AbortReason> {
        self.0.reason.borrow().clone()
    }

    /// `addEventListener('abort', listener, { once: true })`. Dropping the answer takes the listener away. It
    /// never runs when the signal was aborted before.
    #[must_use = "the listener goes away with it"]
    pub fn on_abort(&self, listener: impl FnOnce() + 'static) -> AbortListener {
        let id = self.0.next_listener.get();
        self.0.next_listener.set(id + 1);
        self.0.listeners.borrow_mut().insert(id, Box::new(listener));
        AbortListener {
            signal: Rc::downgrade(&self.0),
            id,
        }
    }

    /// Ready once the signal is aborted, and at once when it was before.
    #[must_use]
    pub const fn aborted(&self) -> Aborted<'_> {
        Aborted {
            signal: self,
            listener: None,
        }
    }
}

impl fmt::Debug for AbortSignal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("AbortSignal")
            .field(&self.0.reason)
            .finish()
    }
}

/// A listener that waits. See [`AbortSignal::on_abort`].
pub struct AbortListener {
    signal: Weak<Shared>,
    id: u64,
}

impl Drop for AbortListener {
    fn drop(&mut self) {
        if let Some(signal) = self.signal.upgrade() {
            let removed = signal.listeners.borrow_mut().remove(&self.id);
            drop(removed);
        }
    }
}

impl fmt::Debug for AbortListener {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AbortListener")
            .finish_non_exhaustive()
    }
}

/// See [`AbortSignal::aborted`].
#[derive(Debug)]
pub struct Aborted<'signal> {
    signal: &'signal AbortSignal,
    listener: Option<AbortListener>,
}

impl Future for Aborted<'_> {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        if self.signal.is_aborted() {
            return Poll::Ready(());
        }
        let waker = context.waker().clone();
        self.listener = Some(self.signal.on_abort(move || waker.wake()));
        Poll::Pending
    }
}

/// A signal as a token, for as long as this value is there.
pub(crate) struct TokenOf {
    pub(crate) token: CancellationToken,
    _listener: AbortListener,
}

impl From<&AbortSignal> for TokenOf {
    fn from(signal: &AbortSignal) -> Self {
        let token = CancellationToken::new();
        if signal.is_aborted() {
            token.cancel();
        }
        let stopped = token.clone();
        Self {
            token,
            _listener: signal.on_abort(move || stopped.cancel()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_that_starts_after_its_signal_was_aborted_is_stopped_from_the_start() {
        let controller = AbortController::new();
        let waiting = TokenOf::from(controller.signal());
        assert!(!waiting.token.is_cancelled());
        controller.abort();
        assert!(waiting.token.is_cancelled());
        assert!(TokenOf::from(controller.signal()).token.is_cancelled());
    }

    #[test]
    fn a_signal_keeps_its_first_reason_and_tells_each_listener_once() {
        let controller = AbortController::new();
        let heard: Rc<RefCell<Vec<u8>>> = Rc::default();
        let hears = |number| {
            let heard = heard.clone();
            controller
                .signal()
                .on_abort(move || heard.borrow_mut().push(number))
        };
        let (_first, second, _third) = (hears(1), hears(2), hears(3));
        drop(second);
        controller.abort_with("first");
        controller.abort();
        let _late = hears(4);
        assert_eq!(*heard.borrow(), [1, 3]);
        assert_eq!(
            controller.signal().reason(),
            Some(AbortReason::Text("first".into()))
        );
    }

    #[test]
    fn a_combined_signal_stops_with_the_first_of_its_sources() {
        let (left, right) = (AbortController::new(), AbortController::new());
        let combined = AbortSignal::any(&[left.signal(), right.signal()]);
        assert!(!combined.is_aborted());
        right.abort_with("right");
        left.abort();
        assert_eq!(combined.reason(), Some(AbortReason::Text("right".into())));
        let late = AbortSignal::any(&[left.signal(), right.signal()]);
        assert_eq!(late.reason(), Some(AbortReason::Unspecified));
        assert!(right.signal().0.listeners.borrow().is_empty());
    }

    #[test]
    fn a_dropped_combined_signal_leaves_nothing_behind() {
        let controller = AbortController::new();
        drop(AbortSignal::any(&[controller.signal()]));
        assert!(controller.signal().0.listeners.borrow().is_empty());
    }
}
