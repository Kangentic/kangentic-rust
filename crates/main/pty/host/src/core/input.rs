//! What goes into the terminals, and the ports the windows send it through.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_diagnostics::lag::round_trip_probe::HostRoundTripStage;
use kangentic_pty_lifecycle::terminal_input_content::write_carries_user_content;
use kangentic_pty_lifecycle::write_queue::{PtyWriteTarget, WriteQueue};
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_remote_link::link::{PortInput, RendererPort};
use kangentic_remote_link::protocol::messages::PortMessage;
use kangentic_shared_domain::pty::{FromPtyHostPortMessage, ToPtyHostPortMessage};
use serde_json::Value;
use tokio::sync::Notify;
use tokio::task::yield_now;

use super::Core;
use super::history_view::HistoryViewHost;
use super::terminal::Terminal;
use super::terminals::SessionPty;
use crate::protocol::{HostEvent, WriteOrigin, object_of};

/// `USER_INPUT_REPORT_INTERVAL_MS`
const USER_INPUT_REPORT_INTERVAL_MS: i64 = 10_000;

/// What waits to be typed into one terminal.
#[derive(Debug, Default)]
pub(super) struct Typing {
    /// A failed write ends a queue, and the next text gets a new one.
    queue: RefCell<Option<WriteQueue>>,
    /// How many queues were dropped, so that what empties one leaves the next one alone.
    queues_dropped: Cell<u64>,
    drained: Notify,
    /// Nobody may type into it any more.
    pub is_sealed: Cell<bool>,
}

impl Typing {
    /// `disposeWriteQueue(entry)`
    pub(super) fn drop_queue(&self) {
        *self.queue.borrow_mut() = None;
        self.queues_dropped.set(self.queues_dropped.get() + 1);
        self.drained.notify_waiters();
    }

    fn is_drained(&self) -> bool {
        let queue = self.queue.borrow();
        queue.as_ref().is_none_or(WriteQueue::is_drained)
    }

    /// Done once all that waits is written or dropped.
    pub(super) async fn drained(&self) {
        loop {
            // Made before the look, so no word of it is missed in between.
            let drained = self.drained.notified();
            if self.is_drained() {
                return;
            }
            drained.await;
        }
    }
}

struct Target<'a>(&'a dyn Terminal);

impl PtyWriteTarget for Target<'_> {
    fn write(&mut self, data: &str) -> io::Result<()> {
        self.0.write(data)
    }
}

/// Uses the terminal's queue, and drops it after a failed write.
fn write_through_queue(
    pty: &SessionPty,
    write: impl FnOnce(&mut WriteQueue, Option<&mut dyn PtyWriteTarget>) -> io::Result<()>,
) {
    let mut target = Target(&*pty.root.terminal);
    let target = (!pty.root.has_exited.get()).then_some(&mut target as &mut dyn PtyWriteTarget);
    let written = write(
        pty.typing.queue.borrow_mut().get_or_insert_default(),
        target,
    );
    if written.is_err() {
        pty.typing.drop_queue();
    }
}

/// The port of one window.
#[derive(Clone)]
pub(super) struct Port {
    /// Which of the ports attached so far it is.
    pub number: u64,
    port: Arc<dyn RendererPort>,
}

impl Port {
    pub(super) fn post(&self, message: &FromPtyHostPortMessage) {
        self.port.post_message(PortMessage(object_of(message)));
    }
}

impl<G: Grid + 'static> HistoryViewHost for Core<G> {
    fn view_for(&self, session_id: &str) -> Option<Rc<dyn super::agent::HistoryView>> {
        self.agent_for(&*self.session(session_id)?)?.history_view()
    }

    fn screen_rows(&self, session_id: &str) -> Vec<String> {
        self.buffers.borrow().screen_rows(session_id)
    }

    fn in_alt_screen(&self, session_id: &str) -> bool {
        self.is_in_alt_screen(session_id)
    }

    fn write(&self, session_id: &str, keys: &str) -> bool {
        let pty = self
            .live_pty(session_id)
            .filter(|pty| !pty.typing.is_sealed.get());
        pty.inspect(|pty| self.enqueue_write(pty, keys, WriteOrigin::System))
            .is_some()
    }
}

impl<G: Grid + 'static> Core<G> {
    /// `attachRendererPort(rendererId, port)`. An earlier port of the window closes as it is dropped. Answers the
    /// number of this one.
    pub(super) fn attach_port(&self, renderer_id: u64, port: Arc<dyn RendererPort>) -> u64 {
        let number = self.ports_attached.get() + 1;
        self.ports_attached.set(number);
        self.ports
            .borrow_mut()
            .insert(renderer_id, Port { number, port });
        self.note_attention();
        number
    }

    /// What a window sent, through any port it ever had.
    pub(super) fn on_port_input(&self, renderer_id: u64, number: u64, input: PortInput) {
        let message = match input {
            PortInput::Message(message) => message,
            PortInput::Closed => {
                let mut ports = self.ports.borrow_mut();
                if ports
                    .get(&renderer_id)
                    .is_some_and(|port| port.number == number)
                {
                    ports.remove(&renderer_id);
                    drop(ports);
                    self.note_attention();
                }
                return;
            }
        };
        match serde_json::from_value(Value::Object(message.0)) {
            Ok(ToPtyHostPortMessage::Write { session_id, data }) => {
                self.write_user_input(&session_id, &data);
            }
            Ok(ToPtyHostPortMessage::Ack { session_id, bytes }) => {
                let units = bytes.get();
                if units.is_finite() && units >= 0.0 {
                    // A window counts whole units.
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "checked above"
                    )]
                    let units = units as usize;
                    let now = self.now();
                    self.backpressure
                        .borrow_mut()
                        .acknowledge(&session_id, units, now);
                }
            }
            // `isPortMessage`: anything else is left alone.
            Err(_) => {}
        }
    }

    pub(super) fn write_user_input(&self, session_id: &str, data: &str) {
        if let Some(pty) = self.live_pty(session_id)
            && !pty.typing.is_sealed.get()
        {
            self.enqueue_write(&pty, data, WriteOrigin::User);
        }
    }

    /// `enqueueWrite(entry, data, origin)`
    pub(super) fn enqueue_write(&self, pty: &Rc<SessionPty>, data: &str, origin: WriteOrigin) {
        if pty.root.has_exited.get() || data.is_empty() {
            return;
        }
        let session_id = pty.session_id.as_str();
        self.stamp_input(session_id, data);
        self.record_draft(session_id, data, origin);
        if origin == WriteOrigin::User && write_carries_user_content(data) {
            self.report_user_input(session_id);
        }
        Self::queue_write(pty, data);
    }

    /// Answers a question of the session's program. Nobody typed it, so nothing takes note of it.
    pub(super) fn answer(&self, pty: &Rc<SessionPty>, question: &str) {
        let answer = self.buffers.borrow_mut().answer(&pty.session_id, question);
        if let Some(answer) = answer
            && !pty.root.has_exited.get()
            && !pty.typing.is_sealed.get()
        {
            Self::queue_write(pty, &answer);
        }
    }

    /// In its turn, so that it never lands inside a paste.
    fn queue_write(pty: &Rc<SessionPty>, data: &str) {
        let was_drained = pty.typing.is_drained();
        write_through_queue(pty, |queue, target| queue.enqueue(data, target));
        if was_drained && !pty.typing.is_drained() {
            let pty = Rc::clone(pty);
            let queue = pty.typing.queues_dropped.get();
            let is_its_queue = move |typing: &Typing| typing.queues_dropped.get() == queue;
            tokio::task::spawn_local(async move {
                loop {
                    yield_now().await;
                    if !is_its_queue(&pty.typing) {
                        return;
                    }
                    write_through_queue(&pty, WriteQueue::write_next);
                    if pty.typing.is_drained() {
                        break;
                    }
                }
                pty.typing.drained.notify_waiters();
            });
        }
    }

    pub(super) fn stamp_input(&self, session_id: &str, data: &str) {
        let probe = &self.deps.probe;
        probe.note_stage(session_id, HostRoundTripStage::Write, data);
        self.with_buffers(|buffers, now| buffers.note_input(session_id, now));
    }

    fn record_draft(&self, session_id: &str, data: &str, origin: WriteOrigin) {
        let (before, after) = {
            let mut drafts = self.drafts.borrow_mut();
            let before = drafts.get(session_id);
            drafts.record(session_id, data, origin);
            (before, drafts.get(session_id))
        };
        if after == before {
            return;
        }
        // Escape and Enter together are a new line in the prompt.
        let sent = after
            .is_none()
            .then(|| data.contains('\r') && !data.contains("\x1b\r"));
        self.emit(HostEvent::PromptDraft {
            session_id: session_id.to_owned(),
            draft: after,
            sent,
        });
    }

    /// Told at most once in a while. A clock that was set back tells at once.
    fn report_user_input(&self, session_id: &str) {
        let Some(session) = self.session(session_id) else {
            return;
        };
        let now = self.deps.clock.now_ms();
        let last = session.last_user_input_report_at.get();
        if last.is_some_and(|last| (0..USER_INPUT_REPORT_INTERVAL_MS).contains(&(now - last))) {
            return;
        }
        session.last_user_input_report_at.set(Some(now));
        self.emit(HostEvent::UserInput {
            session_id: session_id.to_owned(),
            at: Some(now),
        });
    }

    pub(super) fn clear_draft(&self, session_id: &str) {
        {
            let mut drafts = self.drafts.borrow_mut();
            if drafts.get(session_id).is_none() {
                return;
            }
            drafts.clear(session_id);
        }
        self.emit(HostEvent::PromptDraft {
            session_id: session_id.to_owned(),
            draft: None,
            sent: Some(false),
        });
    }

    /// `postToRenderersShowing(sessionId, message)`. Answers how many windows got it.
    pub(super) fn post_to_renderers_showing(
        &self,
        session_id: &str,
        message: &FromPtyHostPortMessage,
    ) -> usize {
        let showing: Vec<Port> = {
            let (focus, ports) = (self.renderer_focus.borrow(), self.ports.borrow());
            let shows = focus
                .iter()
                .filter(|(_, sessions)| sessions.contains(session_id));
            shows
                .filter_map(|(renderer_id, _)| ports.get(renderer_id).cloned())
                .collect()
        };
        for port in &showing {
            port.post(message);
        }
        showing.len()
    }

    pub(super) fn set_renderer_focus(&self, renderer_id: u64, session_ids: Vec<String>) {
        if session_ids.is_empty() {
            self.renderer_focus.borrow_mut().shift_remove(&renderer_id);
        } else {
            let sessions: HashSet<String> = session_ids.into_iter().collect();
            self.renderer_focus
                .borrow_mut()
                .insert(renderer_id, sessions);
        }
        self.note_attention();
    }

    /// After a change of the windows, of what they show or of their ports.
    fn note_attention(&self) {
        let (focus, ports) = (self.renderer_focus.borrow(), self.ports.borrow());
        let focused = focus.values().flatten().cloned().collect();
        let with_port = focus
            .iter()
            .filter(|(renderer_id, _)| ports.contains_key(*renderer_id));
        let sent = with_port
            .flat_map(|(_, sessions)| sessions)
            .cloned()
            .collect();
        *self.attention.focused.borrow_mut() = focused;
        *self.attention.sent_to_ports.borrow_mut() = sent;
    }

    /// A window that is gone. Its port closes as it is dropped.
    pub(super) fn forget_renderer(&self, renderer_id: u64) {
        self.set_renderer_focus(renderer_id, Vec::new());
        let is_watched = |session_id: &str| self.attention.is_focused(session_id);
        self.history_views.close_unwatched(self, is_watched);
        self.ports.borrow_mut().remove(&renderer_id);
    }
}
