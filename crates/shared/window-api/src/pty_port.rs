//! The window's end of its direct line to the process that holds the terminals, so a keystroke and its echo
//! never wait for the app.
//!
//! - What is typed or acknowledged before the line is there waits, in order, and goes out once it is.
//! - Earlier output is asked of the app, behind the resizes the window sent first, and the answer comes on
//!   the line, after the output that was sent before it was taken. The app answers itself only when the
//!   host had no line to this window.
//! - After the host restarts there is a new line. What the old one still owed fails.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ops::Bound;
use std::rc::Rc;

use kangentic_shared_domain::pty::{
    FromPtyHostPortMessage, ScrollbackInvokeResult, ToPtyHostPortMessage,
};
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Subscription;

/// The original's method for [`PtyPortClient::on_data`], which a listener that fails is reported by.
pub const SESSION_DATA_METHOD: &str = "sessions.onData";

/// The line itself.
pub trait PtyPort {
    fn send(&self, message: &ToPtyHostPortMessage);
    fn close(&self);
}

/// What the app says to a request for earlier output. It is plain text when the request had no number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ScrollbackReply {
    Text(String),
    Result(ScrollbackInvokeResult),
}

/// Why a request for earlier output has no answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScrollbackError {
    #[error("The pty host restarted before it answered")]
    HostRestarted,
    /// What the app or the host said.
    #[error("{0}")]
    Refused(String),
}

/// Earlier output, or why there is none.
pub type Scrollback = Result<String, ScrollbackError>;

/// Asks the app for a session's earlier output, under a number.
type Ask = Box<dyn Fn(&str, u32)>;

type DataListener = Rc<dyn Fn(&str, &str) -> Result<(), String>>;

struct Pending {
    answer: Box<dyn FnOnce(Scrollback)>,
    /// The app said the host answered on this window's line, so that is where the answer is owed.
    owed_on_port: bool,
}

struct State<Port> {
    port: Option<Port>,
    unsent: Vec<ToPtyHostPortMessage>,
    listeners: BTreeMap<u64, DataListener>,
    next_listener: u64,
    pending: BTreeMap<u32, Pending>,
    last_request: u32,
}

struct Shared<Port> {
    state: RefCell<State<Port>>,
    /// Which line is the current one. What an older one still says is not heard.
    generation: Cell<u64>,
    ask: Ask,
    log: Box<dyn Fn(&str)>,
}

/// Clones share one line.
pub struct PtyPortClient<Port> {
    shared: Rc<Shared<Port>>,
}

impl<Port> Clone for PtyPortClient<Port> {
    fn clone(&self) -> Self {
        Self {
            shared: Rc::clone(&self.shared),
        }
    }
}

/// Where the messages of one line go.
pub struct PortMessages<Port> {
    client: PtyPortClient<Port>,
    generation: u64,
}

impl<Port: PtyPort + 'static> PortMessages<Port> {
    /// One message from the host. Anything that is not one of its messages is dropped.
    pub fn hear(&self, message: Value) {
        if self.client.shared.generation.get() != self.generation {
            return;
        }
        // Serde would also take a list for a message, and a number for its type.
        if !message.get("type").is_some_and(Value::is_string) {
            return;
        }
        if let Ok(message) = serde_json::from_value(message) {
            self.client.on_message(message);
        }
    }
}

impl<Port: PtyPort + 'static> PtyPortClient<Port> {
    /// `ask` asks the app for a session's earlier output under a number, which
    /// [`app_answered`](Self::app_answered) takes back. `log` hears of a listener that failed.
    pub fn new(ask: impl Fn(&str, u32) + 'static, log: impl Fn(&str) + 'static) -> Self {
        Self {
            shared: Rc::new(Shared {
                state: RefCell::new(State {
                    port: None,
                    unsent: Vec::new(),
                    listeners: BTreeMap::new(),
                    next_listener: 0,
                    pending: BTreeMap::new(),
                    last_request: 0,
                }),
                generation: Cell::new(0),
                ask: Box::new(ask),
                log: Box::new(log),
            }),
        }
    }

    /// Takes the line, at the start and again after the host restarted.
    pub fn attach(&self, port: Port) -> PortMessages<Port> {
        let generation = self.shared.generation.get() + 1;
        self.shared.generation.set(generation);
        let failed = {
            let mut state = self.shared.state.borrow_mut();
            let mut failed = Vec::new();
            if let Some(previous) = state.port.take() {
                previous.close();
                // A request the app has not answered yet settles by itself: the app fails it when its host
                // was lost, and the new host answers one it takes on the new line.
                failed.extend(
                    state
                        .pending
                        .extract_if(.., |_, pending| pending.owed_on_port),
                );
            }
            for message in state.unsent.drain(..) {
                port.send(&message);
            }
            state.port = Some(port);
            failed
        };
        for (_, pending) in failed {
            (pending.answer)(Err(ScrollbackError::HostRestarted));
        }
        PortMessages {
            client: self.clone(),
            generation,
        }
    }

    /// What was typed into a session's terminal.
    pub fn write(&self, session_id: &str, data: &str) {
        self.send(ToPtyHostPortMessage::Write {
            session_id: session_id.to_owned(),
            data: data.to_owned(),
        });
    }

    /// How much of a session's output the terminal has drawn, in UTF-16 units.
    pub fn ack(&self, session_id: &str, bytes: Number) {
        self.send(ToPtyHostPortMessage::Ack {
            session_id: session_id.to_owned(),
            bytes,
        });
    }

    fn send(&self, message: ToPtyHostPortMessage) {
        let mut state = self.shared.state.borrow_mut();
        match &state.port {
            Some(port) => port.send(&message),
            None => state.unsent.push(message),
        }
    }

    /// Hears every session's output, as the session's id and the text.
    ///
    /// A screen's listener goes through [`guard`](super::push_guard::guard) under [`SESSION_DATA_METHOD`], as
    /// every listener of a push does. Its failure is then a crash record, and nothing is left for `log`, which
    /// hears only of a listener that was not guarded.
    pub fn on_data(
        &self,
        listener: impl Fn(&str, &str) -> Result<(), String> + 'static,
    ) -> Subscription {
        let id = {
            let mut state = self.shared.state.borrow_mut();
            let id = state.next_listener;
            state.next_listener += 1;
            state.listeners.insert(id, Rc::new(listener));
            id
        };
        let shared = Rc::downgrade(&self.shared);
        Subscription::new(move || {
            if let Some(shared) = shared.upgrade() {
                // Dropped after the borrow, because a listener can own a subscription of its own.
                let left = shared.state.borrow_mut().listeners.remove(&id);
                drop(left);
            }
        })
    }

    /// Asks for a session's earlier output. `answer` runs before the output that came after it is handed on.
    pub fn get_scrollback(&self, session_id: &str, answer: impl FnOnce(Scrollback) + 'static) {
        let request = {
            let mut state = self.shared.state.borrow_mut();
            state.last_request += 1;
            let request = state.last_request;
            let pending = Pending {
                answer: Box::new(answer),
                owed_on_port: false,
            };
            state.pending.insert(request, pending);
            request
        };
        (self.shared.ask)(session_id, request);
    }

    /// What the app said to the request with this number, or why it failed.
    pub fn app_answered(&self, request: u32, reply: Result<ScrollbackReply, String>) {
        let answer = match reply {
            Ok(ScrollbackReply::Result(ScrollbackInvokeResult::SentToPort { .. })) => {
                // It can come before the line's answer or after it, so it settles nothing.
                if let Some(pending) = self.shared.state.borrow_mut().pending.get_mut(&request) {
                    pending.owed_on_port = true;
                }
                return;
            }
            Ok(
                ScrollbackReply::Text(data)
                | ScrollbackReply::Result(ScrollbackInvokeResult::Returned { data, .. }),
            ) => Ok(data),
            Err(message) => Err(ScrollbackError::Refused(message)),
        };
        self.settle(request, answer);
    }

    fn settle(&self, request: u32, answer: Scrollback) {
        let pending = self.shared.state.borrow_mut().pending.remove(&request);
        if let Some(pending) = pending {
            (pending.answer)(answer);
        }
    }

    fn on_message(&self, message: FromPtyHostPortMessage) {
        // A number this page never gave belongs to the page before a reload.
        let number = |id: Number| id.as_i64().and_then(|id| u32::try_from(id).ok());
        match message {
            FromPtyHostPortMessage::Data { session_id, data } => self.hand_on(&session_id, &data),
            FromPtyHostPortMessage::Scrollback {
                request_id, data, ..
            } => {
                if let Some(request) = number(request_id) {
                    self.settle(request, Ok(data));
                }
            }
            FromPtyHostPortMessage::ScrollbackFailed {
                request_id,
                message,
            } => {
                if let Some(request) = number(request_id) {
                    self.settle(request, Err(ScrollbackError::Refused(message)));
                }
            }
        }
    }

    /// Each listener by itself, because one that fails must not cost the others this output. One that joins
    /// on the way hears it too, and one that has left does not.
    fn hand_on(&self, session_id: &str, data: &str) {
        let mut after = Bound::Unbounded;
        loop {
            let next = {
                let state = self.shared.state.borrow();
                let mut rest = state.listeners.range((after, Bound::Unbounded));
                rest.next().map(|(id, listener)| (*id, Rc::clone(listener)))
            };
            let Some((id, listener)) = next else { return };
            after = Bound::Excluded(id);
            if let Err(error) = listener(session_id, data) {
                (self.shared.log)(&format!(
                    "[pty-port] a terminal data listener threw: {error}"
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use kangentic_port_fixtures::load;

    use super::*;

    type Log = Rc<RefCell<Vec<String>>>;

    struct FakePort {
        name: String,
        log: Log,
    }

    impl PtyPort for FakePort {
        fn send(&self, message: &ToPtyHostPortMessage) {
            let message = serde_json::to_string(message).unwrap();
            self.log
                .borrow_mut()
                .push(format!("{} sent {message}", self.name));
        }

        fn close(&self) {
            self.log.borrow_mut().push(format!("{} closed", self.name));
        }
    }

    struct Script {
        client: PtyPortClient<FakePort>,
        ports: RefCell<HashMap<String, Rc<PortMessages<FakePort>>>>,
        stops: RefCell<HashMap<String, Subscription>>,
        asked: Cell<u32>,
        log: Log,
    }

    fn take(script: &Rc<Script>, step: &[Value]) {
        let text = |index: usize| step.get(index).and_then(Value::as_str).unwrap_or_default();
        let request = || u32::try_from(step[1].as_u64().unwrap()).unwrap();
        let name = text(1).to_owned();
        match text(0) {
            "attach" => {
                // The original also starts its port, which only a browser's has to be told.
                script.log.borrow_mut().push(format!("{name} started"));
                let port = FakePort {
                    name: name.clone(),
                    log: Rc::clone(&script.log),
                };
                let messages = script.client.attach(port);
                script.ports.borrow_mut().insert(name, Rc::new(messages));
            }
            "write" => script.client.write(&name, text(2)),
            "ack" => script
                .client
                .ack(&name, Number::new(step[2].as_f64().unwrap())),
            "hear" => {
                // A listener can take a new port while this one's message is heard.
                let port = Rc::clone(&script.ports.borrow()[&name]);
                port.hear(step[2].clone());
            }
            "stop" => {
                let stopped = script.stops.borrow_mut().remove(&name);
                drop(stopped);
            }
            "ask" => {
                script.asked.set(script.asked.get() + 1);
                let (number, log) = (script.asked.get(), Rc::clone(&script.log));
                script.client.get_scrollback(&name, move |answer| {
                    log.borrow_mut().push(match answer {
                        Ok(data) => format!("{number} answered {data}"),
                        Err(error) => format!("{number} failed {error}"),
                    });
                });
            }
            "answer" => {
                let reply = serde_json::from_value(step[2].clone()).unwrap();
                script.client.app_answered(request(), Ok(reply));
            }
            "refuse" => script
                .client
                .app_answered(request(), Err(text(2).to_owned())),
            _ => {
                let (inner, listener) = (Rc::downgrade(script), name.clone());
                let reaction = step
                    .get(2)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let failure = step.get(3).and_then(Value::as_str).map(str::to_owned);
                let subscription = script.client.on_data(move |session_id, data| {
                    let script = inner.upgrade().unwrap();
                    script
                        .log
                        .borrow_mut()
                        .push(format!("{listener} heard {session_id} {data}"));
                    for step in &reaction {
                        take(&script, step.as_array().unwrap());
                    }
                    failure.clone().map_or(Ok(()), Err)
                });
                script.stops.borrow_mut().insert(name, subscription);
            }
        }
    }

    #[test]
    fn does_what_the_originals_client_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "pty-port") {
            let log = Log::default();
            let (asked, logged) = (Rc::clone(&log), Rc::clone(&log));
            let client = PtyPortClient::new(
                move |session_id, request| {
                    asked
                        .borrow_mut()
                        .push(format!("asked {session_id} {request}"))
                },
                move |text| logged.borrow_mut().push(text.to_owned()),
            );
            let script = Rc::new(Script {
                client,
                ports: RefCell::default(),
                stops: RefCell::default(),
                asked: Cell::new(0),
                log: Rc::clone(&log),
            });
            for step in case.argument::<Vec<Vec<Value>>>(0) {
                take(&script, &step);
            }
            case.assert_returns(&*log.borrow());
        }
    }
}
