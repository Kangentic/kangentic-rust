//! What the terminals print, on its way to the windows, the app, the transcripts and the agent's detectors. All
//! the timers of the core are here too.

use std::convert::Infallible;
use std::rc::{Rc, Weak};
use std::time::Duration;

use kangentic_diagnostics::lag::round_trip_probe::HostRoundTripStage;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::SessionIdScanner;
use kangentic_pty_output::buffer::backpressure::{
    BackpressureController, PauseResume, STALE_PAUSE_CHECK_MS,
};
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_pty_output::buffer::manager::{BufferManager, RepaintWait};
use kangentic_pty_output::buffer::transcript::TranscriptStore;
use kangentic_shared_domain::js;
use kangentic_shared_domain::pty::FromPtyHostPortMessage;
use serde_json::json;
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::agent::{OutputActivity, TerminalAgent};
use super::news::{News, NewsKeeper, trace_entry};
use super::terminals::{Session, SessionPty};
use super::windows::read_into_screen;
use super::{Core, Sessions, Transcripts, precise_sleep};
use crate::lock;
use crate::protocol::HostEvent;

/// `SESSION_ID_SCAN_WINDOW`, in UTF-16 units.
const SESSION_ID_SCAN_WINDOW: usize = 8192;

/// What an output or an activity waits with, so that a busy terminal does not send an event for each chunk.
#[derive(Debug, Default)]
pub(super) struct Coalesced {
    chunks: u64,
    until: Option<i64>,
    was_activity_sent: bool,
    is_activity_pending: bool,
}

/// The terminals that are held up while nobody keeps up with them.
pub(super) struct HeldUp(pub Sessions);

impl HeldUp {
    fn live_pty(&self, session_id: &str) -> Option<Rc<SessionPty>> {
        self.0.borrow().get(session_id)?.live_pty()
    }
}

impl PauseResume for HeldUp {
    fn pause(&mut self, session_id: &str) -> bool {
        let pty = self.live_pty(session_id);
        pty.inspect(|pty| pty.hold(true)).is_some()
    }

    fn resume(&mut self, session_id: &str) {
        if let Some(pty) = self.live_pty(session_id) {
            pty.hold(false);
        }
    }
}

/// Takes each session's text to the project it belongs to.
pub(super) struct TranscriptRoute {
    pub sessions: Sessions,
    pub transcripts: Option<Rc<dyn Transcripts>>,
}

impl TranscriptStore for TranscriptRoute {
    /// The transcripts report their own failures. So `transcript_flush` is never reported from here.
    type Error = Infallible;

    fn project_of(&self, session_id: &str) -> Option<String> {
        let sessions = self.sessions.borrow();
        let session = sessions
            .get(session_id)
            .filter(|session| !session.is_transient)?;
        Some(session.project_id.clone())
    }

    fn open(&mut self, _project_id: &str) -> Result<bool, Infallible> {
        Ok(self.transcripts.is_some())
    }

    fn append(&mut self, project_id: &str, session_id: &str, text: &str) -> Result<(), Infallible> {
        if let Some(transcripts) = &self.transcripts {
            transcripts.append(project_id, session_id, text);
        }
        Ok(())
    }

    fn flush_failed(&mut self, error: &Infallible) {
        match *error {}
    }
}

/// Runs each timer when its time comes, for as long as the core lives.
pub(super) async fn run_timers<G: Grid + 'static>(core: Weak<Core<G>>) {
    while let Some(strong) = core.upgrade() {
        let changed = Rc::clone(&strong.timers_changed);
        let due = strong.next_due();
        drop(strong);
        let has_timer = due.is_some();
        tokio::select! {
            () = changed.notified() => {}
            () = precise_sleep::until(due.unwrap_or_else(Instant::now)), if has_timer => {
                if let Some(core) = core.upgrade() {
                    core.run_due();
                }
            }
        }
    }
}

impl<G: Grid + 'static> Core<G> {
    fn next_due(&self) -> Option<Instant> {
        let windows = self.coalesced.borrow();
        let due_ms = [
            self.buffers.borrow().next_due(),
            self.transcripts.borrow().next_flush_at(),
            self.stale_check_at.get(),
        ]
        .into_iter()
        .chain(windows.values().map(|window| window.until))
        .flatten()
        .min()?;
        let (time_of_day, started) = self.started;
        let after = u64::try_from(due_ms - time_of_day).unwrap_or(0);
        Some(started + Duration::from_millis(after))
    }

    fn run_due(self: &Rc<Self>) {
        let settled = self.with_buffers(|buffers, now| buffers.run_due(now));
        for settle in settled {
            // Whoever waits is woken by the end of its sender.
            self.settles.borrow_mut().remove(&settle);
        }
        let now = self.now();
        self.transcripts.borrow_mut().flush_due(now);
        let is_due = |until: Option<i64>| until.is_some_and(|until| until <= now);
        let windows = self.coalesced.borrow();
        let due = windows.iter().filter(|(_, window)| is_due(window.until));
        let due: Vec<String> = due.map(|(session_id, _)| session_id.clone()).collect();
        drop(windows);
        for session_id in due {
            self.flush_coalesced(&session_id);
        }
        if is_due(self.stale_check_at.get()) {
            self.check_stale_pauses();
        }
    }

    /// Asks something of the buffers, and then does what they told meanwhile.
    pub(super) fn with_buffers<T>(
        &self,
        work: impl FnOnce(&mut BufferManager<G, NewsKeeper>, i64) -> T,
    ) -> T {
        let result = work(&mut self.buffers.borrow_mut(), self.now());
        // News that comes while other news is read waits for its turn.
        if !self.reads_news.replace(true) {
            while let Some((session_id, news)) = self.next_news() {
                self.on_news(&session_id, news);
            }
            self.reads_news.set(false);
        }
        self.timers_changed.notify_one();
        result
    }

    fn next_news(&self) -> Option<(String, News)> {
        self.news.borrow_mut().pop_front()
    }

    fn on_news(&self, session_id: &str, news: News) {
        match news {
            News::Flushed { text, end_offset } => {
                self.on_taken(session_id, &text, end_offset);
                if self.attention.is_focused(session_id) {
                    self.show(session_id, text);
                }
            }
            News::Drained { text, end_offset } => self.on_taken(session_id, &text, end_offset),
            News::AltScreen(in_alt_screen) => {
                if in_alt_screen {
                    self.history_views.note_alt_screen_enter(session_id);
                } else {
                    self.history_views.note_alt_screen_exit(self, session_id);
                }
                self.mirror_alt_screen(session_id);
                self.emit(HostEvent::AltScreen {
                    session_id: session_id.to_owned(),
                    in_alt_screen,
                });
            }
            News::BracketedPaste(bracketed) => self.emit(HostEvent::PasteMode {
                session_id: session_id.to_owned(),
                bracketed,
            }),
            News::Pending(units) => self.note_backlog(session_id, |backpressure, now| {
                backpressure.record_pending(session_id, units, now);
            }),
            News::Trace(event) => {
                let (name, detail) = trace_entry(event);
                self.trace(session_id, name, detail);
            }
            News::FlushTimer {
                planned_ms,
                armed_at,
            } => {
                let waited_ms = armed_at.elapsed().as_secs_f64() * 1_000.0;
                let armed_at_ms = self.deps.probe_clock.elapsed_ms() - waited_ms;
                #[expect(clippy::cast_precision_loss, reason = "a few milliseconds")]
                let planned_ms = planned_ms as f64;
                self.deps
                    .probe
                    .note_flush_timer(session_id, planned_ms, armed_at_ms);
            }
        }
    }

    /// Output that has left the buffer, to a window or with a scrollback answer.
    fn on_taken(&self, session_id: &str, text: &str, end_offset: usize) {
        self.consume_first_output(session_id, text);
        if self.attention.is_tapped(session_id) {
            self.emit(HostEvent::Tap {
                session_id: session_id.to_owned(),
                data: text.to_owned(),
                end_offset: end_offset as u64,
            });
        }
    }

    fn show(&self, session_id: &str, data: String) {
        let probe = &self.deps.probe;
        probe.note_stage(session_id, HostRoundTripStage::Flush, &data);
        let units = js::length(&data);
        let message = FromPtyHostPortMessage::Data {
            session_id: session_id.to_owned(),
            data,
        };
        if self.post_to_renderers_showing(session_id, &message) > 0 {
            self.note_backlog(session_id, |backpressure, now| {
                backpressure.record_emitted(session_id, units, now);
            });
        }
    }

    fn note_backlog(
        &self,
        session_id: &str,
        note: impl FnOnce(&mut BackpressureController<HeldUp>, i64),
    ) {
        let mut backpressure = self.backpressure.borrow_mut();
        let was_paused = backpressure.is_paused(session_id);
        note(&mut backpressure, self.now());
        let is_paused = backpressure.is_paused(session_id);
        drop(backpressure);
        if is_paused && !was_paused {
            let probe = &self.deps.probe;
            probe.note_stage(session_id, HostRoundTripStage::Pause, "");
        }
        if is_paused && self.stale_check_at.get().is_none() && !self.is_shutting_down.get() {
            self.arm_stale_check();
        }
    }

    fn arm_stale_check(&self) {
        let next = self.now().saturating_add_unsigned(STALE_PAUSE_CHECK_MS);
        self.stale_check_at.set(Some(next));
        self.timers_changed.notify_one();
    }

    fn check_stale_pauses(&self) {
        let released = self
            .backpressure
            .borrow_mut()
            .release_stale_pauses(self.now());
        for release in released {
            let (in_flight, idle_ms) = (release.in_flight, release.idle_ms);
            tracing::warn!(
                "[pty-host] session {} paused with {in_flight} chars unacknowledged and no ack for {idle_ms} \
                 ms; resuming it with a raised high water until a renderer acknowledges again",
                short(&release.session_id)
            );
            let detail =
                crate::protocol::object_of(&json!({ "inFlight": in_flight, "idleMs": idle_ms }));
            self.trace(&release.session_id, "backpressure-stale-release", detail);
        }
        if self.backpressure.borrow().has_paused_session() {
            self.arm_stale_check();
        } else {
            self.stale_check_at.set(None);
        }
    }

    pub(super) fn is_in_alt_screen(&self, session_id: &str) -> bool {
        let state = self.buffers.borrow().dimension_state(session_id);
        state.is_some_and(|state| state.in_alt_screen)
    }

    /// Keeps what other threads read up to date.
    pub(super) fn mirror_alt_screen(&self, session_id: &str) {
        let mut mirror = lock(&self.mirror.in_alt_screen);
        if self.is_in_alt_screen(session_id) {
            mirror.insert(session_id.to_owned());
        } else {
            mirror.remove(session_id);
        }
    }

    /// `waitForResizeRepaint(sessionId)`. The wait begins in this call.
    pub(super) fn wait_for_repaint(&self, session_id: &str) -> impl Future<Output = ()> + 'static {
        let wait =
            self.with_buffers(|buffers, now| buffers.wait_for_resize_repaint(session_id, now));
        let woken = match wait {
            RepaintWait::Settled => None,
            RepaintWait::Until(settle) => {
                let (sender, woken) = oneshot::channel();
                self.settles
                    .borrow_mut()
                    .entry(settle)
                    .or_default()
                    .push(sender);
                Some(woken)
            }
        };
        async move {
            if let Some(woken) = woken {
                // The sender ends without a word.
                let _ = woken.await;
            }
        }
    }

    /// `agentFor(session)`
    pub(super) fn agent_for(&self, session: &Session) -> Option<Rc<dyn TerminalAgent>> {
        if let Some(agent) = session.agent.get() {
            return Some(Rc::clone(agent));
        }
        let agent = (self.deps.resolve_agent)(&session.session_id, session.agent_name.as_deref())?;
        Some(Rc::clone(session.agent.get_or_init(|| agent)))
    }

    fn consume_first_output(&self, session_id: &str, data: &str) {
        let session = self.session(session_id);
        let agent = session.as_ref().and_then(|session| self.agent_for(session));
        let detects = agent.map(|agent| move |chunk: &str| agent.detects_first_output(chunk));
        let detects = detects
            .as_ref()
            .map(|detects| detects as &dyn Fn(&str) -> bool);
        let is_first = self
            .first_output
            .borrow_mut()
            .consume(session_id, data, detects);
        if is_first {
            self.emit(HostEvent::FirstOutput {
                session_id: session_id.to_owned(),
                in_alt_screen: self.is_in_alt_screen(session_id),
            });
        }
        let has_agent = session.is_some_and(|session| session.has_agent());
        if has_agent && !self.history_views.is_active(session_id) {
            #[expect(clippy::cast_precision_loss, reason = "a time of day fits a double")]
            let now = self.now() as f64;
            let is_agents = self
                .agent_output
                .borrow_mut()
                .consume(session_id, data, now);
            if is_agents {
                self.emit(HostEvent::AgentOutput {
                    session_id: session_id.to_owned(),
                });
            }
        }
    }

    /// `onPtyData(entry, data)`
    pub(super) fn on_pty_data(&self, pty: &SessionPty, data: &str) {
        let session_id = pty.session_id.as_str();
        let probe = &self.deps.probe;
        probe.note_stage(session_id, HostRoundTripStage::Data, data);
        // The conversation an agent writes out for the find bar is nothing new.
        let is_history_view = self.history_views.is_active(session_id);
        let shown =
            self.with_buffers(|buffers, now| read_into_screen(buffers, session_id, data, now));
        self.show_in_windows(session_id, &shown);
        let Some(session) = self.session(session_id) else {
            return;
        };
        if is_history_view {
            return;
        }
        self.note_output(session_id);
        if !session.is_transient {
            let now = self.now();
            self.transcripts.borrow_mut().on_data(session_id, data, now);
            self.timers_changed.notify_one();
        }
        let Some(agent) = self.agent_for(&session) else {
            return;
        };
        self.look_for_session_id(&session, &*agent, data);
        self.read_stream(&session, &*agent, data);
        if let Some(activity) = agent.output_activity() {
            self.read_activity(&session, &*activity, data);
        }
    }

    fn look_for_session_id(&self, session: &Session, agent: &dyn TerminalAgent, data: &str) {
        if !agent.prints_session_id() || session.is_agent_session_id_known.get() {
            return;
        }
        let captured_id = {
            let mut scanner = session.scanner.borrow_mut();
            let scanner =
                scanner.get_or_insert_with(|| SessionIdScanner::new(SESSION_ID_SCAN_WINDOW));
            let from_output = |text: &str| agent.session_id_from_output(text);
            scanner.scan_chunk(data, from_output, &session.quoted_session_ids.borrow())
        };
        // An empty id is none, as in the original.
        if let Some(captured_id) = captured_id.filter(|id| !id.is_empty()) {
            session.know_agent_session_id();
            self.emit(HostEvent::AgentSessionId {
                session_id: session.session_id.clone(),
                captured_id,
            });
        }
    }

    fn read_stream(&self, session: &Session, agent: &dyn TerminalAgent, data: &str) {
        let (telemetry, new_facts) = {
            let mut parser = session.stream_parser.borrow_mut();
            if parser.is_none() {
                *parser = agent.stream_parser();
            }
            let Some(parser) = parser.as_mut() else {
                return;
            };
            let telemetry = parser.parse_telemetry(data);
            let facts = parser.status_facts();
            let mut sent = session.program_status_sent.borrow_mut();
            let new_facts = facts.filter(|facts| sent.as_ref() != Some(*facts)).cloned();
            if new_facts.is_some() {
                sent.clone_from(&new_facts);
            }
            (telemetry, new_facts)
        };
        let events = Some(telemetry.events).filter(|events| !events.is_empty());
        if telemetry.usage.is_some() || events.is_some() {
            self.emit(HostEvent::StreamTelemetry {
                session_id: session.session_id.clone(),
                usage: telemetry.usage.map(Box::new),
                events,
            });
        }
        if let Some(facts) = new_facts {
            self.emit(HostEvent::ProgramStatus {
                session_id: session.session_id.clone(),
                facts,
            });
        }
    }

    fn read_activity(&self, session: &Session, activity: &dyn OutputActivity, data: &str) {
        let session_id = session.session_id.as_str();
        if activity.detects_idle(data) {
            self.flush_coalesced(session_id);
            self.emit(HostEvent::PtyIdle {
                session_id: session_id.to_owned(),
            });
            return;
        }
        if data.is_empty() {
            return;
        }
        #[expect(clippy::cast_precision_loss, reason = "a time of day fits a double")]
        let now = self.now() as f64;
        let state = session.activity.get();
        let mut resizes = self.resizes.borrow_mut();
        let is_work = resizes.should_notify_on_data(session_id, data, state, now);
        drop(resizes);
        if is_work {
            self.note_activity(session_id);
        }
    }

    /// Opens the session's window unless one is open. Says whether it did.
    fn open_window(&self, window: &mut Coalesced) -> bool {
        if window.until.is_some() {
            return false;
        }
        let wait = i64::try_from(self.deps.coalesce.as_millis()).unwrap_or(i64::MAX);
        window.until = Some(self.now().saturating_add(wait));
        self.timers_changed.notify_one();
        true
    }

    /// The first output of a window is told at once, and the others together at its end.
    fn note_output(&self, session_id: &str) {
        let tells = self.deps.coalesce.is_zero() || {
            let mut windows = self.coalesced.borrow_mut();
            let window = windows.entry(session_id.to_owned()).or_default();
            let opened = self.open_window(window);
            window.chunks += u64::from(!opened);
            opened
        };
        if tells {
            self.emit(HostEvent::OutputSeen {
                session_id: session_id.to_owned(),
                chunks: 1,
            });
        }
    }

    fn note_activity(&self, session_id: &str) {
        let tells = self.deps.coalesce.is_zero() || {
            let mut windows = self.coalesced.borrow_mut();
            let window = windows.entry(session_id.to_owned()).or_default();
            self.open_window(window);
            let was_sent = std::mem::replace(&mut window.was_activity_sent, true);
            window.is_activity_pending |= was_sent;
            !was_sent
        };
        if tells {
            self.emit(HostEvent::PtyData {
                session_id: session_id.to_owned(),
            });
        }
    }

    pub(super) fn flush_coalesced(&self, session_id: &str) {
        let Some(window) = self
            .coalesced
            .borrow_mut()
            .get_mut(session_id)
            .map(std::mem::take)
        else {
            return;
        };
        if window.chunks > 0 {
            self.emit(HostEvent::OutputSeen {
                session_id: session_id.to_owned(),
                chunks: window.chunks,
            });
        }
        if window.is_activity_pending {
            self.emit(HostEvent::PtyData {
                session_id: session_id.to_owned(),
            });
        }
    }
}

/// The start of a session's id, for the log.
pub(super) fn short(session_id: &str) -> &str {
    js::first_units(session_id, 8)
}
