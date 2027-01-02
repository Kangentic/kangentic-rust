//! What one phone is told of one session, from the answer to its question until the session or the link ends.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_protocol::events::event::{ActivityEventPayload, BridgeEvent, TerminalOutput};
use kangentic_protocol::events::payloads::ActivityState as ActivityStateWire;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{
    ActivityReason, ActivityState, Session, SessionEvent, SessionStatus, SessionUsage,
};
use tokio::sync::oneshot;

use super::terminal::{PendingOutput, Seed};
use super::{
    dimensions_wire, grid_size, is_session_resumable, project_of_session, status_wire, stream_key,
    terminal_stream_key,
};
use crate::app::{Asked, PhoneApp};
use crate::handlers::permission_prompt_id::open_prompt_id;
use crate::handlers::send_event::send_event;
use crate::handlers::wire_mappers::{
    activity_reason_wire, session_event_wire, session_usage_wire, spawn_progress_label_wire,
};
use crate::prompt_options_probe::extract_prompt_options;
use crate::session::bridge_session::BridgeSession;
use crate::session::subscription_registry::SubscriptionRegistry;
use crate::transcripts::{ConversationOwner, SyncMode};

const TERMINAL_COALESCE: Duration = Duration::from_millis(16);
/// Up to so much is sent at once: the echo of a key does not wait.
const TERMINAL_IMMEDIATE_FLUSH: usize = 256;
/// The screen can be a moment behind the agent's word that it asks.
const PROMPT_OPTIONS_RETRY: Duration = Duration::from_millis(400);
const USAGE_COALESCE: Duration = Duration::from_millis(2000);
const TRANSCRIPT_COALESCE: Duration = Duration::from_millis(250);

/// The session as the phone was told it.
pub(super) struct Snapshot {
    pub(super) session: Session,
    pub(super) is_resumable: bool,
    pub(super) awaited_prompt_id: Option<String>,
}

#[derive(PartialEq, Clone, Copy)]
struct SentStatus {
    status: SessionStatus,
    resuming: bool,
    is_resumable: bool,
}

struct Ending {
    intentional: bool,
    successor_session_id: Option<String>,
}

const fn is_stopped_idle(reason: Option<&ActivityReason>) -> bool {
    matches!(
        reason,
        Some(ActivityReason::Idle {
            stopped: Some(true),
            ..
        })
    )
}

async fn pause(timers: &Timers, time: Duration) {
    let (sender, over) = oneshot::channel();
    timers.after(time, move || {
        sender.send(()).ok();
    });
    // Without timers there is no app to go on in either.
    over.await.ok();
}

/// A timer that runs at most once at a time.
#[derive(Default)]
struct Coalescing(Cell<Option<TimerId>>);

impl Coalescing {
    fn is_running(&self) -> bool {
        self.0.get().is_some()
    }

    fn stop(&self, timers: &Timers) {
        if let Some(timer) = self.0.take() {
            timers.clear(timer);
        }
    }
}

pub(super) struct StreamFeed {
    app: PhoneApp,
    phone: Rc<BridgeSession>,
    subscriptions: Rc<SubscriptionRegistry>,
    session_id: String,
    task_id: String,
    /// `None` when no project knows the session. Its conversation is not read then. Take it through
    /// [`conversation_owner`](Self::conversation_owner).
    owner: Option<ConversationOwner>,
    /// The agent's own id for the conversation, as the session last had it.
    agent_session_id: RefCell<Option<String>>,
    sync_id: String,
    /// Another session of the task can take its place.
    tracks_successor: bool,
    is_over: Cell<bool>,
    output: RefCell<PendingOutput>,
    output_timer: Coalescing,
    usage: RefCell<Option<SessionUsage>>,
    usage_timer: Coalescing,
    transcript_timer: Coalescing,
    is_reading_transcript: Cell<bool>,
    /// The conversation grew while it was read.
    reads_transcript_again: Cell<bool>,
    preview: RefCell<Option<String>>,
    awaited_prompt_id: RefCell<Option<String>>,
    sent_status: Cell<SentStatus>,
    sent_stopped: Cell<bool>,
    /// Dropped at the end. They hold this feed.
    listening: RefCell<Vec<Subscription>>,
    tap: RefCell<Option<Box<dyn Any>>>,
}

impl StreamFeed {
    /// With a seed, the phone is told what the terminal prints too.
    pub(super) fn start(
        app: &PhoneApp,
        phone: &Rc<BridgeSession>,
        subscriptions: &Rc<SubscriptionRegistry>,
        snapshot: Snapshot,
        seed: Option<Seed>,
    ) -> Asked<()> {
        let Session {
            id: session_id,
            task_id,
            status,
            resuming,
            transient,
            agent_session_id,
            ..
        } = snapshot.session;
        let project_id = project_of_session(app, &session_id)?;
        let owner = project_id.map(|project_id| ConversationOwner {
            project_id,
            session_id: session_id.clone(),
            task_id: Some(task_id.clone()).filter(|id| !id.is_empty()),
            command_terminal: None,
        });
        let reason = app.sessions.activity_reason(&session_id);
        let feed = Rc::new(Self {
            sync_id: app.transcripts.new_sync_id(&session_id),
            app: app.clone(),
            phone: Rc::clone(phone),
            subscriptions: Rc::clone(subscriptions),
            tracks_successor: !task_id.is_empty() && transient != Some(true),
            session_id,
            task_id,
            owner,
            agent_session_id: RefCell::new(agent_session_id),
            is_over: Cell::new(false),
            output: RefCell::new(PendingOutput::after(seed.as_ref().map(|seed| seed.barrier))),
            output_timer: Coalescing::default(),
            usage: RefCell::default(),
            usage_timer: Coalescing::default(),
            transcript_timer: Coalescing::default(),
            is_reading_transcript: Cell::default(),
            reads_transcript_again: Cell::default(),
            preview: RefCell::default(),
            awaited_prompt_id: RefCell::new(snapshot.awaited_prompt_id),
            sent_status: Cell::new(SentStatus {
                status,
                resuming,
                is_resumable: snapshot.is_resumable,
            }),
            sent_stopped: Cell::new(is_stopped_idle(reason.as_ref())),
            listening: RefCell::default(),
            tap: RefCell::default(),
        });
        let wants_terminal = seed.is_some();
        if let Some(seed) = seed {
            feed.tap
                .replace(Some(app.sessions.tap_output(&feed.session_id)));
            feed.listen(&[EventKind::DataTap, EventKind::PtyResize]);
            feed.send_raced(&seed);
        }
        feed.listen(&[
            EventKind::Activity,
            EventKind::ActivityReason,
            EventKind::Usage,
            EventKind::Event,
            EventKind::Exit,
            EventKind::SessionChanged,
            EventKind::SessionRemoved,
        ]);
        let ended = Rc::clone(&feed);
        subscriptions.set(&stream_key(&feed.session_id), move || ended.stop());
        if wants_terminal {
            // The end of an earlier subscription took the mark away.
            subscriptions.set(&terminal_stream_key(&feed.session_id), || {});
        }
        feed.seed_transcript();
        Ok(())
    }

    fn listen(self: &Rc<Self>, kinds: &[EventKind]) {
        for kind in kinds {
            let feed = Rc::clone(self);
            let listening = self
                .app
                .sessions
                .events()
                .on(*kind, move |event| feed.hear(event));
            self.listening.borrow_mut().push(listening);
        }
    }

    fn stop(&self) {
        self.is_over.set(true);
        drop(self.listening.take());
        drop(self.tap.take());
        for timer in [
            &self.output_timer,
            &self.usage_timer,
            &self.transcript_timer,
        ] {
            timer.stop(&self.app.timers);
        }
        self.app.transcripts.release(&self.sync_id);
        self.subscriptions
            .remove(&terminal_stream_key(&self.session_id));
    }

    fn hear(self: &Rc<Self>, event: &ManagerEvent) {
        let is_own = event.first_session_id() == Some(&self.session_id);
        match event {
            ManagerEvent::Exit {
                session_id,
                intentional,
                ..
            } => self.hear_exit(session_id, *intentional),
            ManagerEvent::SessionChanged {
                session_id,
                session,
            } => self.hear_change(session_id, session),
            _ if !is_own => {}
            ManagerEvent::DataTap {
                data, end_offset, ..
            } => self.hear_output(data, *end_offset),
            ManagerEvent::PtyResize { grid, .. } => self.hear_resize(*grid),
            // The original fails on an activity without a reason, so it sends none either.
            ManagerEvent::Activity {
                activity,
                reason: Some(reason),
                ..
            } => {
                let at = self.now();
                self.send_activity(*activity, reason, at);
                self.send_prompt_if_changed(at);
            }
            // Only the mark of a stopped task is worth it. Every other reason comes with an activity.
            ManagerEvent::ActivityReason {
                activity, reason, ..
            } if is_stopped_idle(Some(reason)) != self.sent_stopped.get() => {
                self.send_activity(*activity, reason, self.now());
            }
            ManagerEvent::Usage { usage, .. } => self.hear_usage(usage),
            ManagerEvent::Event { event, .. } => self.hear_event(event),
            ManagerEvent::SessionRemoved { .. } => self.end(Ending {
                intentional: true,
                successor_session_id: None,
            }),
            _ => {}
        }
    }

    fn now(&self) -> f64 {
        self.app.timers.now_ms()
    }

    fn send(&self, event: BridgeEvent) {
        send_event(&self.phone, &*self.app.reports, event);
    }

    fn tell(&self, payload: ActivityEventPayload, at: f64) {
        self.send(BridgeEvent::Activity {
            session_id: self.session_id.clone(),
            task_id: self.task_id.clone(),
            payload,
            at: Some(at),
        });
    }

    // The terminal.

    fn flush_output(&self) {
        self.output_timer.stop(&self.app.timers);
        let data = self.output.borrow_mut().take();
        if let Some(data) = data {
            self.send(BridgeEvent::Terminal {
                session_id: self.session_id.clone(),
                task_id: self.task_id.clone(),
                payload: TerminalOutput { data },
            });
        }
    }

    fn flush_output_soon(self: &Rc<Self>) {
        if self.output_timer.is_running() {
            return;
        }
        let feed = Rc::clone(self);
        let timer = self
            .app
            .timers
            .after(TERMINAL_COALESCE, move || feed.flush_output());
        self.output_timer.0.set(Some(timer));
    }

    fn send_raced(self: &Rc<Self>, seed: &Seed) {
        let is_ending = self.app.sessions.is_ending(&self.session_id);
        let mut output = self.output.borrow_mut();
        for chunk in &seed.raced {
            let fresh = output.raced(chunk);
            if !is_ending {
                output.push(&fresh);
            }
        }
        let has_output = output.length() > 0;
        drop(output);
        if has_output {
            self.flush_output_soon();
        }
    }

    fn hear_output(self: &Rc<Self>, data: &str, end_offset: f64) {
        let fresh = self.output.borrow_mut().live(data, end_offset);
        if fresh.is_empty() || self.app.sessions.is_ending(&self.session_id) {
            return;
        }
        let length = {
            let mut output = self.output.borrow_mut();
            output.push(&fresh);
            output.length()
        };
        if length <= TERMINAL_IMMEDIATE_FLUSH {
            self.flush_output();
        } else {
            self.flush_output_soon();
        }
    }

    fn hear_resize(&self, size: Grid) {
        self.flush_output();
        self.send(BridgeEvent::TerminalResize {
            session_id: self.session_id.clone(),
            task_id: self.task_id.clone(),
            payload: dimensions_wire(size),
        });
    }

    // What the agent does.

    fn send_activity(&self, state: ActivityState, reason: &ActivityReason, at: f64) {
        self.sent_stopped.set(is_stopped_idle(Some(reason)));
        if let Some(state) = ActivityStateWire::from_wire(state.as_str()) {
            let reason = activity_reason_wire(reason);
            self.tell(ActivityEventPayload::Activity { state, reason }, at);
        }
    }

    fn hear_event(self: &Rc<Self>, event: &SessionEvent) {
        let at = self.now();
        let event = session_event_wire(event);
        self.tell(ActivityEventPayload::Event { event }, at);
        self.send_prompt_if_changed(at);
        self.read_transcript_soon();
    }

    fn flush_usage(&self) {
        self.usage_timer.stop(&self.app.timers);
        let usage = self.usage.take().filter(|_| !self.is_over.get());
        if let Some(usage) = usage {
            let usage = session_usage_wire(&usage);
            self.tell(ActivityEventPayload::Usage { usage }, self.now());
        }
    }

    fn hear_usage(self: &Rc<Self>, usage: &SessionUsage) {
        self.usage.replace(Some(usage.clone()));
        if self.usage_timer.is_running() {
            return;
        }
        let feed = Rc::clone(self);
        let timer = self
            .app
            .timers
            .after(USAGE_COALESCE, move || feed.flush_usage());
        self.usage_timer.0.set(Some(timer));
    }

    // What the agent asks.

    fn read_prompt_options(&self) -> LocalBoxFuture<'static, Option<Vec<String>>> {
        let screen = self.app.sessions.screen(&self.session_id);
        let (sessions, session_id) = (Rc::clone(&self.app.sessions), self.session_id.clone());
        async move {
            // The phone shows the question without its answers then.
            let screen = screen.await.ok()?;
            extract_prompt_options(&screen, sessions.size(&session_id).map(grid_size))
        }
        .boxed_local()
    }

    fn still_awaits(&self, prompt_id: &str) -> bool {
        !self.is_over.get() && self.awaited_prompt_id.borrow().as_deref() == Some(prompt_id)
    }

    fn send_prompt_if_changed(self: &Rc<Self>, at: f64) {
        let awaited = open_prompt_id(&*self.app.sessions, &self.session_id);
        if awaited == *self.awaited_prompt_id.borrow() {
            return;
        }
        let before = self.awaited_prompt_id.replace(awaited.clone());
        if let Some(prompt_id) = awaited {
            let (feed, options) = (Rc::clone(self), self.read_prompt_options());
            let asking = async move {
                let mut options = options.await;
                if options.is_none() && feed.still_awaits(&prompt_id) {
                    pause(&feed.app.timers, PROMPT_OPTIONS_RETRY).await;
                    options = feed.read_prompt_options().await;
                }
                if feed.still_awaits(&prompt_id) {
                    let pending = true;
                    feed.tell(
                        ActivityEventPayload::Permission {
                            prompt_id,
                            pending,
                            options,
                        },
                        at,
                    );
                }
            };
            self.app.background.spawn(asking.boxed_local());
        } else if let Some(prompt_id) = before {
            let settled = ActivityEventPayload::Permission {
                prompt_id,
                pending: false,
                options: None,
            };
            self.tell(settled, at);
        }
    }

    // The conversation.

    /// Whose conversation, and where it is now.
    fn conversation_owner(&self) -> Option<ConversationOwner> {
        let (transcripts, sessions) = (&self.app.transcripts, &*self.app.sessions);
        Some(ConversationOwner {
            command_terminal: transcripts.command_terminal(sessions, &self.session_id),
            ..self.owner.clone()?
        })
    }

    /// It is a read like any other, and what comes meanwhile waits for it. A read of the changes that overtook it would
    /// find nothing the phone was sent, and tell the phone to begin again.
    fn seed_transcript(self: &Rc<Self>) {
        let Some(owner) = self.conversation_owner() else {
            return;
        };
        self.is_reading_transcript.set(true);
        let asked = self
            .app
            .transcripts
            .sync(&self.sync_id, owner, SyncMode::Seed);
        let feed = Rc::clone(self);
        let seeding = async move {
            let changes = asked.await;
            if feed.is_over.get() {
                return;
            }
            match changes {
                Ok(changes) => feed.send_preview_if_changed(changes.preview),
                Err(error) => feed
                    .app
                    .reports
                    .failed(&*error, &[("stage", "transcript_seed")]),
            }
            feed.finish_transcript_read();
        };
        self.app.background.spawn(seeding.boxed_local());
    }

    fn finish_transcript_read(self: &Rc<Self>) {
        self.is_reading_transcript.set(false);
        if self.reads_transcript_again.take() {
            self.read_transcript_soon();
        }
    }

    fn read_transcript_soon(self: &Rc<Self>) {
        if self.is_reading_transcript.get() {
            self.reads_transcript_again.set(true);
            return;
        }
        if self.transcript_timer.is_running() {
            return;
        }
        let feed = Rc::clone(self);
        let timer = self.app.timers.after(TRANSCRIPT_COALESCE, move || {
            feed.transcript_timer.0.set(None);
            feed.read_transcript();
        });
        self.transcript_timer.0.set(Some(timer));
    }

    fn read_transcript(self: &Rc<Self>) {
        let Some(owner) = self.conversation_owner().filter(|_| !self.is_over.get()) else {
            return;
        };
        self.is_reading_transcript.set(true);
        let asked = self
            .app
            .transcripts
            .sync(&self.sync_id, owner, SyncMode::Diff);
        let feed = Rc::clone(self);
        let reading = async move {
            let changes = asked.await;
            if feed.is_over.get() {
                return;
            }
            match changes {
                Ok(changes) => {
                    for payload in changes.payloads {
                        feed.send(BridgeEvent::Transcript {
                            session_id: feed.session_id.clone(),
                            task_id: feed.task_id.clone(),
                            payload,
                        });
                    }
                    feed.send_preview_if_changed(changes.preview);
                }
                Err(error) => feed
                    .app
                    .reports
                    .failed(&*error, &[("stage", "transcript_read")]),
            }
            feed.finish_transcript_read();
        };
        self.app.background.spawn(reading.boxed_local());
    }

    fn send_preview_if_changed(&self, text: Option<String>) {
        let Some(text) = text.filter(|text| self.preview.borrow().as_ref() != Some(text)) else {
            return;
        };
        self.preview.replace(Some(text.clone()));
        self.tell(ActivityEventPayload::MessagePreview { text }, self.now());
    }

    // The end.

    fn end(&self, ending: Ending) {
        if self.is_over.get() {
            return;
        }
        self.flush_output();
        self.flush_usage();
        let in_flight = self.app.boards.spawn_progress();
        let label = in_flight.get(&self.task_id);
        self.tell(
            ActivityEventPayload::SessionEnded {
                intentional: ending.intentional,
                spawn_progress_label: label.and_then(|label| spawn_progress_label_wire(label)),
                successor_session_id: ending.successor_session_id,
            },
            self.now(),
        );
        self.subscriptions.remove(&stream_key(&self.session_id));
    }

    fn own_row_is_gone(&self) -> bool {
        self.app.sessions.session(&self.session_id).is_none()
    }

    fn hear_exit(&self, exited: &str, intentional: bool) {
        let ending = |intentional| Ending {
            intentional,
            successor_session_id: None,
        };
        if exited == self.session_id {
            self.end(ending(intentional));
            return;
        }
        let task = self
            .app
            .sessions
            .session(exited)
            .map(|session| session.task_id);
        if self.tracks_successor && task.as_ref() == Some(&self.task_id) && self.own_row_is_gone() {
            self.end(ending(true));
        }
    }

    fn hear_change(self: &Rc<Self>, changed: &str, session: &Session) {
        if changed == self.session_id {
            self.send_status_if_changed(session);
            // After `/clear` the phone drops the old conversation at once, and not with the next message.
            if is_command_terminal_session(session)
                && session.agent_session_id != *self.agent_session_id.borrow()
            {
                self.agent_session_id
                    .replace(session.agent_session_id.clone());
                self.read_transcript_soon();
            }
            return;
        }
        let is_successor = self.tracks_successor
            && session.task_id == self.task_id
            && session.transient != Some(true)
            && self.own_row_is_gone();
        if is_successor {
            let is_there = session.status != SessionStatus::Exited;
            self.end(Ending {
                intentional: true,
                successor_session_id: is_there.then(|| changed.to_owned()),
            });
        }
    }

    fn send_status_if_changed(&self, session: &Session) {
        let current = SentStatus {
            status: session.status,
            resuming: session.resuming,
            is_resumable: is_session_resumable(&self.app, session),
        };
        if current == self.sent_status.replace(current) {
            return;
        }
        let status = ActivityEventPayload::Status {
            status: status_wire(current.status),
            resuming: current.resuming,
            resumable: current.is_resumable,
        };
        self.tell(status, self.now());
    }
}
