//! `pty-host-client.ts`: the terminals of the host, as the app uses them.
//!
//! [`PtyHostClient`] has the sessions and stays on one thread. [`HostPrograms`](programs::HostPrograms) has what
//! runs beside them, for any thread. Both reach the host through one [`HostTransport`](transport::HostTransport).

pub mod in_process;
pub mod programs;
pub mod remote_pty;
pub mod transport;

#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, LocalBoxFuture, Shared};
use indexmap::IndexMap;
use kangentic_agent_common::clock::Clock;
use kangentic_pty_lifecycle::pty_handle::{PtyDisposable, PtyHandle, PtyId};
use kangentic_pty_lifecycle::session_host::{PtyExit, SessionHost, SpawnParams};
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_lifecycle::spawn::start_error::{
    self, HostRequestCause, SpawnFailure, StartError,
};
use kangentic_remote_link::Later;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::LINK_REQUEST_TIMEOUT;
use kangentic_remote_link::link::host_request_unanswered::{
    HostRequestWait, note_host_request_wait,
};
use kangentic_remote_link::protocol::messages::{RemoteHostRequest, RemoteSessionRoute};
use kangentic_shared_domain::pty::{PTY_HOST_LOST_EXIT_CODE, ScrollbackInvokeResult};
use kangentic_shared_types::{HistoryViewOpenResult, Number};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

use self::programs::{HostPrograms, stop_lost_tree};
use self::remote_pty::{NewPty, RemotePty};
use self::transport::{
    HostAnswer, HostLifecycle, HostTransport, LateEnd, REMOTE_ANSWER_GRACE, RequestOptions,
    read_answer,
};
use crate::core::handle::message_of;
use crate::host_link::handover::LastNumbers;
use crate::protocol::{self, HostCommand, HostEvent, HostRequest, SeedFrame, SpawnAnswer};
use crate::request_errors::{HostRequestError, LateAnswer, LateOutcome, TimeoutFacts};

/// `SPAWN_REQUEST_TIMEOUT_MS`: how long a terminal on this computer may take to start.
pub const SPAWN_REQUEST_TIMEOUT: Duration = Duration::from_millis(15_000);
/// How long the host may take to say its last word to this app.
const HANDOVER_BEGINS_WITHIN: Duration = Duration::from_secs(2);
/// How long the app waits for a session on an SSH host.
const REMOTE_REQUEST_TIMEOUT: Duration = LINK_REQUEST_TIMEOUT.saturating_add(REMOTE_ANSWER_GRACE);
/// `LATE_SPAWN_ANSWER_BOUND_MS`: how long an answer that comes too late is still waited for, for the report.
pub const LATE_SPAWN_ANSWER_BOUND: Duration = Duration::from_millis(60_000);

/// What the reports say of a timeout. `ptyHostRequestTags` and `settledPtyHostTimeoutTags` of
/// `src/main/pty/agent-launch-report.ts` do it, which this crate does not have.
pub type DescribeTimeout = Rc<dyn Fn(Arc<TimeoutFacts>) -> Rc<dyn start_error::TimeoutFacts>>;

/// `PtyHostLifecycleHandler`
pub trait SessionsLifecycle {
    /// These sessions ended because their host did.
    fn host_lost(&self, session_ids: Vec<String>);
    fn host_restarted(&self);
}

/// What came from the transport, in the order it came.
enum News {
    Event(HostEvent),
    Spawned {
        pty_id: u64,
        answer: HostAnswer,
    },
    /// The answer to [`PtyHostClient::begin_handover`]. Nothing comes after it.
    HeardAll(
        Result<(), HostRequestError>,
        oneshot::Sender<Result<(), HostRequestError>>,
    ),
    HostDown,
    HostRestarted,
}

/// A terminal the host was asked for.
struct Starting {
    new: NewPty,
    sent_at_ms: i64,
    late_answer: Shared<BoxFuture<'static, LateAnswer>>,
    done: oneshot::Sender<Result<Rc<RemotePty>, SpawnFailure>>,
}

type EventHandler = Rc<dyn Fn(HostEvent)>;
type ExitListener = Box<dyn FnOnce(PtyExit)>;
/// Each with the number it was set under.
type ExitListeners = Rc<RefCell<HashMap<u64, (u64, ExitListener)>>>;

/// How much of a session's output is asked for, and how long it may take.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RawScrollbackOptions {
    pub timeout: Option<Duration>,
    pub tail_chars: Option<Number>,
    /// Without what the session before it had printed.
    pub own_output_only: bool,
}

/// The size of a session an SSH host kept running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptedSession {
    pub session_id: String,
    pub columns: u32,
    pub rows: u32,
}

/// A terminal on this computer that the host kept running while no app was there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptTerminal {
    pub pty_id: u64,
    pub session_id: String,
    pub pid: u32,
    pub columns: u32,
    pub rows: u32,
}

struct HeldTerminal {
    pty: Rc<RemotePty>,
    /// What the host has told of it since, for the session once it is there.
    told: Vec<HostEvent>,
}

/// `PtyHostClient`
pub struct PtyHostClient {
    transport: Arc<dyn HostTransport>,
    programs: Arc<HostPrograms>,
    clock: Arc<dyn Clock>,
    describe_timeout: DescribeTimeout,
    news: mpsc::UnboundedSender<News>,
    starting: RefCell<HashMap<u64, Starting>>,
    /// The terminals that run, in the order they started.
    ptys: RefCell<IndexMap<u64, Rc<RemotePty>>>,
    exit_listeners: ExitListeners,
    exit_listeners_set: Cell<u64>,
    /// Terminals that ended before anybody could wait for it. A program can end before the code that started it
    /// goes on, which the original's event loop does not let happen.
    unheard_exits: RefCell<HashMap<u64, (Weak<RemotePty>, PtyExit)>>,
    /// Terminals of another app that no session has taken over yet, by session.
    held: RefCell<IndexMap<String, HeldTerminal>>,
    event_handler: RefCell<Option<EventHandler>>,
    lifecycle_handler: RefCell<Option<Rc<dyn SessionsLifecycle>>>,
}

/// Hears the transport, on whatever thread it speaks.
struct Ears {
    programs: Arc<HostPrograms>,
    news: mpsc::UnboundedSender<News>,
}

impl Ears {
    fn pass_on(&self, news: News) {
        // It cannot be sent once the client is gone.
        let _ = self.news.send(news);
    }
}

impl HostLifecycle for Ears {
    fn host_down(&self, losses: u64) {
        self.programs.host_lost(losses);
        self.pass_on(News::HostDown);
    }

    fn host_up(&self, is_restart: bool) {
        if is_restart {
            self.pass_on(News::HostRestarted);
        }
    }
}

impl PtyHostClient {
    /// Call it on a tokio `LocalSet`, where everything the client tells is told.
    #[must_use]
    pub fn new(
        transport: Arc<dyn HostTransport>,
        clock: Arc<dyn Clock>,
        describe_timeout: DescribeTimeout,
    ) -> Rc<Self> {
        let programs = Arc::new(HostPrograms::new(Arc::clone(&transport)));
        let (news, mut heard) = mpsc::unbounded_channel();
        let client = Rc::new(Self {
            transport: Arc::clone(&transport),
            programs: Arc::clone(&programs),
            clock,
            describe_timeout,
            news: news.clone(),
            starting: RefCell::default(),
            ptys: RefCell::default(),
            exit_listeners: Rc::default(),
            exit_listeners_set: Cell::new(0),
            unheard_exits: RefCell::default(),
            held: RefCell::default(),
            event_handler: RefCell::default(),
            lifecycle_handler: RefCell::default(),
        });
        let weak = Rc::downgrade(&client);
        tokio::task::spawn_local(async move {
            while let Some(news) = heard.recv().await {
                let Some(client) = weak.upgrade() else { break };
                survive(|| client.hear(news));
            }
        });

        let ears = Arc::new(Ears { programs, news });
        let listener = Arc::clone(&ears);
        transport.set_event_listener(Arc::new(move |event| {
            if let Some(event) = listener.programs.hear(event) {
                listener.pass_on(News::Event(event));
            }
        }));
        transport.set_lifecycle_listener(ears);
        client
    }

    /// For the questions that are about no session.
    #[must_use]
    pub const fn transport(&self) -> &Arc<dyn HostTransport> {
        &self.transport
    }

    #[must_use]
    pub const fn programs(&self) -> &Arc<HostPrograms> {
        &self.programs
    }

    /// Hears every event but the ends of terminals and what is about programs. The last one set is the only one.
    pub fn set_event_handler(&self, handler: impl Fn(HostEvent) + 'static) {
        *self.event_handler.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_lifecycle_handler(&self, handler: Rc<dyn SessionsLifecycle>) {
        *self.lifecycle_handler.borrow_mut() = Some(handler);
    }

    pub fn post(&self, command: HostCommand) {
        self.transport.post(command);
    }

    /// `liveRemotePtys(hostId)`
    #[must_use]
    pub fn live_remote_ptys(&self, host_id: &str) -> Vec<RemoteSessionRoute> {
        let live = self.live_remote_ptys_of(host_id).into_iter();
        live.map(|pty| RemoteSessionRoute {
            session_id: pty.session_id().to_owned(),
            pty_id: pty.pty_id().0,
        })
        .collect()
    }

    /// `liveRemoteHandles(hostId)`: the terminals themselves, which say whether and when they were asked to end.
    #[must_use]
    pub fn live_remote_ptys_of(&self, host_id: &str) -> Vec<Rc<RemotePty>> {
        self.ptys_that(|pty| pty.host_id() == Some(host_id) && !pty.has_exited())
    }

    /// `hasLiveRemotePty(sessionId)`: the session's terminal is on an SSH host and was not told to have exited.
    #[must_use]
    pub fn has_live_remote_pty(&self, session_id: &str) -> bool {
        self.ptys.borrow().values().any(|pty| {
            pty.host_id().is_some() && pty.session_id() == session_id && !pty.has_exited()
        })
    }

    /// `settleGoneRemoteHandle(handle, exitCode)`: ends a terminal that its host says is gone, as its own exit would.
    /// A host that lost its id over a restart tells no exit, and the terminal would count as alive until the app
    /// quits, which holds an update of the host's program. An exit that still comes finds nothing.
    pub fn settle_gone_remote_pty(&self, pty: &Rc<RemotePty>, exit_code: Option<i64>) {
        let Some((pty, listener)) = self.take_pty(Rc::clone(pty)) else {
            return;
        };
        pty.mark_exited();
        let exit = PtyExit {
            exit_code: exit_code.unwrap_or_else(|| PTY_HOST_LOST_EXIT_CODE.into()),
            signal: None,
        };
        self.tell_exit(Some(&pty), listener, exit);
    }

    /// `adoptRemoteSessions(hostId, sessions)`: takes back sessions the host kept running. A session it did not
    /// give back is there with `None`.
    ///
    /// # Errors
    /// When the host did not answer, or refused.
    pub async fn adopt_remote_sessions(
        &self,
        host_id: &str,
        sessions: &[AdoptedSession],
    ) -> Result<IndexMap<String, Option<Rc<RemotePty>>>, HostRequestError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Adopted {
            session_id: String,
            rejoined: bool,
        }

        // They have to be known before the first of their events comes.
        let made: Vec<_> = sessions
            .iter()
            .map(|session| self.adopted(host_id, session))
            .collect();
        let routes = made.iter().map(|pty| RemoteSessionRoute {
            session_id: pty.session_id().to_owned(),
            pty_id: pty.pty_id().0,
        });
        let request = HostRequest::Remote(Box::new(RemoteHostRequest::Adopt {
            host_id: host_id.to_owned(),
            sessions: routes.collect(),
        }));
        let options = RequestOptions::within(2 * LINK_REQUEST_TIMEOUT + REMOTE_ANSWER_GRACE);
        let answer = self.transport.ask::<Vec<Adopted>>(request, options).await;

        let adopted = answer.as_deref().unwrap_or_default();
        let mut result = IndexMap::new();
        for pty in made {
            let session_id = pty.session_id().to_owned();
            let is_back = adopted
                .iter()
                .find(|outcome| outcome.session_id == session_id)
                .is_some_and(|outcome| outcome.rejoined);
            if !is_back {
                self.ptys.borrow_mut().shift_remove(&pty.pty_id().0);
            }
            result.insert(session_id, is_back.then_some(pty));
        }
        answer.map(|_| result)
    }

    fn adopted(&self, host_id: &str, session: &AdoptedSession) -> Rc<RemotePty> {
        let new = NewPty {
            pty_id: self.programs.new_pty_id(),
            session_id: session.session_id.clone(),
            host_id: Some(host_id.to_owned()),
            columns: session.columns,
            rows: session.rows,
        };
        self.add(new, None)
    }

    /// Knows the terminals that the host kept for another app. Each is held until its session is taken over, also when it
    /// ends before. Call it before the host tells anything of them.
    pub fn hold_kept(&self, last: LastNumbers, terminals: Vec<KeptTerminal>) {
        self.programs.count_from(last);
        for terminal in terminals {
            let new = NewPty {
                pty_id: terminal.pty_id,
                session_id: terminal.session_id.clone(),
                host_id: None,
                columns: terminal.columns,
                rows: terminal.rows,
            };
            let held = HeldTerminal {
                pty: self.add(new, Some(terminal.pid)),
                told: Vec::new(),
            };
            self.held.borrow_mut().insert(terminal.session_id, held);
        }
    }

    /// The terminal that is held for this session.
    #[must_use]
    pub fn held_terminal(&self, session_id: &str) -> Option<Rc<RemotePty>> {
        let held = self.held.borrow();
        held.get(session_id).map(|held| Rc::clone(&held.pty))
    }

    /// The session has its terminal now. Gives what the host told of it meanwhile, in order.
    pub fn release_held(&self, session_id: &str) -> Vec<HostEvent> {
        let held = self.held.borrow_mut().shift_remove(session_id);
        held.map(|held| held.told).unwrap_or_default()
    }

    /// Keeps an event of a terminal that is held, and gives back any other.
    fn keep_for_held(&self, event: HostEvent) -> Option<HostEvent> {
        let mut held = self.held.borrow_mut();
        let Some(terminal) = event.session_id().and_then(|id| held.get_mut(id)) else {
            return Some(event);
        };
        // A busy terminal tells these all the time, and only the last one counts.
        if matches!(
            event,
            HostEvent::OutputSeen { .. } | HostEvent::PtyData { .. }
        ) {
            let kind = std::mem::discriminant(&event);
            terminal
                .told
                .retain(|told| std::mem::discriminant(told) != kind);
        }
        terminal.told.push(event);
        None
    }

    fn add(&self, new: NewPty, pid: Option<u32>) -> Rc<RemotePty> {
        let pty_id = new.pty_id;
        let pty = Rc::new(RemotePty::new(
            new,
            pid,
            Arc::clone(&self.transport),
            Arc::clone(&self.clock),
        ));
        self.ptys.borrow_mut().insert(pty_id, Rc::clone(&pty));
        pty
    }

    /// `forgetRemoteHandle(handle)`
    pub fn forget_remote_pty(&self, pty_id: PtyId) {
        self.ptys.borrow_mut().shift_remove(&pty_id.0);
        self.exit_listeners.borrow_mut().remove(&pty_id.0);
        self.unheard_exits.borrow_mut().remove(&pty_id.0);
    }

    /// `spawn(params)`. The host is asked at once.
    #[must_use]
    pub fn start(
        &self,
        params: SpawnParams,
    ) -> LocalBoxFuture<'static, Result<Rc<RemotePty>, SpawnFailure>> {
        let pty_id = self.programs.new_pty_id();
        let sent_at_ms = self.clock.now_ms();
        let timeout = if params.host_id.is_none() {
            SPAWN_REQUEST_TIMEOUT
        } else {
            REMOTE_REQUEST_TIMEOUT
        };
        let (late, late_answer) = oneshot::channel();
        let clock = Arc::clone(&self.clock);
        let options = RequestOptions {
            on_late: Some(Box::new(move |end| {
                let after_ms = clock.now_ms() - sent_at_ms;
                let (outcome, answered_after_ms) = match end {
                    LateEnd::Answered(_) => (LateOutcome::Late, Some(after_ms)),
                    LateEnd::Failed => (LateOutcome::LateError, Some(after_ms)),
                    LateEnd::Lost => (LateOutcome::HostExited, None),
                };
                // Nobody waits for it any more once its bound has passed.
                let _ = late.send(LateAnswer {
                    outcome,
                    answered_after_ms,
                });
            })),
            ..RequestOptions::within(timeout)
        };
        let (done, started) = oneshot::channel();
        let starting = Starting {
            new: NewPty {
                pty_id,
                session_id: params.session_id.clone(),
                host_id: params.host_id.clone(),
                columns: params.grid.cols,
                rows: params.grid.rows,
            },
            sent_at_ms,
            late_answer: late_spawn_answer(late_answer).boxed().shared(),
            done,
        };
        self.starting.borrow_mut().insert(pty_id, starting);

        let request = HostRequest::Spawn(Box::new(host_params(pty_id, sent_at_ms, params)));
        let news = self.news.clone();
        let take = move |answer| {
            // It cannot be sent once the client is gone.
            let _ = news.send(News::Spawned { pty_id, answer });
        };
        self.transport.request(request, options, Box::new(take));
        Box::pin(async move { started.await.unwrap_or_else(|_| Err(client_gone())) })
    }

    /// `beginHandover`: done once this app has heard all that the host will ever tell it.
    #[must_use]
    pub fn begin_handover(&self) -> LocalBoxFuture<'static, Result<(), HostRequestError>> {
        let (done, heard_all) = oneshot::channel();
        let news = self.news.clone();
        let take = move |answer: HostAnswer| {
            // It cannot be sent once the client is gone.
            let _ = news.send(News::HeardAll(answer.map(|_| ()), done));
        };
        self.transport.request(
            HostRequest::BeginHandover {},
            RequestOptions::within(HANDOVER_BEGINS_WITHIN),
            Box::new(take),
        );
        Box::pin(async move {
            heard_all
                .await
                .unwrap_or_else(|_| Err(HostRequestError::exited()))
        })
    }

    fn on_spawned(&self, pty_id: u64, answer: HostAnswer) {
        let Some(starting) = self.starting.borrow_mut().remove(&pty_id) else {
            return;
        };
        let Starting {
            new,
            sent_at_ms,
            late_answer,
            done,
        } = starting;
        let started = match answer.and_then(read_answer::<SpawnAnswer>) {
            Ok(answer) => answer
                .0
                .map(|started| self.add(new, Some(started.pid)))
                .map_err(|refusal| SpawnFailure {
                    error: refusal.error.0.into(),
                    previous_scrollback: refusal.previous_scrollback,
                }),
            Err(error) => {
                let failure = self.unanswered_spawn(&error, sent_at_ms, late_answer);
                // The host may still start it.
                self.post(HostCommand::Kill { pty_id });
                Err(failure)
            }
        };
        // It cannot be sent once nobody waits any more.
        let _ = done.send(started);
    }

    fn unanswered_spawn(
        &self,
        error: &HostRequestError,
        sent_at_ms: i64,
        late_answer: Shared<BoxFuture<'static, LateAnswer>>,
    ) -> SpawnFailure {
        let mut remote_error = RemoteError::from(error);
        let wait = HostRequestWait {
            method: "spawn".to_owned(),
            waited_ms: (self.clock.now_ms() - sent_at_ms) as f64,
            link_state: None,
            host_gap: None,
            host_took_request: None,
        };
        note_host_request_wait(&mut remote_error, wait);
        let host_request = match error {
            HostRequestError::Timeout { facts, .. } => {
                let described = facts.as_ref().map(|facts| {
                    // The time of a late answer counts whether or not a report asks for it.
                    tokio::task::spawn_local(late_answer.clone());
                    (self.describe_timeout)(Arc::new(TimeoutFacts {
                        late_answer: Some(late_answer),
                        ..TimeoutFacts::clone(facts)
                    }))
                });
                Some(HostRequestCause::Timeout(described))
            }
            HostRequestError::Exited(_) => Some(HostRequestCause::Exited),
            HostRequestError::Refused(_) => None,
        };
        SpawnFailure {
            error: StartError {
                host_request,
                ..remote_error.into()
            },
            previous_scrollback: String::new(),
        }
    }

    /// How long a question about a terminal may take. `None` for the transport's own time.
    fn wait_for(&self, is_asked_about: impl Fn(&RemotePty) -> bool) -> RequestOptions {
        let ptys = self.ptys.borrow();
        let is_remote = ptys
            .values()
            .any(|pty| pty.host_id().is_some() && is_asked_about(pty));
        RequestOptions {
            timeout: is_remote.then_some(REMOTE_REQUEST_TIMEOUT),
            ..RequestOptions::default()
        }
    }

    fn session_wait(&self, session_id: &str) -> RequestOptions {
        self.wait_for(|pty| pty.session_id() == session_id)
    }

    /// `getScrollback(sessionId, settle)`
    #[must_use]
    pub fn scrollback(
        &self,
        session_id: &str,
        settle: bool,
    ) -> Later<Result<String, HostRequestError>> {
        let request = HostRequest::GetScrollback {
            session_id: session_id.to_owned(),
            settle,
        };
        self.transport.ask(request, self.session_wait(session_id))
    }

    /// `getScrollbackForRenderer(sessionId, settle, rendererId, requestId)`
    #[must_use]
    pub fn scrollback_for_renderer(
        &self,
        session_id: &str,
        settle: bool,
        renderer_id: u64,
        request_id: u64,
    ) -> Later<Result<ScrollbackInvokeResult, HostRequestError>> {
        let request = HostRequest::GetScrollbackForRenderer {
            session_id: session_id.to_owned(),
            settle,
            renderer_id,
            request_id,
        };
        self.transport.ask(request, self.session_wait(session_id))
    }

    /// `drainWrites(ptyId)`: done once all that waited is written.
    #[must_use]
    pub fn drain_writes(&self, pty_id: PtyId) -> Later<Result<bool, HostRequestError>> {
        let options = self.wait_for(|pty| pty.pty_id() == pty_id);
        self.transport
            .ask(HostRequest::DrainWrites { pty_id: pty_id.0 }, options)
    }

    /// `getPromptDraft(sessionId)`
    #[must_use]
    pub fn prompt_draft(
        &self,
        session_id: &str,
    ) -> Later<Result<Option<String>, HostRequestError>> {
        let request = HostRequest::GetPromptDraft {
            session_id: session_id.to_owned(),
        };
        self.transport.ask(request, self.session_wait(session_id))
    }

    /// `getSerializedFrame(sessionId, settle)`
    #[must_use]
    pub fn serialized_frame(
        &self,
        session_id: &str,
        settle: bool,
    ) -> Later<Result<String, HostRequestError>> {
        let request = HostRequest::GetSerializedFrame {
            session_id: session_id.to_owned(),
            settle,
        };
        self.transport.ask(request, self.session_wait(session_id))
    }

    /// `getSeedFrame(sessionId, settle, scrollbackLines)`. The host has a depth of its own for `None`.
    #[must_use]
    pub fn seed_frame(
        &self,
        session_id: &str,
        settle: bool,
        scrollback_lines: Option<u32>,
    ) -> Later<Result<SeedFrame, HostRequestError>> {
        let request = HostRequest::GetSeedFrame {
            session_id: session_id.to_owned(),
            settle,
            scrollback_lines,
        };
        self.transport.ask(request, self.session_wait(session_id))
    }

    /// `getRawScrollback(sessionId, options)`
    #[must_use]
    pub fn raw_output(
        &self,
        session_id: &str,
        options: RawScrollbackOptions,
    ) -> Later<Result<String, HostRequestError>> {
        let request = HostRequest::GetRawScrollback {
            session_id: session_id.to_owned(),
            own_output_only: options.own_output_only.then_some(true),
            tail_chars: options.tail_chars,
        };
        let wait = match options.timeout {
            Some(timeout) => RequestOptions::within(timeout),
            None => self.session_wait(session_id),
        };
        self.transport.ask(request, wait)
    }

    /// `getOwnRawOutput(sessionId)`: without what the session before it had printed.
    #[must_use]
    pub fn own_raw_output(&self, session_id: &str) -> Later<Result<String, HostRequestError>> {
        let options = RawScrollbackOptions {
            own_output_only: true,
            ..RawScrollbackOptions::default()
        };
        self.raw_output(session_id, options)
    }

    /// `getOutputPeek(sessionId)`
    #[must_use]
    pub fn output_peek(&self, session_id: &str) -> Later<Result<Vec<String>, HostRequestError>> {
        let request = HostRequest::GetOutputPeek {
            session_id: session_id.to_owned(),
        };
        self.transport.ask(request, self.session_wait(session_id))
    }

    /// `openHistoryView(sessionId)`
    #[must_use]
    pub fn open_history_view(
        &self,
        session_id: &str,
    ) -> Later<Result<HistoryViewOpenResult, HostRequestError>> {
        let request = HostRequest::OpenHistoryView {
            session_id: session_id.to_owned(),
        };
        self.transport.ask(request, self.session_wait(session_id))
    }

    fn hear(&self, news: News) {
        match news {
            News::Spawned { pty_id, answer } => self.on_spawned(pty_id, answer),
            News::HeardAll(answer, done) => {
                // It cannot be sent once nobody waits any more.
                let _ = done.send(answer);
            }
            News::HostDown => self.on_host_lost(),
            News::HostRestarted => {
                if let Some(handler) = self.lifecycle() {
                    handler.host_restarted();
                }
            }
            News::Event(HostEvent::Exit {
                pty_id,
                exit_code,
                signal,
                ..
            }) => {
                let pty = self.ptys.borrow_mut().shift_remove(&pty_id);
                let listener = self.take_listener(pty_id);
                if let Some(pty) = &pty {
                    pty.mark_exited();
                }
                self.tell_exit(pty.as_ref(), listener, PtyExit { exit_code, signal });
            }
            News::Event(event) => {
                if let HostEvent::RemoteSessions { lost, .. } = &event {
                    self.end_lost_remote_sessions(lost);
                }
                let Some(event) = self.keep_for_held(event) else {
                    return;
                };
                let handler = self.event_handler.borrow().clone();
                if let Some(handler) = handler {
                    handler(event);
                }
            }
        }
    }

    fn lifecycle(&self) -> Option<Rc<dyn SessionsLifecycle>> {
        self.lifecycle_handler.borrow().clone()
    }

    fn take_listener(&self, pty_id: u64) -> Option<ExitListener> {
        let set = self.exit_listeners.borrow_mut().remove(&pty_id);
        set.map(|(_, listener)| listener)
    }

    fn tell_exit(
        &self,
        pty: Option<&Rc<RemotePty>>,
        listener: Option<ExitListener>,
        exit: PtyExit,
    ) {
        if let Some(listener) = listener {
            survive(|| listener(exit));
        } else if let Some(pty) = pty.filter(|pty| !pty.was_awaited.get()) {
            let mut unheard = self.unheard_exits.borrow_mut();
            unheard.retain(|_, (pty, _)| pty.strong_count() > 0);
            unheard.insert(pty.pty_id().0, (Rc::downgrade(pty), exit));
        }
    }

    /// The terminals of which this is true, in the order they started.
    fn ptys_that(&self, is_one: impl Fn(&RemotePty) -> bool) -> Vec<Rc<RemotePty>> {
        let ptys = self.ptys.borrow();
        ptys.values().filter(|pty| is_one(pty)).cloned().collect()
    }

    /// Takes a terminal out, with who waits for it. `None` when it is out already.
    fn take_pty(&self, pty: Rc<RemotePty>) -> Option<(Rc<RemotePty>, Option<ExitListener>)> {
        let pty_id = pty.pty_id().0;
        self.ptys.borrow_mut().shift_remove(&pty_id)?;
        let listener = self.take_listener(pty_id);
        Some((pty, listener))
    }

    /// Ends each of them as lost, and gives their sessions.
    fn end_lost(
        &self,
        ptys: impl IntoIterator<Item = (Rc<RemotePty>, Option<ExitListener>)>,
    ) -> Vec<String> {
        let mut session_ids = Vec::new();
        for (pty, listener) in ptys {
            if let Some(pid) = pty.pid() {
                stop_lost_tree(&*self.transport, pid);
            }
            pty.mark_exited();
            if !pty.session_id().is_empty() {
                session_ids.push(pty.session_id().to_owned());
            }
            let exit = PtyExit {
                exit_code: PTY_HOST_LOST_EXIT_CODE.into(),
                signal: None,
            };
            self.tell_exit(Some(&pty), listener, exit);
        }
        session_ids
    }

    /// `reportHostLost()`, for the sessions. A terminal on an SSH host goes on without the local host.
    fn on_host_lost(&self) {
        let ending = self.ptys_that(|pty| pty.pid().is_some()).into_iter();
        // All are out before the first is told, as in the original.
        let taken: Vec<_> = ending.filter_map(|pty| self.take_pty(pty)).collect();
        let session_ids = self.end_lost(taken);
        if let Some(handler) = self.lifecycle() {
            handler.host_lost(session_ids);
        }
    }

    /// `endLostRemoteSessions(lostSessionIds)`
    fn end_lost_remote_sessions(&self, lost: &[String]) {
        let lost: HashSet<&str> = lost.iter().map(String::as_str).collect();
        let is_lost = |pty: &RemotePty| pty.pid().is_none() && lost.contains(pty.session_id());
        // One after the other here, so what hears of the first can still change who waits for the next.
        let ending = self.ptys_that(is_lost).into_iter();
        let session_ids = self.end_lost(ending.filter_map(|pty| self.take_pty(pty)));
        if !session_ids.is_empty()
            && let Some(handler) = self.lifecycle()
        {
            handler.host_lost(session_ids);
        }
    }
}

impl SessionHost for PtyHostClient {
    fn spawn(
        &self,
        params: SpawnParams,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn PtyHandle>, SpawnFailure>> {
        let started = self.start(params);
        Box::pin(async move { started.await.map(|pty| pty as Rc<dyn PtyHandle>) })
    }

    fn on_pty_exit(&self, pty_id: PtyId, listener: ExitListener) -> PtyDisposable {
        let pty_id = pty_id.0;
        let number = self.exit_listeners_set.get();
        self.exit_listeners_set.set(number + 1);
        self.exit_listeners
            .borrow_mut()
            .insert(pty_id, (number, listener));
        if let Some(pty) = self.ptys.borrow().get(&pty_id) {
            pty.was_awaited.set(true);
        }
        let take_own = move |listeners: &ExitListeners| {
            let mut listeners = listeners.borrow_mut();
            let is_own = listeners
                .get(&pty_id)
                .is_some_and(|(set, _)| *set == number);
            if is_own {
                listeners.remove(&pty_id)
            } else {
                None
            }
        };
        if let Some((_, exit)) = self.unheard_exits.borrow_mut().remove(&pty_id) {
            let listeners = Rc::clone(&self.exit_listeners);
            // Never while the caller still sets it.
            tokio::task::spawn_local(async move {
                let own = take_own(&listeners);
                if let Some((_, listener)) = own {
                    listener(exit);
                }
            });
        }
        let listeners = Rc::clone(&self.exit_listeners);
        Box::new(move || drop(take_own(&listeners)))
    }

    fn init_session(&self, session_id: &str, scrollback: String, cols: u32) {
        self.post(HostCommand::InitSession {
            session_id: session_id.to_owned(),
            scrollback,
            cols,
        });
    }

    fn resize_session(&self, session_id: &str, grid: Grid) {
        self.post(HostCommand::ResizeBuffer {
            session_id: session_id.to_owned(),
            cols: grid.cols,
            rows: grid.rows,
        });
    }

    fn remove_session(&self, session_id: &str) {
        self.post(HostCommand::RemoveSession {
            session_id: session_id.to_owned(),
        });
    }

    fn raw_scrollback(&self, session_id: &str) -> LocalBoxFuture<'static, Option<String>> {
        let output = self.raw_output(session_id, RawScrollbackOptions::default());
        Box::pin(async move { output.await.ok() })
    }

    fn live_remote_sessions(&self, host_id: &str) -> Vec<String> {
        let live = self.live_remote_ptys(host_id).into_iter();
        live.map(|route| route.session_id).collect()
    }
}

/// Does what the app has set to be told. When that panics, only the rest of that one is lost: the original's event
/// loop goes on after an error too.
fn survive(tell: impl FnOnce()) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(tell)) {
        let message = message_of(&*panic);
        tracing::error!(
            "[pty-host] what the app does with news of a terminal has panicked: {message}"
        );
    }
}

/// What came of a start after its time had run out.
async fn late_spawn_answer(answered: oneshot::Receiver<LateAnswer>) -> LateAnswer {
    let none = LateAnswer {
        outcome: LateOutcome::None,
        answered_after_ms: None,
    };
    tokio::time::timeout(LATE_SPAWN_ANSWER_BOUND, answered)
        .await
        .map_or(none, |answer| answer.unwrap_or(none))
}

/// For a start whose client is gone.
fn client_gone() -> SpawnFailure {
    SpawnFailure {
        error: RemoteError::from(&HostRequestError::exited()).into(),
        previous_scrollback: String::new(),
    }
}

fn host_params(pty_id: u64, sent_at_ms: i64, params: SpawnParams) -> protocol::SpawnParams {
    protocol::SpawnParams {
        pty_id,
        session_id: params.session_id,
        project_id: params.project_id,
        agent_name: params.agent_name,
        transient: params.transient,
        file: params.file,
        args: params.args,
        cwd: params.cwd,
        env: params.env,
        cols: params.grid.cols,
        rows: params.grid.rows,
        carryover_from_session_id: params.carryover_from_session_id,
        agent_session_id_known: params.agent_session_id_known,
        exit_sequence: Some(params.exit_sequence),
        task_id: Some(params.task_id),
        sent_at_ms: Some(sent_at_ms),
        host_id: params.host_id,
        quoted_session_ids: params.quoted_session_ids,
    }
}
