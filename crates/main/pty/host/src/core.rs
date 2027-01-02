//! `pty-host-core.ts`: the terminals of every session, and all that reads what they print.
//!
//! [`Core`] lives on one thread. It has no locks, and a terminal that prints a lot is held up, not the
//! others. [`handle::PtyHostCore`] is what other threads hold of it.
//!
//! - [`terminals`] starts terminals and sees them end.
//! - [`output`] reads what they print, and has every timer. [`precise_sleep`] is how it waits.
//! - [`input`] is what somebody or the app types, and the ports of the windows of a helper.
//! - [`questions`] is what programs ask their terminal, where the console leaves that to the host.
//! - [`windows`] is what the windows on this computer see and type.
//! - [`roots`] is what runs under a terminal's shell: held on to, listed, ended.
//! - [`requests`] takes the commands and requests of the app.
//!
//! Differences from the original, which wraps node-pty:
//! - A terminal's pid is known as soon as it starts. So the wait for it, its limit and the second start of a
//!   terminal whose output never connected (`root-pid-gate.ts`) have no counterpart. What is left of the gate
//!   is that nothing a terminal prints is told before the answer to its start.
//! - `devCpuProfile` asks V8 for a profile, and there is no V8 here.
//!
//! Nothing here is borrowed over a call that leaves this folder and can come back.

pub mod agent;
pub mod handle;
pub mod history_view;
mod input;
mod news;
mod output;
mod precise_sleep;
mod questions;
mod requests;
mod roots;
pub mod terminal;
mod terminals;
#[cfg(test)]
pub(crate) mod tests;
pub mod windows;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_config::platform::{
    AppNapActivity, AppNapActivityState, AppNapFailureStage, AppNapHolder, AppNapReporter,
    AppNapSwitch, TAIL,
};
use kangentic_core_link::Terminals;
use kangentic_diagnostics::clock::MeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::lag::round_trip_probe::RoundTripProbe;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_pty_lifecycle::lifecycle::agent_output_tracker::AgentOutputTracker;
use kangentic_pty_lifecycle::lifecycle::first_output_tracker::FirstOutputTracker;
use kangentic_pty_lifecycle::lifecycle::resize_manager::ResizeManager;
use kangentic_pty_output::buffer::backpressure::{BackpressureController, BackpressureLimits};
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_pty_output::buffer::headless_frame::GridSize;
use kangentic_pty_output::buffer::manager::{BufferManager, SettleId};
use kangentic_pty_output::buffer::transcript::TranscriptWriter;
use kangentic_pty_output::process_tag::census::CensusLiveRoot;
use kangentic_remote_link::error::RemoteError;
use serde_json::{Map, Value};
use tokio::runtime::Handle;
use tokio::sync::{Notify, oneshot};
use tokio::time::Instant;

use self::agent::ResolveAgent;
use self::history_view::{HISTORY_VIEW_TIMING, HistoryViews};
use self::input::Port;
use self::news::{Attention, NewsKeeper, NewsQueue};
use self::output::{Coalesced, HeldUp, TranscriptRoute};
use self::roots::{Reaper, SharedListing};
use self::terminal::TerminalStarter;
use self::terminals::{RawPty, Session, SessionPty};
use crate::handled_errors::{EmitEvent, HostHandledErrors};
use crate::processes::ProtectedPids;
use crate::processes::dead_root_orphans::OrphanApi;
use crate::processes::exited_root_wait::ExitedRoot;
use crate::protocol::{
    HandledErrorCode, HostEvent, QueuedMethod, SERIALIZED_SCROLLBACK_LINES, WriteOrigin,
};
use crate::spawn::own_executable::OwnExecutables;
use crate::spawn::service::SpawnService;
use crate::transcripts::sink::HostTranscripts;

pub use self::roots::{CreateReaper, ReaperSurroundings, TaggedProcesses};

/// `PromptDraftLedger`: what somebody typed into each session and did not send.
pub trait PromptDrafts {
    fn record(&mut self, session_id: &str, data: &str, origin: WriteOrigin);
    fn get(&self, session_id: &str) -> Option<String>;
    fn clear(&mut self, session_id: &str);
}

/// Where the text of the sessions goes.
pub trait Transcripts {
    fn append(&self, project_id: &str, session_id: &str, text: &str);
    /// Lets go of a project's file for good.
    fn close_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()>;
    /// Done once all is written.
    fn drain(&self) -> LocalBoxFuture<'static, ()>;
}

impl Transcripts for HostTranscripts {
    fn append(&self, project_id: &str, session_id: &str, text: &str) {
        Self::append(self, project_id, session_id, text);
    }

    fn close_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()> {
        Self::close_project(self, project_id)
    }

    fn drain(&self) -> LocalBoxFuture<'static, ()> {
        Self::drain(self)
    }
}

/// `traceTerminal(sessionId, event, detail)`
pub type TraceTerminal = Box<dyn Fn(&str, &str, Map<String, Value>)>;

/// Loads the calls of Windows that find and end what a shell left behind.
pub type LoadOrphanApi = Box<dyn Fn() -> Result<Rc<dyn OrphanApi>, RemoteError>>;

/// Lists every process, or nothing when the list failed.
pub type ListAll = Box<dyn Fn() -> LocalBoxFuture<'static, Vec<ProcessInfo>>>;

/// Makes the activity that holds off macOS's App Nap. It is told where its failures and its state go.
pub type CreateAppNap = Box<
    dyn FnOnce(AppNapReporter, Box<dyn Fn(AppNapActivityState) + Send + Sync>) -> AppNapActivity,
>;

/// `PtyHostCoreDeps`: what a core is made of.
pub struct CoreParts<G> {
    /// The screen each session is read into.
    pub new_grid: Box<dyn Fn(GridSize) -> G + Send>,
    pub drafts: Box<dyn PromptDrafts>,
    /// `None` for a core that holds nothing off.
    pub create_app_nap: Option<CreateAppNap>,
    pub deps: CoreDeps,
}

/// What the core asks and tells for as long as it lives.
pub struct CoreDeps {
    pub platform: Platform,
    pub clock: Arc<dyn Clock>,
    pub emit: EmitEvent,
    pub errors: Arc<HostHandledErrors>,
    pub resolve_agent: ResolveAgent,
    /// `None` on an SSH host, which keeps none.
    pub transcripts: Option<Rc<dyn Transcripts>>,
    /// How long output and activity are gathered into one event. Zero tells of each.
    pub coalesce: Duration,
    pub terminals: Box<dyn TerminalStarter>,
    /// Where the windows on this computer join the terminals. `None` for a core whose windows have ports.
    pub windows: Option<Arc<Terminals>>,
    pub own: Arc<OwnExecutables>,
    /// Starts everything that needs no terminal.
    pub programs: Rc<dyn SpawnService>,
    /// `None` for the core inside the app, which never ends anything a shell left behind.
    pub load_orphan_api: Option<LoadOrphanApi>,
    pub list_processes: ListAll,
    /// For the agent of a shell about to be killed, away from Windows. `None` for the core inside the app.
    pub list_before_kill: Option<ListAll>,
    /// `None` where the processes of a task cannot be read.
    pub create_reaper: Option<CreateReaper>,
    /// Hears that a reap or a stop has left the line it waited in.
    pub batch_started: Arc<dyn Fn(QueuedMethod) + Send + Sync>,
    pub is_alive: Rc<dyn Fn(u32) -> bool>,
    /// This process and the one that started it, which nothing here may end.
    pub own_pids: Vec<u32>,
    pub monitor: Arc<LagMonitor>,
    /// Records only in a development build.
    pub probe: Arc<RoundTripProbe>,
    /// The clock of the probe.
    pub probe_clock: Arc<dyn MeasuringClock>,
    /// `None` outside a development build.
    pub trace: Option<TraceTerminal>,
}

type Sessions = Rc<RefCell<HashMap<String, Rc<Session>>>>;

/// What other threads read of the core.
#[derive(Debug, Default)]
pub(crate) struct Mirror {
    pub live_roots: Mutex<Vec<CensusLiveRoot>>,
    pub in_alt_screen: Mutex<HashSet<String>>,
    /// The app that took the host over. 0 while it has the one that started it.
    pub next_app: AtomicU32,
}

/// `PtyHostCore`. Lives on a tokio `LocalSet`.
pub(crate) struct Core<G> {
    deps: CoreDeps,
    mirror: Arc<Mirror>,
    sessions: Sessions,
    /// The terminals of the sessions, until they end.
    ptys: RefCell<IndexMap<u64, Rc<SessionPty>>>,
    raw_ptys: RefCell<IndexMap<u64, Rc<RawPty<G>>>>,

    attention: Rc<Attention>,
    /// The sessions each window shows.
    renderer_focus: RefCell<IndexMap<u64, HashSet<String>>>,
    ports: RefCell<HashMap<u64, Port>>,
    ports_attached: Cell<u64>,
    drafts: RefCell<Box<dyn PromptDrafts>>,

    buffers: RefCell<BufferManager<G, NewsKeeper>>,
    news: NewsQueue,
    reads_news: Cell<bool>,
    backpressure: RefCell<BackpressureController<HeldUp>>,
    transcripts: RefCell<TranscriptWriter<TranscriptRoute>>,
    first_output: RefCell<FirstOutputTracker>,
    agent_output: RefCell<AgentOutputTracker>,
    resizes: RefCell<ResizeManager>,
    coalesced: RefCell<HashMap<String, Coalesced>>,
    history_views: Rc<HistoryViews>,

    /// The time of day and the timer clock at one moment. Timers run by the second, so that a change of the
    /// first holds none of them up.
    started: (i64, Instant),
    timers_changed: Rc<Notify>,
    /// When to look for a pause nobody ends.
    stale_check_at: Cell<Option<i64>>,
    /// Who waits for a program to have redrawn its screen.
    settles: RefCell<HashMap<SettleId, Vec<oneshot::Sender<()>>>>,

    is_shutting_down: Cell<bool>,
    orphan_api: RefCell<Option<Rc<dyn OrphanApi>>>,
    has_logged_orphan_api: Cell<bool>,
    exited_roots: RefCell<Vec<ExitedRoot>>,
    pre_kill_listing: RefCell<Option<SharedListing>>,
    listings_started: Cell<u64>,
    reaper: OnceCell<Reaper>,
    app_nap: Option<AppNap>,
}

/// The activity, and when it is held.
struct AppNap {
    activity: Arc<AppNapActivity>,
    holder: AppNapHolder,
}

struct SharedActivity(Arc<AppNapActivity>);

impl AppNapSwitch for SharedActivity {
    fn begin(&self) {
        self.0.begin();
    }

    fn end(&self) {
        self.0.end();
    }
}

impl AppNap {
    fn new(create: CreateAppNap, emit: &EmitEvent, errors: &Arc<HostHandledErrors>) -> Self {
        let errors = Arc::clone(errors);
        let reporter: AppNapReporter = Arc::new(move |error, stage| {
            let code = match stage {
                AppNapFailureStage::Begin => HandledErrorCode::AppNapBegin,
                AppNapFailureStage::End => HandledErrorCode::AppNapEnd,
                AppNapFailureStage::Check => HandledErrorCode::AppNapCheck,
                AppNapFailureStage::Holder => HandledErrorCode::AppNapHolder,
            };
            errors.report(code, &remote_error_of(error));
        });
        let emit = Arc::clone(emit);
        let tell_state = move |state| {
            emit(HostEvent::AppNapState {
                state: match state {
                    AppNapActivityState::Held => {
                        kangentic_config::platform::ProcessAppNapState::Held
                    }
                    AppNapActivityState::None => {
                        kangentic_config::platform::ProcessAppNapState::None
                    }
                    AppNapActivityState::Unsupported => {
                        kangentic_config::platform::ProcessAppNapState::Unsupported
                    }
                    AppNapActivityState::Failed => {
                        kangentic_config::platform::ProcessAppNapState::Failed
                    }
                },
            });
        };
        let activity = Arc::new(create(reporter, Box::new(tell_state)));
        let switch = Box::new(SharedActivity(Arc::clone(&activity)));
        Self {
            activity,
            holder: AppNapHolder::new(switch, TAIL, Handle::current()),
        }
    }
}

/// `toPtyHostError(error)` of an error another crate caught.
fn remote_error_of(error: &CaughtError) -> RemoteError {
    let name = error.name.clone().unwrap_or_else(|| "Error".to_owned());
    let told = RemoteError::named(name, error.message.clone());
    match &error.code {
        Some(ErrorCode::Text(code)) => told.with_code(code.clone()),
        Some(ErrorCode::Number(_)) | None => told,
    }
}

impl<G: Grid + 'static> Core<G> {
    pub(crate) fn new(parts: CoreParts<G>, mirror: Arc<Mirror>) -> Rc<Self> {
        let CoreParts {
            new_grid,
            drafts,
            create_app_nap,
            deps,
        } = parts;
        let sessions = Sessions::default();
        let news = NewsQueue::default();
        let attention = Rc::new(Attention::default());
        let listener = NewsKeeper {
            news: Rc::clone(&news),
            attention: Rc::clone(&attention),
            is_development: deps.trace.is_some(),
        };
        let route = TranscriptRoute {
            sessions: Rc::clone(&sessions),
            transcripts: deps.transcripts.clone(),
        };
        let core = Rc::new(Self {
            app_nap: create_app_nap.map(|create| AppNap::new(create, &deps.emit, &deps.errors)),
            started: (deps.clock.now_ms(), Instant::now()),
            mirror,
            ptys: RefCell::default(),
            raw_ptys: RefCell::default(),
            renderer_focus: RefCell::default(),
            ports: RefCell::default(),
            ports_attached: Cell::default(),
            drafts: RefCell::new(drafts),
            buffers: RefCell::new(BufferManager::new(
                new_grid,
                SERIALIZED_SCROLLBACK_LINES as usize,
                listener,
            )),
            reads_news: Cell::default(),
            backpressure: RefCell::new(BackpressureController::new(
                HeldUp(Rc::clone(&sessions)),
                BackpressureLimits::default(),
            )),
            transcripts: RefCell::new(TranscriptWriter::new(route)),
            first_output: RefCell::default(),
            agent_output: RefCell::default(),
            resizes: RefCell::default(),
            coalesced: RefCell::default(),
            history_views: HistoryViews::new(HISTORY_VIEW_TIMING),
            timers_changed: Rc::default(),
            stale_check_at: Cell::default(),
            settles: RefCell::default(),
            is_shutting_down: Cell::default(),
            orphan_api: RefCell::default(),
            has_logged_orphan_api: Cell::default(),
            exited_roots: RefCell::default(),
            pre_kill_listing: RefCell::default(),
            listings_started: Cell::default(),
            reaper: OnceCell::new(),
            deps,
            sessions,
            news,
            attention,
        });
        if core.on_windows() {
            core.ensure_orphan_api();
        }
        tokio::task::spawn_local(output::run_timers(Rc::downgrade(&core)));
        core
    }

    fn emit(&self, event: HostEvent) {
        (self.deps.emit)(event);
    }

    fn on_windows(&self) -> bool {
        self.deps.platform.is_windows()
    }

    /// The time the timers go by, in milliseconds since 1970.
    fn now(&self) -> i64 {
        let (time_of_day, started) = self.started;
        let elapsed = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        time_of_day.saturating_add(elapsed)
    }

    fn session(&self, session_id: &str) -> Option<Rc<Session>> {
        self.sessions.borrow().get(session_id).cloned()
    }

    /// The terminal a session has now, while it runs.
    fn live_pty(&self, session_id: &str) -> Option<Rc<SessionPty>> {
        self.session(session_id)?.live_pty()
    }

    fn trace(&self, session_id: &str, event: &str, detail: Map<String, Value>) {
        if let Some(trace) = &self.deps.trace {
            trace(session_id, event, detail);
        }
    }

    /// What no search may touch: this program's own processes and every open terminal.
    fn protected_pids(&self) -> ProtectedPids {
        let own = self.deps.own_pids.iter().copied();
        let next_app = Some(self.mirror.next_app.load(Ordering::Relaxed)).filter(|pid| *pid > 0);
        own.chain(next_app)
            .chain(self.live_roots().into_iter().map(|root| root.pid))
            .collect()
    }

    /// `livePtyCount`
    pub(crate) fn live_pty_count(&self) -> usize {
        let is_live = |pty: &&Rc<SessionPty>| !pty.root.has_exited.get();
        self.raw_ptys.borrow().len() + self.ptys.borrow().values().filter(is_live).count()
    }

    /// `liveChildCount`
    pub(crate) fn live_child_count(&self) -> usize {
        self.live_pty_count() + self.deps.programs.live_cli_count()
    }

    /// Waits for the terminals, the programs and the transcripts of a host that was told to quit.
    pub(crate) async fn wait_to_exit(&self, wait: Duration) {
        let transcripts = self.deps.transcripts.clone();
        let drain = async move || {
            if let Some(transcripts) = transcripts {
                transcripts.drain().await;
            }
        };
        crate::shutdown_wait::wait_to_exit(wait, || self.live_child_count(), drain).await;
    }

    /// `noteRemoteActivity(sessionId, activity)`
    pub(crate) fn note_remote_activity(
        &self,
        session_id: &str,
        activity: kangentic_shared_types::ActivityState,
    ) {
        if let Some(app_nap) = &self.app_nap {
            app_nap.holder.note_activity(session_id, activity);
        }
    }

    /// `noteRemoteSessionEnded(sessionId)`
    pub(crate) fn note_session_gone(&self, session_id: &str) {
        if let Some(app_nap) = &self.app_nap {
            app_nap.holder.note_session_gone(session_id);
        }
    }

    /// `dropSession(sessionId)`
    fn drop_session(&self, session_id: &str) {
        self.sessions.borrow_mut().remove(session_id);
        self.note_session_gone(session_id);
        self.history_views.remove(session_id);
        self.clear_draft(session_id);
        self.with_buffers(|buffers, _| buffers.remove_session(session_id));
        self.mirror_alt_screen(session_id);
        self.transcripts.borrow_mut().remove(session_id);
        self.first_output.borrow_mut().remove_session(session_id);
        self.agent_output.borrow_mut().remove_session(session_id);
        self.resizes.borrow_mut().remove_session(session_id);
        self.backpressure.borrow_mut().release(session_id);
        self.coalesced.borrow_mut().remove(session_id);
    }
}
