//! The terminals that run on an SSH host, as the windows on this computer see them.
//!
//! In the original every window has a port of its own, which this computer's core and each host's link write to.
//! Here a window joins every terminal in the same way, so a host's terminal gets a place in this process too. One
//! port stands for all windows: what a link sends it is added to that place, and what a window types goes back.
//!
//! A link sends the output of the sessions that a window shows, and nothing of the others. The app tells that a
//! moment after the window asks for a scrollback, and output between the two would be lost. So it is told from here,
//! in the same call and before the question.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use kangentic_core_link::{Failure, SnapshotOf, TerminalOutput, Terminals};
use kangentic_remote_link::Later;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::link_hub::LinkHub;
use kangentic_remote_link::link::remote_link::Answer;
use kangentic_remote_link::link::{PortInput, PortListener, RendererPort};
use kangentic_remote_link::protocol::messages::{PortMessage, PtyCommand};
use kangentic_shared_domain::js;
use kangentic_shared_domain::pty::{
    FromPtyHostPortMessage, ScrollbackInvokeResult, ToPtyHostPortMessage,
};
use kangentic_shared_types::Number;
use serde_json::json;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use crate::core::windows::{ShownTerminal, TerminalPlace, TerminalSnapshot, Typed};
use crate::lock;
use crate::protocol::{HostCommand, HostMethod, HostRequest};

/// Who asks the links, for every window. A window's own number starts at one.
const ALL_WINDOWS: u64 = 0;
/// How long a window that asked may take to join.
const JOIN_WAIT: Duration = Duration::from_secs(30);

/// The most that is added at once. It is far less than what a terminal keeps for a window that is behind.
const PART_BYTES: usize = 256 * 1024;

struct Part {
    bytes: Vec<u8>,
    /// What the host hears was drawn, in UTF-16 units. The last part of a piece has all of it.
    units: usize,
}

struct Shown {
    terminal: ShownTerminal,
    /// What the windows have no room for yet. A host can send more at once than a terminal keeps.
    waiting: VecDeque<Part>,
    /// Told once for each part that waits.
    came: mpsc::UnboundedSender<()>,
    asked_at: Instant,
}

impl Shown {
    fn take(&mut self, data: &str) {
        let units = js::length(data);
        let count = data.len().div_ceil(PART_BYTES);
        for (index, bytes) in data.as_bytes().chunks(PART_BYTES).enumerate() {
            self.waiting.push_back(Part {
                bytes: bytes.to_vec(),
                units: if index + 1 == count { units } else { 0 },
            });
            let _ = self.came.send(());
        }
    }

    /// Adds the next part, and gives what the host hears was drawn.
    fn show_next(&mut self) -> Option<usize> {
        let part = self.waiting.pop_front()?;
        self.terminal.output.append(&part.bytes);
        Some(part.units)
    }

    /// Adds everything, whether there is room or not. A window that is too far behind learns of the gap.
    fn show_all(&mut self) -> usize {
        std::iter::from_fn(|| self.show_next()).sum()
    }
}

type Answered = Result<TerminalSnapshot, Failure>;

struct Question {
    session_id: String,
    answer: oneshot::Sender<Answered>,
}

#[derive(Default)]
struct State {
    shown: HashMap<String, Shown>,
    asked: HashMap<u64, Question>,
    last_request: u64,
}

/// What the links write to and listen to.
#[derive(Default)]
struct WindowsPort {
    state: Mutex<State>,
    links: Mutex<Vec<Arc<PortListener>>>,
}

impl WindowsPort {
    /// The session is no more. Its windows read to the end of what it printed.
    fn end(&self, session_id: &str) {
        let ended = lock(&self.state).shown.remove(session_id);
        if let Some(mut shown) = ended {
            shown.show_all();
        }
    }

    fn send(&self, message: &ToPtyHostPortMessage) {
        let Ok(message) =
            serde_json::to_value(message).and_then(serde_json::from_value::<PortMessage>)
        else {
            return;
        };
        let links = lock(&self.links).clone();
        for link in links {
            link(PortInput::Message(message.clone()));
        }
    }

    /// It sends to the links, so no lock may be held.
    fn acknowledge(&self, session_id: &str, units: usize) {
        if units == 0 {
            return;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a piece is far smaller than that"
        )]
        let bytes = Number::new(units as f64);
        self.send(&ToPtyHostPortMessage::Ack {
            session_id: session_id.to_owned(),
            bytes,
        });
    }

    /// Where a window joins that has everything the host sent until now.
    fn place(&self, session_id: &str) -> Option<TerminalPlace> {
        let (place, units) = {
            let mut state = lock(&self.state);
            let shown = state.shown.get_mut(session_id)?;
            let units = shown.show_all();
            (shown.terminal.place(), units)
        };
        self.acknowledge(session_id, units);
        Some(place)
    }

    /// Adds the next part to this output. A session that was started again has another one, which this leaves alone.
    fn show_next(&self, session_id: &str, output: &Arc<TerminalOutput>) {
        let units = lock(&self.state)
            .shown
            .get_mut(session_id)
            .filter(|shown| Arc::ptr_eq(&shown.terminal.output, output))
            .and_then(Shown::show_next);
        self.acknowledge(session_id, units.unwrap_or_default());
    }

    fn question(&self, request_id: Number) -> Option<Question> {
        let request_id = u64::try_from(request_id.as_i64()?).ok()?;
        lock(&self.state).asked.remove(&request_id)
    }
}

impl RendererPort for WindowsPort {
    /// The links call this in the order their host sent things, so the end of what was added so far is the place a
    /// scrollback stands for.
    fn post_message(&self, message: PortMessage) {
        let Ok(message) = serde_json::from_value(message.into()) else {
            return;
        };
        match message {
            FromPtyHostPortMessage::Data { session_id, data } => {
                let is_shown = {
                    let mut state = lock(&self.state);
                    let shown = state.shown.get_mut(&session_id);
                    shown.map(|shown| shown.take(&data)).is_some()
                };
                if !is_shown {
                    // A session that was started again, and no window has asked for it yet. The link was told to
                    // show the one before. It must not hold the program up.
                    self.acknowledge(&session_id, js::length(&data));
                }
            }
            FromPtyHostPortMessage::Scrollback {
                request_id,
                data,
                is_cut,
            } => {
                if let Some(question) = self.question(request_id) {
                    let place = self.place(&question.session_id);
                    let _ = question.answer.send(Ok(TerminalSnapshot {
                        data,
                        is_cut,
                        place,
                    }));
                }
            }
            FromPtyHostPortMessage::ScrollbackFailed {
                request_id,
                message,
            } => {
                if let Some(question) = self.question(request_id) {
                    let _ = question.answer.send(Err(Failure::new("Error", message)));
                }
            }
        }
    }

    fn listen(&self, listener: PortListener) {
        lock(&self.links).push(Arc::new(listener));
    }
}

/// Shows the hosts' terminals in this computer's windows.
pub(super) struct RemoteScreens {
    hub: LinkHub,
    terminals: Arc<Terminals>,
    port: Arc<WindowsPort>,
    /// Held from a change of what is shown until the links are told, so that no window asks between the two.
    telling: Mutex<()>,
}

impl RemoteScreens {
    pub(super) fn new(hub: LinkHub, terminals: Arc<Terminals>) -> Arc<Self> {
        let port = Arc::<WindowsPort>::default();
        let as_port = Arc::clone(&port) as Arc<dyn RendererPort>;
        hub.attach_renderer_port(ALL_WINDOWS, &as_port);
        Arc::new(Self {
            hub,
            terminals,
            port,
            telling: Mutex::default(),
        })
    }

    /// The scrollback of a session on a host, and where to join it. `None` for a session of this computer.
    ///
    /// The question goes out in this call.
    pub(super) fn snapshot(self: &Arc<Self>, asked: &SnapshotOf) -> Option<Later<Answered>> {
        let session_id = asked.session_id.as_str();
        let request_id = {
            let mut state = lock(&self.port.state);
            state.last_request += 1;
            state.last_request
        };
        let request = HostRequest::GetScrollbackForRenderer {
            session_id: session_id.to_owned(),
            settle: asked.settle,
            renderer_id: ALL_WINDOWS,
            request_id,
            whole: asked.whole,
        };
        let (method, params) = (request.method().as_str(), request.params());
        if !self.hub.owns_request(method, &params) {
            return None;
        }
        self.show(session_id);
        let (answer, replay) = oneshot::channel();
        let question = Question {
            session_id: session_id.to_owned(),
            answer,
        };
        lock(&self.port.state).asked.insert(request_id, question);
        let answer = self.hub.request(method, params, None);
        let port = Arc::clone(&self.port);
        let session_id = session_id.to_owned();
        Some(Box::pin(async move {
            let answer = match read_answer(answer.await) {
                Ok(ScrollbackInvokeResult::SentToPort { .. }) => {
                    // The link has given it to the port by now, or told the port that it was lost.
                    let lost = || {
                        Failure::new(
                            "Error",
                            "The host sent the terminal replay, and it did not arrive.",
                        )
                    };
                    return replay.await.unwrap_or_else(|_| Err(lost()));
                }
                Ok(ScrollbackInvokeResult::Returned { data, is_cut, .. }) => Ok((data, is_cut)),
                Err(failure) => Err(failure),
            };
            lock(&port.state).asked.remove(&request_id);
            let (data, is_cut) = answer?;
            Ok(TerminalSnapshot {
                data,
                is_cut,
                place: port.place(&session_id),
            })
        }))
    }

    fn show(self: &Arc<Self>, session_id: &str) {
        let telling = lock(&self.telling);
        {
            let mut state = lock(&self.port.state);
            if let Some(shown) = state.shown.get_mut(session_id) {
                shown.asked_at = Instant::now();
                return;
            }
            let (terminal, typed) = ShownTerminal::open(&self.terminals);
            let (came, waiting) = mpsc::unbounded_channel();
            tokio::spawn(send_typing(
                Arc::downgrade(&self.port),
                session_id.to_owned(),
                typed,
            ));
            let output = Arc::clone(&terminal.output);
            let screens = Arc::downgrade(self);
            tokio::spawn(show_as_there_is_room(
                screens,
                session_id.to_owned(),
                output,
                waiting,
            ));
            let shown = Shown {
                terminal,
                waiting: VecDeque::new(),
                came,
                asked_at: Instant::now(),
            };
            state.shown.insert(session_id.to_owned(), shown);
        }
        self.tell_what_is_shown(&telling);
    }

    /// The session's program has ended, or the session itself. Its host still answers for the first, and a window can
    /// still join it, as it can on this computer.
    pub(super) fn session_ended(&self, session_id: &str) {
        let of_session = json!({ "sessionId": session_id });
        if !self
            .hub
            .owns_request(HostMethod::GetScrollback.as_str(), &of_session)
        {
            self.port.end(session_id);
        }
    }

    /// Stops the output of a session that no window reads any more.
    fn hide_if_unseen(&self, session_id: &str) {
        let telling = lock(&self.telling);
        let unseen = {
            let mut state = lock(&self.port.state);
            let is_unseen = |shown: &Shown| {
                shown.terminal.output.windows() == 0
                    && shown.waiting.is_empty()
                    && shown.asked_at.elapsed() >= JOIN_WAIT
            };
            if !state.shown.get(session_id).is_some_and(is_unseen) {
                return;
            }
            state.shown.remove(session_id)
        };
        drop(unseen);
        self.tell_what_is_shown(&telling);
    }

    fn tell_what_is_shown(&self, _telling: &MutexGuard<'_, ()>) {
        let mut session_ids: Vec<String> = lock(&self.port.state).shown.keys().cloned().collect();
        session_ids.sort_unstable();
        let command = HostCommand::SetRendererFocus {
            renderer_id: ALL_WINDOWS,
            session_ids,
        };
        if let Err(error) = self.hub.post(&PtyCommand::from(&command)) {
            tracing::warn!("[pty-host] a host did not hear which terminals are shown: {error}");
        }
    }
}

fn read_answer(answer: Answer) -> Result<ScrollbackInvokeResult, Failure> {
    let failed = |error: RemoteError| Failure::new(error.name, error.message);
    serde_json::from_value(answer.map_err(failed)?.unwrap_or_default())
        .map_err(|error| Failure::new("TypeError", error.to_string()))
}

/// Types what the windows send, one after the other.
async fn send_typing(port: Weak<WindowsPort>, session_id: String, mut typed: Typed) {
    while let Some(bytes) = typed.recv().await {
        let Some(port) = port.upgrade() else { return };
        port.send(&ToPtyHostPortMessage::Write {
            session_id: session_id.clone(),
            data: String::from_utf8_lossy(&bytes).into_owned(),
        });
    }
}

/// Adds what waits as the windows have room for it, and tells the host. A host that hears nothing holds the program
/// up.
async fn show_as_there_is_room(
    screens: Weak<RemoteScreens>,
    session_id: String,
    output: Arc<TerminalOutput>,
    mut came: mpsc::UnboundedReceiver<()>,
) {
    while came.recv().await.is_some() {
        output.room().await;
        let Some(screens) = screens.upgrade() else {
            return;
        };
        screens.port.show_next(&session_id, &output);
        screens.hide_if_unseen(&session_id);
    }
}

#[cfg(test)]
mod tests {
    use kangentic_core_link::{Role, claim};
    use kangentic_run_guard::RunGuard;
    use serde_json::Value;

    use super::*;

    #[tokio::test]
    async fn what_waited_for_a_terminal_before_adds_nothing_to_the_one_after() {
        let folder = tempfile::tempdir().unwrap();
        let claim = claim(&RunGuard::new(folder.path()).unwrap(), Role::Terminals).unwrap();
        let (before, _typed) = ShownTerminal::open(&claim.terminals());
        let (after, _typed) = ShownTerminal::open(&claim.terminals());
        let (before, now) = (Arc::clone(&before.output), Arc::clone(&after.output));
        let port = WindowsPort::default();
        let (came, _waiting) = mpsc::unbounded_channel();
        let shown = Shown {
            terminal: after,
            waiting: VecDeque::new(),
            came,
            asked_at: Instant::now(),
        };
        lock(&port.state)
            .shown
            .insert("session-1".to_owned(), shown);
        let data = json!({ "type": "data", "sessionId": "session-1", "data": "new" });
        port.post_message(serde_json::from_value(data).unwrap());

        port.show_next("session-1", &before);
        assert_eq!((before.offset(), now.offset()), (0, 0));
        port.show_next("session-1", &now);
        assert_eq!(now.held(), (0, b"new".to_vec()));
    }

    #[test]
    fn a_message_that_is_not_for_a_window_tells_the_host_nothing_and_breaks_nothing() {
        let port = WindowsPort::default();
        let told = Arc::<Mutex<Vec<Value>>>::default();
        let heard = Arc::clone(&told);
        port.listen(Box::new(move |input| {
            if let PortInput::Message(message) = input {
                lock(&heard).push(message.into());
            }
        }));
        let post = |message: Value| port.post_message(serde_json::from_value(message).unwrap());
        post(json!({ "type": "from-a-later-program", "sessionId": "session-1", "data": "x" }));
        assert_eq!(*lock(&told), Vec::<Value>::new());
        // Output for a session that no window shows is still answered, so that it holds nothing up.
        post(json!({ "type": "data", "sessionId": "session-1", "data": "ab" }));
        assert_eq!(
            *lock(&told),
            [json!({ "type": "ack", "sessionId": "session-1", "bytes": 2 })]
        );
    }
}
