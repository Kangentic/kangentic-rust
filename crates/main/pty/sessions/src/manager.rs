//! `session-manager.ts`: joins the terminals, what is known of the agents in them, and everybody who wants to
//! hear of either.
//!
//! It is a state machine: the terminal host, the readers and the app send it events, and it tells its own
//! listeners. Every field is a cell of its own, and no borrow is held while anybody else runs.
//!
//! What a listener throws has no counterpart, so the reports the original makes of that are not here.

mod anchors;
mod distros;
mod ending;
mod grids;
mod handover;
mod host_events;
mod input;
mod launches;
mod let_go;
mod link;
mod outside;
mod processes;
mod readiness;
mod reading;
mod ready_shell;
mod removal;
mod resizing;
mod spawning;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_activity_tracking::background_shell::{BgShellWatcherOptions, OutputFiles};
use kangentic_activity_tracking::{
    ActivityEngine, ActivityEngineHost, CommandReader, DebugSnapshots, SessionTelemetry,
    ShellWatch, TelemetryParts, TimerId, TraceRecorder,
};
use kangentic_agent_common::process::Processes;
use kangentic_agent_launch::conversation::TranscriptPositionSource;
use kangentic_agent_launch::hooks::HookNode;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_pty_host::client::PtyHostClient;
use kangentic_pty_host::processes::tree_probe::HostProcessProbe;
use kangentic_pty_host::protocol::{HandledErrorCode, HostCommand, HostError, HostEvent};
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_host::scheduling_gap::GapSource;
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::lifecycle::deferred_kill::DeferredKillRegistry;
use kangentic_pty_lifecycle::lifecycle::first_output_tracker::FirstOutputWaits;
use kangentic_pty_lifecycle::lifecycle::ready_shell::ReadyShells;
use kangentic_pty_lifecycle::lifecycle::session_file_manager::{Readers, SessionFileManager};
use kangentic_pty_lifecycle::lifecycle::session_id_manager::SessionIdManager;
use kangentic_pty_lifecycle::lifecycle::session_parts::LiveParts;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::pty_handle::PtyId;
use kangentic_pty_lifecycle::readers::session_history_reader::SessionHistoryReader;
use kangentic_pty_lifecycle::readers::status_file_reader::StatusFileReader;
use kangentic_pty_lifecycle::readers::wsl_hook_inbox::WslHooks;
use kangentic_pty_lifecycle::remote_sessions::LiveRefusals;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_lifecycle::spawn::shell_resolver::ShellResolver;
use kangentic_pty_lifecycle::spawn::start_gate::StartGate;
use kangentic_shared_types::{AppConfig, Number, Session};
use kangentic_transition_engine::spawn::column_capacity::ColumnHolder;
use serde_json::Value;
use tokio::sync::Notify;

use self::anchors::{IdlePosition, OpenTurn};
use self::grids::RepaintRestore;
use self::launches::OutputCheck;
pub(crate) use self::link::Link;
use self::outside::NoSettler;
use self::spawning::{InFlightSpawn, QueuedStart};
use crate::events::{EventKind, Events, ManagerEvent, Subscription};
use crate::queue::SessionQueue;
use crate::registry::{ManagedSession, SessionRegistry};
use crate::reports::history_view::HistoryViewReports;
use crate::reports::launch::LaunchReporter;
use crate::reports::task_reap::TaskReapReporter;
use crate::terminal_trace::{TerminalTrace, TerminalTraceProcess};
use crate::turns::Answer;
use crate::typing::automated_keys::AutomatedKeys;

pub use self::distros::WslPrograms;
pub use self::handover::{HandedOverSession, LeavingAgents, TakenOver};
pub use self::host_events::DataTapHold;
pub use self::input::AccountHome;
pub use self::outside::{
    AllSessions, DistroReaper, EarlierRuns, GracefulEnd, HearSessionId, MobileTerminals,
    OffMainDistroReaper, PtyKillReport, RemoteRelay, Shutdown, TaskFolders, TaskFoldersOnDisk,
};
pub use self::processes::{ReapOptions, TaskOfReap};
pub use self::reading::{
    SessionPathContext, SessionPipelineStats, SessionTerminalDimensions, TaskStop,
};
pub use self::removal::{CommandTerminalEnd, EndCommandTerminal};
pub use self::spawning::{CommandSettings, RebuildCommand, RemoteAdoption, StartError, StartInput};

/// How long a terminal nobody shows keeps its size.
pub const RESTING_GRID_DELAY: Duration = Duration::from_millis(1000);

/// Reports an error the terminal host dealt with itself.
pub type ReportHostError = Box<dyn Fn(HandledErrorCode, &HostError)>;

/// Everything the manager works with.
pub struct ManagerParts {
    pub main: MainThread,
    pub host: Rc<PtyHostClient>,
    pub host_gap: Arc<dyn GapSource>,
    /// `reportPtyHostHandledError(event)`
    pub report_host_error: ReportHostError,
    pub errors: Arc<dyn ErrorReports>,
    pub usage: Arc<dyn UsageEvents>,
    /// The session manager's own.
    pub reporter: Arc<ChokepointReporter>,
    pub launches: Rc<LaunchReporter>,
    pub reaps: Rc<TaskReapReporter>,
    pub history_views: HistoryViewReports,
    pub keys: Rc<AutomatedKeys>,
    pub trace: Rc<TerminalTrace>,
    pub traces: Rc<TraceRecorder>,
    pub shells: Rc<ShellResolver>,
    pub hook_node: Arc<HookNode>,
    pub wsl_hooks: WslHooks,
    pub distros: Rc<dyn DistroReaper>,
    pub task_folders: Arc<dyn TaskFolders>,
    pub holds: Rc<CommandHolds>,
    pub shutdown: Rc<dyn Shutdown>,
    pub commands: Rc<dyn CommandReader>,
    /// Asked whether a process is there.
    pub processes: Arc<dyn Processes>,
    /// Without them nobody watches the background shells of the agents.
    pub shell_output_files: Option<Rc<dyn OutputFiles>>,
    pub debug_snapshots: Option<Rc<dyn DebugSnapshots>>,
    pub platform: Platform,
    /// `process.arch`
    pub arch: &'static str,
    /// `os.homedir()`
    pub home: String,
    /// Asked before each start. Only a preview has one.
    pub gate: Option<Rc<dyn StartGate>>,
    /// `process.pid`
    pub main_pid: u32,
    pub resting_grid_delay: Duration,
}

/// Sessions that windows show, by window.
#[derive(Default)]
struct ShownSessions {
    by_renderer: RefCell<IndexMap<u64, IndexSet<String>>>,
    union: RefCell<IndexSet<String>>,
}

impl ShownSessions {
    /// The window shows these now. Gives those it showed before.
    fn set(&self, renderer_id: u64, session_ids: &[String]) -> IndexSet<String> {
        if session_ids.is_empty() {
            return self.remove(renderer_id).unwrap_or_default();
        }
        let shown = session_ids.iter().cloned().collect();
        let before = self.by_renderer.borrow_mut().insert(renderer_id, shown);
        self.unite();
        before.unwrap_or_default()
    }

    fn remove(&self, renderer_id: u64) -> Option<IndexSet<String>> {
        let removed = self.by_renderer.borrow_mut().shift_remove(&renderer_id);
        self.unite();
        removed
    }

    fn unite(&self) {
        let by_renderer = self.by_renderer.borrow();
        *self.union.borrow_mut() = by_renderer.values().flatten().cloned().collect();
    }

    fn has(&self, session_id: &str) -> bool {
        self.union.borrow().contains(session_id)
    }
}

/// The error of a request, as a report reads it.
fn caught(error: &HostRequestError) -> Caught {
    Caught::named(error.name(), &error.to_string())
}

/// What a clean-up did after the wait for it had ended. This answer is the only word of it, so one that nobody can read is
/// reported.
fn late_answer<T>(reporter: &ChokepointReporter, answer: Result<T, HostRequestError>) -> Option<T> {
    let unreadable = |error: &HostRequestError| {
        tracing::warn!("[pty-host] a late answer could not be handled: {error}");
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), "late_reap_answer".to_owned())].into(),
            ..ChokepointDetails::default()
        };
        reporter.report(&caught(error), details);
    };
    answer.inspect_err(unreadable).ok()
}

type SessionLookup = Rc<dyn Fn(&str) -> bool>;
type TaskWindowLookup = Rc<dyn Fn(&str, &str) -> bool>;
type AccountHomes = Rc<dyn Fn(&str) -> AccountHome>;
type Adoption = Answer<Result<Option<Session>, StartError>>;

/// `SessionManager`
pub struct SessionManager {
    this: Weak<Self>,
    parts: ManagerParts,
    events: Events,
    registry: Rc<SessionRegistry>,
    queue: Rc<SessionQueue>,
    telemetry: Rc<SessionTelemetry>,
    session_ids: Rc<SessionIdManager>,
    history: Rc<SessionHistoryReader>,
    status: Rc<StatusFileReader>,
    session_files: Rc<SessionFileManager>,
    session_parts: Rc<LiveParts>,
    first_output: Rc<FirstOutputWaits>,
    deferred_kills: Rc<DeferredKillRegistry>,
    /// The terminal host as a start sees it, with the shell that is ready.
    ready: Rc<ReadyShells>,
    /// What the host told once of a shell that no session has yet, by the session it is for.
    ready_events: RefCell<HashMap<String, Vec<HostEvent>>>,
    /// How often the shells of a project were ended.
    ready_ended: Cell<usize>,

    relay: RefCell<Option<Rc<dyn RemoteRelay>>>,
    relay_listening: RefCell<Vec<Subscription>>,
    refusals: RefCell<Rc<dyn LiveRefusals>>,
    earlier_runs: RefCell<Option<Rc<dyn EarlierRuns>>>,
    positions: RefCell<Option<Rc<dyn TranscriptPositionSource>>>,
    mobile: RefCell<Option<Rc<dyn MobileTerminals>>>,
    approves_plans: RefCell<Option<SessionLookup>>,
    is_task_window_open: RefCell<Option<TaskWindowLookup>>,
    account_homes: RefCell<Option<AccountHomes>>,
    configured_shell: RefCell<Option<String>>,

    /// Sessions that no window hears of until they are taken over.
    hidden: RefCell<HashSet<String>>,
    hosts_with_link_down: RefCell<HashSet<String>>,
    /// Sessions whose agent takes input only once it has the whole screen.
    input_in_alternate_screen: RefCell<HashSet<String>>,
    took_prompt: RefCell<HashSet<String>>,
    in_alt_screen: RefCell<HashMap<String, bool>>,
    /// Wakes who waits for a session to have the whole screen, or to take a prompt.
    may_take_input: Notify,
    bracketed_paste: RefCell<HashMap<String, bool>>,
    buffer_cols: RefCell<HashMap<String, u32>>,
    /// How many ask for the output of each session.
    data_taps: RefCell<IndexMap<String, usize>>,
    prompt_drafts: RefCell<HashMap<String, String>>,
    last_user_input_at: RefCell<HashMap<String, f64>>,
    /// The windows that have a connection of their own to the terminals.
    connected_renderers: RefCell<IndexSet<u64>>,
    focused: ShownSessions,
    mounted: ShownSessions,

    /// Sizes for terminals that have not started yet.
    pending_resizes: RefCell<HashMap<String, Grid>>,
    last_desktop_grids: RefCell<HashMap<String, Grid>>,
    repaint_restores: RefCell<IndexMap<String, RepaintRestore>>,
    resting_grid_timers: RefCell<IndexMap<String, TimerId>>,
    agent_end_timers: RefCell<IndexMap<String, TimerId>>,
    /// Terminals that their host says are gone, while their own exit may still come.
    gone_terminal_timers: RefCell<HashMap<PtyId, TimerId>>,
    output_checks: RefCell<HashMap<String, Rc<OutputCheck>>>,

    idle_positions: RefCell<HashMap<String, IdlePosition>>,
    open_turns: RefCell<HashMap<String, OpenTurn>>,
    work_turn_starts: RefCell<HashMap<String, Number>>,
    /// Which session an agent's conversation belongs to, oldest first.
    claimed_agent_ids: RefCell<IndexMap<String, String>>,
    stopped_tasks: RefCell<HashMap<String, TaskStop>>,

    spawning: Cell<usize>,
    in_flight: RefCell<IndexMap<String, Rc<InFlightSpawn>>>,
    adoptions: RefCell<HashMap<String, Adoption>>,
    /// Sessions of the app before this one whose agents work on and that have no row here yet.
    kept: RefCell<IndexMap<String, HandedOverSession>>,
    /// Those whose agents work on when this app ends. They are in no list any more.
    leaving: RefCell<Vec<handover::LeavingAgent>>,
    /// Whether the host outlives an update of the app.
    agents_can_stay: RefCell<Box<dyn Fn() -> bool>>,
    column_holds: RefCell<Vec<Rc<ColumnHolder>>>,
    /// What a start in the queue has beyond its input.
    queued: RefCell<HashMap<String, QueuedStart>>,
    /// How long the host may still wait for programs once the app quits.
    host_exit_wait: Cell<Option<Duration>>,
}

impl SessionManager {
    /// The engine gets its owner, which lives as long as the manager.
    pub fn new(
        parts: ManagerParts,
        build_engine: impl FnOnce(Rc<dyn ActivityEngineHost>) -> Rc<dyn ActivityEngine>,
    ) -> Rc<Self> {
        let limit = AppConfig::default().agent.max_concurrent_sessions.get();
        let manager = Rc::new_cyclic(|this: &Weak<Self>| {
            let link = Rc::new(Link(this.clone()));
            let main = parts.main.clone();
            let transport = parts.host.transport().clone();
            let list = move || -> futures_util::future::LocalBoxFuture<'static, _> {
                let rows = transport.list_processes(None);
                Box::pin(async move {
                    let rows = rows.await.ok()?;
                    Some(rows.iter().map(ProcessInfo::from).collect())
                })
            };
            let telemetry = SessionTelemetry::new(
                TelemetryParts {
                    timers: main.timers.clone(),
                    host: link.clone(),
                    commands: parts.commands.clone(),
                    shells: parts.shell_output_files.clone().map(|files| ShellWatch {
                        probe: Rc::new(HostProcessProbe::new(parts.processes.clone(), list)),
                        files,
                        options: BgShellWatcherOptions::default(),
                    }),
                    debug_snapshots: parts.debug_snapshots.clone(),
                },
                build_engine,
            );
            let session_ids =
                SessionIdManager::new(main.timers.clone(), link.clone(), parts.platform);
            let history =
                SessionHistoryReader::new(main.clone(), link.clone(), parts.reporter.clone());
            let status = StatusFileReader::new(
                main.clone(),
                link.clone(),
                parts.traces.clone(),
                parts.reporter.clone(),
                parts.wsl_hooks.clone(),
            );
            let readers = Rc::new(Readers {
                history: history.clone(),
                status: status.clone(),
            });
            let session_files = Rc::new(SessionFileManager::new(readers, main.files.clone()));
            let first_output = FirstOutputWaits::new(main.timers.clone());
            let forgetful = first_output.clone();
            let queue: Weak<Link> = Rc::downgrade(&link);
            Self {
                this: this.clone(),
                events: Events::default(),
                registry: Rc::default(),
                queue: Rc::new(SessionQueue::new(
                    queue,
                    main.clone(),
                    parts.reporter.clone(),
                    limit,
                )),
                session_parts: Rc::new(LiveParts {
                    telemetry: telemetry.clone(),
                    ids: session_ids.clone(),
                    files: session_files.clone(),
                    status: status.clone(),
                    history: history.clone(),
                    traces: parts.traces.clone(),
                    forget_first_output: Box::new(move |session_id| {
                        forgetful.remove_session(session_id)
                    }),
                }),
                telemetry,
                session_ids,
                history,
                status,
                session_files,
                first_output,
                deferred_kills: DeferredKillRegistry::new(main.timers.clone()),
                ready: ReadyShells::new(parts.host.clone(), main),
                ready_events: RefCell::default(),
                ready_ended: Cell::default(),
                parts,
                relay: RefCell::default(),
                relay_listening: RefCell::default(),
                refusals: RefCell::new(Rc::new(NoSettler)),
                earlier_runs: RefCell::default(),
                positions: RefCell::default(),
                mobile: RefCell::default(),
                approves_plans: RefCell::default(),
                is_task_window_open: RefCell::default(),
                account_homes: RefCell::default(),
                configured_shell: RefCell::default(),
                hidden: RefCell::default(),
                hosts_with_link_down: RefCell::default(),
                input_in_alternate_screen: RefCell::default(),
                took_prompt: RefCell::default(),
                in_alt_screen: RefCell::default(),
                may_take_input: Notify::new(),
                bracketed_paste: RefCell::default(),
                buffer_cols: RefCell::default(),
                data_taps: RefCell::default(),
                prompt_drafts: RefCell::default(),
                last_user_input_at: RefCell::default(),
                connected_renderers: RefCell::default(),
                focused: ShownSessions::default(),
                mounted: ShownSessions::default(),
                pending_resizes: RefCell::default(),
                last_desktop_grids: RefCell::default(),
                repaint_restores: RefCell::default(),
                resting_grid_timers: RefCell::default(),
                agent_end_timers: RefCell::default(),
                gone_terminal_timers: RefCell::default(),
                output_checks: RefCell::default(),
                idle_positions: RefCell::default(),
                open_turns: RefCell::default(),
                work_turn_starts: RefCell::default(),
                claimed_agent_ids: RefCell::default(),
                stopped_tasks: RefCell::default(),
                spawning: Cell::default(),
                in_flight: RefCell::default(),
                adoptions: RefCell::default(),
                kept: RefCell::default(),
                leaving: RefCell::default(),
                agents_can_stay: RefCell::new(Box::new(|| false)),
                column_holds: RefCell::default(),
                queued: RefCell::default(),
                host_exit_wait: Cell::default(),
            }
        });
        let heard_by = manager.this.clone();
        manager.parts.host.set_event_handler(move |event| {
            if let Some(manager) = heard_by.upgrade() {
                manager.handle_host_event(event);
            }
        });
        manager
            .parts
            .host
            .set_lifecycle_handler(Rc::new(Link(manager.this.clone())));
        manager
    }

    /// What the manager tells. A listener is called within the call that caused the event.
    #[must_use]
    pub const fn events(&self) -> &Events {
        &self.events
    }

    /// The terminal host, for what goes to it past the sessions: programs, the diagnostics and the links to SSH
    /// hosts. `execInPtyHost`, `spawnRawInPtyHost`, `spawnCliInPtyHost`, `liveRemotePtys` and
    /// `requestPtyHostDiagnostic` of the original only hand on.
    #[must_use]
    pub const fn host(&self) -> &Rc<PtyHostClient> {
        &self.parts.host
    }

    /// Tells the listeners. Gives whether there was one.
    fn emit(&self, event: &ManagerEvent) -> bool {
        let hidden = event.first_session_id().filter(|id| self.is_hidden(id));
        if let Some(session_id) = hidden {
            match event {
                ManagerEvent::OutputSeen { .. }
                | ManagerEvent::DataTap { .. }
                | ManagerEvent::PtyResize { .. } => {}
                ManagerEvent::Exit {
                    session_id,
                    exit_code,
                    intentional,
                } => {
                    let is_heard = self.events.emit(&ManagerEvent::HiddenSessionExit {
                        session_id: session_id.clone(),
                        exit_code: *exit_code,
                        intentional: *intentional,
                    });
                    if !self.registry.has(session_id) {
                        self.hidden.borrow_mut().remove(session_id);
                    }
                    return is_heard;
                }
                _ => {
                    let _ = session_id;
                    return false;
                }
            }
        }
        if event.kind() == EventKind::Exit
            && let Some(session_id) = event.first_session_id()
        {
            self.forget_at_exit(session_id);
        }
        self.events.emit(event)
    }

    /// The manager's own listener for exits, which is the first.
    fn forget_at_exit(&self, session_id: &str) {
        self.prompt_drafts.borrow_mut().remove(session_id);
        self.last_user_input_at.borrow_mut().remove(session_id);
        self.parts.keys.forget_session(session_id);
        self.cancel_resting_grid(session_id);
        self.deferred_kills.cancel(session_id);
    }

    fn session_changed(&self, session: &ManagedSession) {
        self.emit(&ManagerEvent::SessionChanged {
            session_id: session.id.clone(),
            session: Box::new(session.to_session()),
        });
    }

    fn now(&self) -> f64 {
        self.parts.main.timers.now_ms()
    }

    fn post(&self, command: HostCommand) {
        self.parts.host.post(command);
    }

    fn report(&self, error: &Caught, stage: &str) {
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), stage.to_owned())].into(),
            ..ChokepointDetails::default()
        };
        self.parts.reporter.report(error, details);
    }

    /// `traceTerminal(sessionId, event, detail)`
    fn trace(&self, session_id: &str, event: &str, detail: Value) {
        let detail = match detail {
            Value::Object(detail) => Some(detail),
            _ => None,
        };
        let now = Number::new(self.now());
        self.parts
            .trace
            .record(session_id, event, detail, now, TerminalTraceProcess::Main);
    }

    fn is_shutting_down(&self) -> bool {
        self.parts.shutdown.is_shutting_down()
    }

    /// Runs `work` with the manager, after this time and while there still is one.
    fn after(&self, delay: Duration, work: impl FnOnce(&Rc<Self>) + 'static) -> TimerId {
        let this = self.this.clone();
        self.parts.main.timers.after(delay, move || {
            if let Some(manager) = this.upgrade() {
                work(&manager);
            }
        })
    }

    pub fn set_max_concurrent(&self, max: Option<f64>) {
        self.queue.set_max_concurrent(max.unwrap_or(f64::INFINITY));
    }

    pub fn set_idle_timeout(&self, minutes: f64) {
        self.telemetry.set_idle_timeout(minutes);
    }

    pub fn hydrate_discovered_context_windows<'model>(
        &self,
        windows: impl IntoIterator<Item = (&'model str, Number)>,
    ) {
        self.telemetry.hydrate_known_windows(windows);
    }

    /// Whether a session's plans are approved for the user.
    pub fn set_plan_approval_lookup(&self, lookup: impl Fn(&str) -> bool + 'static) {
        *self.approves_plans.borrow_mut() = Some(Rc::new(lookup));
    }

    /// Whether a task's window is open, by its project and its id.
    pub fn set_task_window_lookup(&self, lookup: impl Fn(&str, &str) -> bool + 'static) {
        *self.is_task_window_open.borrow_mut() = Some(Rc::new(lookup));
    }

    pub fn set_account_home_resolver(&self, resolver: impl Fn(&str) -> AccountHome + 'static) {
        *self.account_homes.borrow_mut() = Some(Rc::new(resolver));
    }

    pub fn set_mobile_terminals(&self, mobile: Rc<dyn MobileTerminals>) {
        *self.mobile.borrow_mut() = Some(mobile);
    }

    pub fn set_earlier_runs(&self, runs: Rc<dyn EarlierRuns>) {
        *self.earlier_runs.borrow_mut() = Some(runs);
    }

    pub fn set_transcript_positions(&self, positions: Rc<dyn TranscriptPositionSource>) {
        *self.positions.borrow_mut() = Some(positions);
    }

    pub fn set_refusal_settler(&self, settler: Rc<dyn LiveRefusals>) {
        *self.refusals.borrow_mut() = settler;
    }

    fn has_stream_subscriber(&self, session_id: &str) -> bool {
        let mobile = self.mobile.borrow().clone();
        mobile.is_some_and(|mobile| mobile.has_stream_subscriber(session_id))
    }

    /// Whether somebody looks at the session's task.
    #[must_use]
    pub fn is_task_open(&self, session_id: &str) -> bool {
        let Some(session) = self.registry.get(session_id) else {
            return false;
        };
        let task_id = match &session.design_agent_for {
            Some(task_id) => task_id,
            None if session.transient => return false,
            None => &session.task_id,
        };
        let is_open = self.is_task_window_open.borrow().clone();
        is_open.is_some_and(|is_open| is_open(&session.project_id, task_id))
            || self.has_stream_subscriber(session_id)
    }

    /// The app quits. The host is told last, with how long it may wait. It hears nothing when it keeps agents for the next app.
    pub fn dispose(&self) {
        self.telemetry.dispose();
        if self.leaving.borrow().is_empty() {
            self.parts
                .host
                .transport()
                .shut_down(self.host_exit_wait.get());
        }
        let timers = &self.parts.main.timers;
        for (_, timer) in self.resting_grid_timers.take() {
            timers.clear(timer);
        }
        for (_, restore) in self.repaint_restores.take() {
            timers.clear(restore.timer);
        }
        for (_, timer) in self.agent_end_timers.take() {
            timers.clear(timer);
        }
        for (_, timer) in self.gone_terminal_timers.take() {
            timers.clear(timer);
        }
    }
}
