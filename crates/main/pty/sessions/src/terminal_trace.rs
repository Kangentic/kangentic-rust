//! A development build's record of what happened to each terminal: resizes, replays and repaints.
//!
//! In the original one module serves both processes, and the terminal host passes its entries on through a
//! relay. Here the host has a [`TraceTerminal`](kangentic_pty_host::core::TraceTerminal) of its own, and this
//! is the app's side alone.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const RING_SIZE: usize = 300;

/// Which process saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalTraceProcess {
    Main,
    PtyHost,
}

/// Which process keeps the entry. Always the app's own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalTraceSource {
    #[default]
    Main,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalTraceEvent {
    pub ts: Number,
    pub source: TerminalTraceSource,
    pub process: TerminalTraceProcess,
    pub session_id: String,
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Map<String, Value>>,
}

type Listener = Rc<dyn Fn(&Rc<TerminalTraceEvent>)>;

#[derive(Default)]
struct Inner {
    ring: RefCell<VecDeque<Rc<TerminalTraceEvent>>>,
    listeners: RefCell<Vec<(u64, Listener)>>,
    listeners_so_far: Cell<u64>,
}

/// The last 300 entries. A build that is not for development keeps none.
pub struct TerminalTrace {
    is_development: bool,
    inner: Rc<Inner>,
}

/// Ends the listening when it is dropped.
#[must_use = "the listener is removed when this is dropped"]
pub struct TraceSubscription {
    number: u64,
    inner: Weak<Inner>,
}

impl Drop for TraceSubscription {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            inner
                .listeners
                .borrow_mut()
                .retain(|(number, _)| *number != self.number);
        }
    }
}

impl TerminalTrace {
    #[must_use]
    pub fn new(is_development: bool) -> Self {
        Self {
            is_development,
            inner: Rc::default(),
        }
    }

    /// `recordTerminalTrace`, with the time it happened.
    pub fn record(
        &self,
        session_id: &str,
        event: &str,
        detail: Option<Map<String, Value>>,
        ts: Number,
        process: TerminalTraceProcess,
    ) {
        if !self.is_development {
            return;
        }
        let entry = Rc::new(TerminalTraceEvent {
            ts,
            source: TerminalTraceSource::Main,
            process,
            session_id: session_id.to_owned(),
            event: event.to_owned(),
            detail,
        });
        let mut ring = self.inner.ring.borrow_mut();
        ring.push_back(entry.clone());
        if ring.len() > RING_SIZE {
            ring.pop_front();
        }
        drop(ring);
        let listeners = self.inner.listeners.borrow().clone();
        for (_, listener) in listeners {
            listener(&entry);
        }
    }

    /// Tells every entry that is kept from now on. A listener has no way to fail here, where the original
    /// catches what one throws.
    pub fn listen(
        &self,
        listener: impl Fn(&Rc<TerminalTraceEvent>) + 'static,
    ) -> TraceSubscription {
        let number = self.inner.listeners_so_far.get();
        self.inner.listeners_so_far.set(number + 1);
        self.inner
            .listeners
            .borrow_mut()
            .push((number, Rc::new(listener)));
        TraceSubscription {
            number,
            inner: Rc::downgrade(&self.inner),
        }
    }

    /// Every entry, or those of one session. An empty id is none.
    #[must_use]
    pub fn read(&self, session_id: Option<&str>) -> Vec<Rc<TerminalTraceEvent>> {
        let session_id = session_id.filter(|id| !id.is_empty());
        self.inner
            .ring
            .borrow()
            .iter()
            .filter(|entry| session_id.is_none_or(|id| entry.session_id == id))
            .cloned()
            .collect()
    }
}

/// The cases of `terminal-trace-listeners.test.ts`. The recorder runs the original as a release has it, where
/// it keeps nothing.
#[cfg(test)]
mod tests {
    use super::*;

    const fn at(ts: f64) -> Number {
        Number::new(ts)
    }

    fn collecting(
        trace: &TerminalTrace,
    ) -> (Rc<RefCell<Vec<Rc<TerminalTraceEvent>>>>, TraceSubscription) {
        let received: Rc<RefCell<Vec<_>>> = Rc::default();
        let kept = received.clone();
        let listening = trace.listen(move |entry| kept.borrow_mut().push(entry.clone()));
        (received, listening)
    }

    fn names(entries: &[Rc<TerminalTraceEvent>]) -> Vec<&str> {
        entries.iter().map(|entry| entry.event.as_str()).collect()
    }

    /// A window can let go of its listening after the trace is gone, which holds nothing of it by then.
    #[test]
    fn a_listener_goes_with_the_trace_it_listens_to() {
        let trace = TerminalTrace::new(true);
        let (received, listening) = collecting(&trace);
        drop(trace);
        assert_eq!(Rc::strong_count(&received), 1);
        drop(listening);
    }

    #[test]
    fn a_release_keeps_nothing() {
        let trace = TerminalTrace::new(false);
        let (received, _listening) = collecting(&trace);
        trace.record("one", "resize", None, at(1.0), TerminalTraceProcess::Main);
        assert!(trace.read(None).is_empty());
        assert!(received.borrow().is_empty());
    }

    #[test]
    fn delivers_the_entry_with_the_process_that_saw_it() {
        let trace = TerminalTrace::new(true);
        let (received, _listening) = collecting(&trace);
        let detail = Map::from_iter([("reason".to_owned(), "marker".into())]);
        trace.record(
            "session-main",
            "settle",
            Some(detail),
            at(1_700_000_000_001.0),
            TerminalTraceProcess::Main,
        );
        trace.record(
            "session-host",
            "resize-applied",
            None,
            at(2.0),
            TerminalTraceProcess::PtyHost,
        );
        let received = received.borrow();
        assert_eq!(
            serde_json::to_string(&*received[0]).unwrap(),
            r#"{"ts":1700000000001,"source":"main","process":"main","sessionId":"session-main","event":"settle","detail":{"reason":"marker"}}"#
        );
        assert_eq!(
            serde_json::to_string(&*received[1]).unwrap(),
            r#"{"ts":2,"source":"main","process":"pty-host","sessionId":"session-host","event":"resize-applied"}"#
        );
    }

    #[test]
    fn delivers_to_every_listener_until_it_is_dropped() {
        let trace = TerminalTrace::new(true);
        let (first, listening) = collecting(&trace);
        let (second, _listening) = collecting(&trace);
        for (session, event) in [("a", "one"), ("b", "two"), ("a", "three")] {
            trace.record(session, event, None, at(1.0), TerminalTraceProcess::Main);
        }
        drop(listening);
        trace.record("a", "after", None, at(2.0), TerminalTraceProcess::Main);
        assert_eq!(names(&first.borrow()), ["one", "two", "three"]);
        assert_eq!(names(&second.borrow()), ["one", "two", "three", "after"]);
        assert_eq!(names(&trace.read(Some("a"))), ["one", "three", "after"]);
        assert_eq!(names(&trace.read(Some(""))).len(), 4);
        assert!(Rc::ptr_eq(&trace.read(None)[0], &second.borrow()[0]));
    }

    #[test]
    fn a_full_ring_still_feeds_listeners() {
        let trace = TerminalTrace::new(true);
        let (received, _listening) = collecting(&trace);
        for index in 0..305 {
            let event = format!("event-{index}");
            trace.record("ring", &event, None, at(1.0), TerminalTraceProcess::Main);
        }
        assert_eq!(received.borrow().len(), 305);
        let kept = trace.read(None);
        assert_eq!(kept.len(), 300);
        assert_eq!(
            (names(&kept)[0], names(&kept)[299]),
            ("event-5", "event-304")
        );
    }
}
