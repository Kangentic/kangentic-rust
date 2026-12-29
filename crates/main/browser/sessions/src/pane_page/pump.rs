//! Hands on what a page does, in one task: what the pane says, and the protocol's events.
//!
//! One task for both, so that an answer can wait until everything that came before it was heard. Nothing here
//! runs on the window's thread, which must never wait for a listener.

use std::future::poll_fn;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::task::Poll;

use kangentic_browser_cdp::{EventListener, PageEvent};
use kangentic_browser_pane::{
    CdpEvent, CdpEvents, PaneEvent, PaneState, ProcessFailureReason, ProcessKind, Reply,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

use super::Shared;
use super::load::LoadStep;
use crate::sync::guarded;

pub(super) enum Message {
    Event {
        event: PaneEvent,
        /// A navigation that goes on at another address.
        is_redirect: bool,
    },
    Connect(Connection),
    Disconnect(u64),
    /// A load wants to hear what the page does from here on.
    Watch(UnboundedSender<LoadStep>),
    /// Answered once everything before it was handed on.
    Barrier(oneshot::Sender<()>),
    /// The app closed the page. The pane itself can take longer.
    Closed,
    /// A listener for the page's end that came after it.
    TellGone(u64),
}

/// The driver's connection to the protocol.
pub(super) struct Connection {
    pub(super) number: u64,
    pub(super) listener: EventListener,
    pub(super) asked: Option<Reply<CdpEvents>>,
    pub(super) events: Option<CdpEvents>,
}

impl Connection {
    /// The next event, or `None` when there will be no more. Can be dropped and called again.
    async fn next(&mut self) -> Option<CdpEvent> {
        if let Some(asked) = &mut self.asked {
            let events = asked.await;
            self.asked = None;
            self.events = events.ok();
        }
        self.events.as_mut()?.recv().await
    }
}

/// Electron's word for why a page's process went away. `None` when it is still there.
#[must_use]
pub const fn crash_word(kind: ProcessKind, reason: ProcessFailureReason) -> Option<&'static str> {
    if !matches!(kind, ProcessKind::Page) {
        return None;
    }
    match reason {
        ProcessFailureReason::Unresponsive => None,
        ProcessFailureReason::Crashed => Some("crashed"),
        ProcessFailureReason::OutOfMemory => Some("oom"),
        ProcessFailureReason::LaunchFailed => Some("launch-failed"),
        ProcessFailureReason::Terminated => Some("killed"),
        ProcessFailureReason::Unexpected | ProcessFailureReason::ProfileDeleted => {
            Some("abnormal-exit")
        }
    }
}

struct Pump {
    shared: Arc<Shared>,
    connection: Option<Connection>,
    loads: Vec<UnboundedSender<LoadStep>>,
    /// As of the last event handed on, which can be older than what the pane says now.
    state: PaneState,
    is_over: bool,
}

/// Runs until nobody can send any more: the page's handles and its pane are gone.
pub(super) async fn run(shared: Arc<Shared>, mut messages: UnboundedReceiver<Message>) {
    let mut pump = Pump {
        shared,
        connection: None,
        loads: Vec::new(),
        state: PaneState::default(),
        is_over: false,
    };
    loop {
        tokio::select! {
            biased;
            message = messages.recv() => match message {
                Some(message) => pump.take(message).await,
                None => break,
            },
            event = next_event(&mut pump.connection) => pump.hear(event),
        }
    }
    pump.end();
}

async fn next_event(connection: &mut Option<Connection>) -> Option<CdpEvent> {
    match connection {
        Some(connection) => connection.next().await,
        None => std::future::pending().await,
    }
}

impl Pump {
    async fn take(&mut self, message: Message) {
        match message {
            Message::Event { event, is_redirect } => self.pane_said(&event, is_redirect),
            // The page can end between the driver's call and this.
            Message::Connect(connection) if self.is_over => {
                (connection.listener)(PageEvent::Detached);
            }
            Message::Connect(connection) => self.connection = Some(connection),
            Message::Disconnect(number) => {
                self.connection
                    .take_if(|connection| connection.number == number);
            }
            Message::Watch(steps) if !self.is_over => self.loads.push(steps),
            Message::Watch(_) => {}
            Message::Barrier(reached) => {
                self.hear_what_is_there().await;
                // Whoever asked has stopped waiting.
                let _ = reached.send(());
            }
            Message::Closed => self.end(),
            Message::TellGone(number) => self.shared.gone.tell_last(number),
        }
    }

    /// Every event that is there now, without waiting for one.
    async fn hear_what_is_there(&mut self) {
        while self.connection.is_some() {
            let event = {
                // Tokio would otherwise say after a while that nothing is there, to let other tasks run.
                let next = tokio::task::unconstrained(next_event(&mut self.connection));
                let mut next = pin!(next);
                poll_fn(|context| {
                    Poll::Ready(match next.as_mut().poll(context) {
                        Poll::Ready(event) => Some(event),
                        Poll::Pending => None,
                    })
                })
                .await
            };
            match event {
                Some(event) => self.hear(event),
                None => return,
            }
        }
    }

    fn hear(&mut self, event: Option<CdpEvent>) {
        let Some(event) = event else {
            self.disconnect();
            return;
        };
        let is_of_frame = event.session.is_some() || event.method.starts_with("Target.");
        if is_of_frame
            && self
                .shared
                .frames_are_not_the_drivers
                .load(Ordering::SeqCst)
        {
            return;
        }
        if let Some(connection) = &self.connection
            && self.shared.is_connected(connection.number)
        {
            let message = PageEvent::Message {
                session: event.session.unwrap_or_default(),
                method: event.method.to_string(),
                params: event.params,
            };
            guarded("[browser-pane] the driver", || {
                (connection.listener)(message)
            });
        }
    }

    /// The connection ended from the page's side.
    fn disconnect(&mut self) {
        if let Some(connection) = self.connection.take()
            && self.shared.end_connection(connection.number)
        {
            guarded("[browser-pane] the driver", || {
                (connection.listener)(PageEvent::Detached);
            });
        }
    }

    fn pane_said(&mut self, event: &PaneEvent, is_redirect: bool) {
        if self.is_over {
            return;
        }
        self.state.apply(event);
        match event {
            PaneEvent::NavigationStarted { url } if !is_redirect => {
                self.tell_loads(&LoadStep::Started { url: url.clone() });
            }
            PaneEvent::NavigationFinished {
                error,
                still_loading: false,
                ..
            } => self.tell_loads(&LoadStep::Finished { error: *error }),
            // Electron says nothing about the page it draws for an error.
            PaneEvent::NavigationCommitted {
                is_error_page: false,
                ..
            } => self.shared.commits.tell(""),
            // After a crash the browser draws a page of its own, and the crashed one is not back.
            PaneEvent::DomReady if !self.state.is_crashed => self.shared.dom_ready.tell(""),
            PaneEvent::ProcessFailed(failure) => {
                if let Some(word) = crash_word(failure.kind, failure.reason) {
                    self.shared.crashes.tell(word);
                }
            }
            PaneEvent::Closed => self.end(),
            _ => {}
        }
    }

    fn tell_loads(&mut self, step: &LoadStep) {
        self.loads.retain(|load| load.send(step.clone()).is_ok());
    }

    /// The page is gone. Everybody who waits for it hears so, once.
    fn end(&mut self) {
        if std::mem::replace(&mut self.is_over, true) {
            return;
        }
        self.disconnect();
        self.loads.clear();
        self.shared.is_gone_told.store(true, Ordering::SeqCst);
        self.shared.gone.tell_all_last();
    }
}
