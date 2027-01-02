//! Everything known of the running sessions: what each agent does, its events, its usage and its open work.
//!
//! The session manager feeds it what the agents report and what the terminals print. It keeps the engine,
//! the background shell watcher and the smaller readers in step, and reports back to its [`TelemetryHost`].
//!
//! It calls the host in the middle of its work, and the host may call it again at once, as in the original.
//! So nothing here holds a borrow of its own state while it calls the host, the engine or another part.

mod carried;
mod hook_line;
mod host;
mod links;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::sessions::is_context_occupancy_known;
use kangentic_shared_types::{
    Activity, ActivityReason, ActivityState, ActivityStatsSnapshot, AgentTool, EventType,
    IdleReason, Number, PerToolStat, PromptReason, SessionEvent, SessionUsage, SessionUsageModel,
    SessionUsagePatch, SessionUsagePatchContextWindow,
};

pub use carried::CarriedTelemetry;
pub use host::{
    ActivitySource, AgentSessionIdReport, DebugSnapshots, SessionIdCaptureSource, SessionParser,
    TelemetryHost,
};

use crate::background_shell::{
    BACKGROUND_HOLD_ID, BgShellWatcher, BgShellWatcherOptions, OutputFiles, ProcessProbe,
    named_shell_id_of,
};
use crate::command_detectors::{CommandReader, PrCommandDetector, PushCommandDetector};
use crate::conversation_switch_gate::{ConversationSwitchGate, StatusIdVerdict};
use crate::engine::{
    ActivityEngine, ActivityEngineHost, BackgroundShellServiceOutcome, EngineState, ShellEndSource,
    TurnEngine,
};
use crate::events::new_event;
use crate::open_work_ledger::{HOLDER_EXPIRY_GRACE_MS, OpenWork, OpenWorkLedger};
use crate::plan_approval_gate::PlanApprovalGate;
use crate::plan_mode_trail::PlanModeTrail;
use crate::pty_activity_tracker::PtyActivityTracker;
use crate::timers::{TimerId, Timers};
use crate::usage_accumulator::UsageAccumulator;
use crate::user_interrupt_coordinator::{UserInterruptCoordinator, UserInterruptReason};
use links::Owner;

/// How many of a session's events are kept.
const MAX_EVENTS_PER_SESSION: usize = 500;

/// How often the transcript is asked whether the user refused a tool call.
const PERMISSION_REJECTION_POLL: Duration = Duration::from_secs(2);

/// How often the idle sessions are looked at.
const IDLE_SWEEP: Duration = Duration::from_mins(1);
const IDLE_SWEEP_MS: f64 = 60_000.0;

/// How long each check of a move to the background waits after the one before it. They run 0, 1.5, 4, 10
/// and 30 seconds after the hook.
const BACKGROUND_MOVE_CHECK_WAITS: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_millis(1_500),
    Duration::from_millis(2_500),
    Duration::from_secs(6),
    Duration::from_secs(20),
];

/// The environment variable that turns the background shell watcher off.
pub const SHELL_WATCHER_VARIABLE: &str = "KANGENTIC_BG_SHELL_WATCHER";

/// Whether background shells are watched, by what [`SHELL_WATCHER_VARIABLE`] holds. Only `0` turns it off.
#[must_use]
pub fn watches_background_shells(variable: Option<&str>) -> bool {
    variable != Some("0")
}

/// What the background shell watcher needs of the computer.
pub struct ShellWatch {
    pub probe: Rc<dyn ProcessProbe>,
    pub files: Rc<dyn OutputFiles>,
    pub options: BgShellWatcherOptions,
}

/// What a [`SessionTelemetry`] is built from.
pub struct TelemetryParts {
    pub timers: Rc<Timers>,
    pub host: Rc<dyn TelemetryHost>,
    pub commands: Rc<dyn CommandReader>,
    /// `None` watches no background shells. Ask [`watches_background_shells`] first.
    pub shells: Option<ShellWatch>,
    pub debug_snapshots: Option<Rc<dyn DebugSnapshots>>,
}

/// A session's events. A loop that adds to them goes on with the same list when a callback replaces or
/// removes the session's.
type EventLog = Rc<RefCell<VecDeque<Rc<SessionEvent>>>>;

/// A conversation that may have moved to the background, while that is checked.
struct BackgroundMove {
    session_id: String,
    from: String,
    to: String,
}

/// One telemetry for all sessions.
pub struct SessionTelemetry {
    this: Weak<Self>,
    timers: Rc<Timers>,
    host: Rc<dyn TelemetryHost>,
    commands: Rc<dyn CommandReader>,
    debug_snapshots: Option<Rc<dyn DebugSnapshots>>,
    engine: Rc<dyn ActivityEngine>,
    shell_watcher: Option<Rc<BgShellWatcher>>,
    pty_tracker: Rc<PtyActivityTracker>,
    plan_approvals: Rc<PlanApprovalGate>,
    user_interrupts: Rc<UserInterruptCoordinator>,
    usage: RefCell<UsageAccumulator>,
    pull_requests: RefCell<PrCommandDetector>,
    pushes: RefCell<PushCommandDetector>,
    plan_modes: RefCell<PlanModeTrail>,
    open_work: RefCell<OpenWorkLedger>,
    /// For each session the output files its agent named, by the shell's id. They stay when the engine lets a shell
    /// go, because the list of open work can still ask for one.
    reported_shell_outputs: RefCell<HashMap<String, HashMap<String, String>>>,
    conversation_switches: RefCell<ConversationSwitchGate>,
    parsers: RefCell<HashMap<String, Rc<dyn SessionParser>>>,
    /// The sessions whose agent session id is known, or whose status line has none.
    agent_id_checked: RefCell<HashSet<String>>,
    reported_agent_ids: RefCell<HashMap<String, String>>,
    status_seen: RefCell<HashSet<String>>,
    events: RefCell<IndexMap<String, EventLog>>,
    /// The tool calls of a session's earlier runs.
    earlier_tool_calls: RefCell<HashMap<String, Number>>,
    idle_timeout_minutes: Cell<f64>,
    idle_sweep: Cell<Option<TimerId>>,
    last_seen_open_at_ms: RefCell<HashMap<String, f64>>,
    waiting_for_permission: RefCell<IndexSet<String>>,
    permission_poll: Cell<Option<TimerId>>,
}

impl SessionTelemetry {
    /// `build_engine` gets the host the engine reports to. The engine may keep it, and calls it only after
    /// this has returned.
    #[must_use]
    pub fn new(
        parts: TelemetryParts,
        build_engine: impl FnOnce(Rc<dyn ActivityEngineHost>) -> Rc<dyn ActivityEngine>,
    ) -> Rc<Self> {
        let TelemetryParts {
            timers,
            host,
            commands,
            shells,
            debug_snapshots,
        } = parts;
        Rc::new_cyclic(|this: &Weak<Self>| {
            let owner = Rc::new(Owner(this.clone()));
            let engine = build_engine(owner.clone());
            let turn_engine: Rc<dyn TurnEngine> = engine.clone();
            Self {
                this: this.clone(),
                shell_watcher: shells.map(|shells| {
                    BgShellWatcher::new(
                        timers.clone(),
                        owner.clone(),
                        shells.probe,
                        shells.files,
                        shells.options,
                    )
                }),
                pty_tracker: PtyActivityTracker::new(timers.clone(), owner.clone()),
                plan_approvals: PlanApprovalGate::new(timers.clone(), owner.clone()),
                user_interrupts: UserInterruptCoordinator::new(timers.clone(), turn_engine, owner),
                timers,
                host,
                commands,
                debug_snapshots,
                engine,
                usage: RefCell::default(),
                pull_requests: RefCell::default(),
                pushes: RefCell::default(),
                plan_modes: RefCell::default(),
                open_work: RefCell::default(),
                reported_shell_outputs: RefCell::default(),
                conversation_switches: RefCell::default(),
                parsers: RefCell::default(),
                agent_id_checked: RefCell::default(),
                reported_agent_ids: RefCell::default(),
                status_seen: RefCell::default(),
                events: RefCell::default(),
                earlier_tool_calls: RefCell::default(),
                idle_timeout_minutes: Cell::default(),
                idle_sweep: Cell::default(),
                last_seen_open_at_ms: RefCell::default(),
                waiting_for_permission: RefCell::default(),
                permission_poll: Cell::default(),
            }
        })
    }

    /// The engine, for what the terminal's output tells it directly.
    #[must_use]
    pub fn engine(&self) -> &dyn ActivityEngine {
        &*self.engine
    }

    fn now(&self) -> Number {
        self.timers.now_ms().into()
    }

    fn parser(&self, session_id: &str) -> Option<Rc<dyn SessionParser>> {
        self.parsers.borrow().get(session_id).cloned()
    }

    // The life of a session.

    /// Starts to follow a session, or starts again with its new terminal.
    pub fn init_session(
        &self,
        session_id: &str,
        parser: Option<Rc<dyn SessionParser>>,
        initial_turn_active: bool,
    ) {
        if let Some(parser) = parser {
            self.parsers
                .borrow_mut()
                .insert(session_id.to_owned(), parser);
        }
        self.open_work.borrow_mut().forget(session_id);
        self.engine.init_session(session_id, initial_turn_active);
        self.pty_tracker.clear_session(session_id);
        if let Some(watcher) = &self.shell_watcher {
            watcher.register_session(session_id);
        }
    }

    /// Stops following what the session does. Its events, usage and ids stay.
    pub fn clear_session_tracking(&self, session_id: &str) {
        self.engine.delete_session(session_id);
        self.last_seen_open_at_ms.borrow_mut().remove(session_id);
        self.open_work.borrow_mut().forget(session_id);
        self.reported_shell_outputs.borrow_mut().remove(session_id);
        self.pty_tracker.clear_session(session_id);
        self.plan_modes.borrow_mut().remove_session(session_id);
        self.plan_approvals.clear(session_id);
        if let Some(watcher) = &self.shell_watcher {
            watcher.unregister_session(session_id);
        }
        self.no_longer_waits_for_permission(session_id);
    }

    /// Forgets a session.
    pub fn remove_session(&self, session_id: &str) {
        self.usage.borrow_mut().remove_session(session_id);
        self.reported_shell_outputs.borrow_mut().remove(session_id);
        self.earlier_tool_calls.borrow_mut().remove(session_id);
        self.events.borrow_mut().shift_remove(session_id);
        self.parsers.borrow_mut().remove(session_id);
        self.agent_id_checked.borrow_mut().remove(session_id);
        self.reported_agent_ids.borrow_mut().remove(session_id);
        self.conversation_switches
            .borrow_mut()
            .remove_session(session_id);
        self.status_seen.borrow_mut().remove(session_id);
        self.pull_requests.borrow_mut().remove_session(session_id);
        self.pushes.borrow_mut().remove_session(session_id);
        self.clear_session_tracking(session_id);
    }

    /// Stops every timer. The telemetry does nothing by itself any more.
    pub fn dispose(&self) {
        for timer in [self.idle_sweep.take(), self.permission_poll.take()]
            .into_iter()
            .flatten()
        {
            self.timers.clear(timer);
        }
        self.user_interrupts.dispose();
        self.pty_tracker.dispose();
        self.plan_approvals.dispose();
        if let Some(watcher) = &self.shell_watcher {
            watcher.dispose();
        }
        self.engine.dispose();
    }

    /// Writes the session's end to its log, once.
    pub fn emit_session_end(&self, session_id: &str) {
        self.plan_approvals.end(session_id);
        let log = self.event_log(session_id);
        let has_ended = log
            .borrow()
            .back()
            .is_some_and(|event| event.r#type == EventType::SessionEnd);
        if has_ended {
            return;
        }
        let event = new_event(self.timers.now_ms(), EventType::SessionEnd);
        log.borrow_mut().push_back(Rc::new(event.clone()));
        self.host.on_event(session_id, &event);
    }

    // The agent's process.

    /// Whether anything looks for a terminal whose agent is gone.
    #[must_use]
    pub const fn has_agent_absence_sweep(&self) -> bool {
        self.shell_watcher.is_some()
    }

    pub fn request_agent_absence_check(&self, session_id: &str) {
        if let Some(watcher) = &self.shell_watcher {
            watcher.request_agent_absence_check(session_id);
        }
    }

    pub fn cancel_agent_absence_check(&self, session_id: &str) {
        if let Some(watcher) = &self.shell_watcher {
            watcher.cancel_agent_absence_check(session_id);
        }
    }

    // The idle sweep.

    #[must_use]
    pub const fn idle_timeout_minutes(&self) -> f64 {
        self.idle_timeout_minutes.get()
    }

    /// Pauses a session that was idle for this long. `0` pauses none.
    pub fn set_idle_timeout(&self, minutes: f64) {
        self.idle_timeout_minutes.set(minutes);
        if let Some(sweep) = self.idle_sweep.take() {
            self.timers.clear(sweep);
        }
        if minutes > 0.0 {
            let this = self.this.clone();
            let sweep = self.timers.every(IDLE_SWEEP, move || {
                if let Some(telemetry) = this.upgrade() {
                    telemetry.check_idle_timeouts();
                }
            });
            self.idle_sweep.set(Some(sweep));
        }
    }

    /// The computer these sessions run on can be reached again, so the time it could not is no idle time. The
    /// background shells get their whole time again too, because what they did meanwhile is only read now.
    pub fn note_link_restored<Id: AsRef<str>>(&self, session_ids: impl IntoIterator<Item = Id>) {
        let now = self.now();
        for session_id in session_ids {
            let session_id = session_id.as_ref();
            let Some(state) = self.engine.state(session_id) else {
                continue;
            };
            if state.activity == ActivityState::Idle && is_set(state.idle_timestamp).is_some() {
                self.engine.set_idle_timestamp(session_id, now.get());
            }
            self.engine.mark_thinking_signal(session_id);
            self.engine.mark_background_shells_alive(session_id);
        }
    }

    fn check_idle_timeouts(&self) {
        let minutes = self.idle_timeout_minutes.get();
        if minutes <= 0.0 {
            return;
        }
        let timeout_ms = minutes * 60_000.0;
        let now = self.timers.now_ms();
        let mut visited = HashSet::new();
        let mut to_visit = self.engine.session_ids().into_iter();
        while let Some(session_id) = to_visit.next() {
            if !visited.insert(session_id.clone()) {
                continue;
            }
            let Some(state) = self.engine.state(&session_id) else {
                continue;
            };
            if state.activity != ActivityState::Idle
                || !self.host.is_session_running(&session_id)
                || self.host.is_idle_timeout_exempt(&session_id)
            {
                continue;
            }
            if self.host.is_task_open(&session_id) {
                self.last_seen_open_at_ms
                    .borrow_mut()
                    .insert(session_id, now);
                continue;
            }
            let Some(idle_since) = is_set(state.idle_timestamp) else {
                continue;
            };
            let seen_open_at = self.last_seen_open_at_ms.borrow().get(&session_id).copied();
            let idle_start = seen_open_at.map_or(idle_since.get(), |seen_open_at| {
                idle_since.get().max(seen_open_at + IDLE_SWEEP_MS)
            });
            if now - idle_start > timeout_ms {
                self.host.request_suspend(&session_id);
                self.host.on_idle_timeout(&session_id);
                // Pausing one session can remove others and add new ones. The sweep passes over the first
                // kind and visits the second.
                to_visit = self.engine.session_ids().into_iter();
            }
        }
    }

    // Permission prompts.

    fn activity_changed(&self, session_id: &str, activity: ActivityState, reason: &ActivityReason) {
        self.host.on_activity_change(session_id, activity, reason);
        self.write_debug_snapshot(session_id);
        if activity == ActivityState::Permission {
            self.waiting_for_permission
                .borrow_mut()
                .insert(session_id.to_owned());
            self.poll_permission_prompts();
        } else {
            self.no_longer_waits_for_permission(session_id);
        }
    }

    fn no_longer_waits_for_permission(&self, session_id: &str) {
        let mut waiting = self.waiting_for_permission.borrow_mut();
        if waiting.shift_remove(session_id)
            && waiting.is_empty()
            && let Some(poll) = self.permission_poll.take()
        {
            self.timers.clear(poll);
        }
    }

    fn poll_permission_prompts(&self) {
        if self.permission_poll.get().is_some() {
            return;
        }
        let this = self.this.clone();
        let poll = self.timers.every(PERMISSION_REJECTION_POLL, move || {
            if let Some(telemetry) = this.upgrade() {
                telemetry.check_rejected_permission_prompts();
            }
        });
        self.permission_poll.set(Some(poll));
    }

    /// No hook says that the user refused a tool call, and the transcript does.
    fn check_rejected_permission_prompts(&self) {
        let waiting: Vec<String> = self
            .waiting_for_permission
            .borrow()
            .iter()
            .cloned()
            .collect();
        for session_id in waiting {
            let state = self.engine.state(&session_id);
            let Some(state) = state.filter(|state| state.permission_pending) else {
                continue;
            };
            let Some(tool_id) = state.permission_awaited_tool_id else {
                continue;
            };
            if !self.host.is_session_running(&session_id) {
                continue;
            }
            let since = state.needs_user_since.unwrap_or(Number::ZERO);
            let rejected = self
                .host
                .rejected_permission_tools(&session_id, &[&tool_id], since);
            if rejected.contains(&tool_id) {
                self.engine.mark_permission_rejected(&session_id, &tool_id);
                self.open_work
                    .borrow_mut()
                    .close_tool_call_by_id(&session_id, &tool_id);
            }
        }
    }

    // The agent's status line.

    /// Takes a whole status report. It may name the agent's session id, and a growing token count shows that
    /// the agent works.
    pub fn process_status_update(&self, session_id: &str, usage: SessionUsage) {
        self.capture_first_status_id(session_id, &usage);
        let Some(conversation_switched) = self.capture_status_id(session_id, &usage) else {
            return;
        };
        let is_first_status = self.status_seen.borrow_mut().insert(session_id.to_owned());
        let output_tokens = usage.context_window.total_output_tokens;
        let output_grew = !is_first_status && !conversation_switched && {
            let held = self.usage.borrow();
            let previous = held.session_usage(session_id);
            previous
                .is_some_and(|previous| output_tokens > previous.context_window.total_output_tokens)
        };
        self.replace_usage(session_id, usage);
        self.follow_output_tokens(session_id, output_grew);
    }

    /// An id that counts only while the session has none.
    fn capture_first_status_id(&self, session_id: &str, usage: &SessionUsage) {
        let Some(first_id) = set_text(usage.first_capture_session_id.as_deref()) else {
            return;
        };
        if self.reported_agent_id(session_id).is_some()
            || set_text(self.host.agent_session_id_of(session_id).as_deref()).is_some()
        {
            return;
        }
        self.report_agent_id(
            session_id,
            first_id,
            AgentSessionIdReport::from_source(SessionIdCaptureSource::StatusFirst),
        );
    }

    /// Whether the report belongs to another conversation than the last one. `None` when it waits for the
    /// hook that says so.
    fn capture_status_id(&self, session_id: &str, usage: &SessionUsage) -> Option<bool> {
        let Some(status_id) = set_text(usage.session_id.as_deref()) else {
            self.agent_id_checked
                .borrow_mut()
                .insert(session_id.to_owned());
            return Some(false);
        };
        let previous_id = self.reported_agent_id(session_id);
        if previous_id.as_deref() == Some(status_id) {
            return Some(false);
        }
        let had_id = previous_id.is_some();
        if had_id && self.reads_session_start_hooks(session_id) {
            let mut switches = self.conversation_switches.borrow_mut();
            if switches.admit(session_id, status_id, usage) == StatusIdVerdict::Hold {
                return None;
            }
        }
        self.report_agent_id(
            session_id,
            status_id,
            AgentSessionIdReport::from_source(SessionIdCaptureSource::Status),
        );
        Some(had_id)
    }

    fn replace_usage(&self, session_id: &str, mut usage: SessionUsage) {
        usage.tool_call_count = Some(self.all_tool_calls(session_id));
        let held = self
            .usage
            .borrow_mut()
            .replace_session_usage(session_id, usage)
            .clone();
        self.host.on_usage_change(session_id, &held);
        let caught_up = self.usage.borrow_mut().take_sessions_caught_up_to_reset();
        self.report_usage_again(&caught_up);
        let refilled = self.usage.borrow_mut().record_known_window(
            Some(&held.model.id),
            held.context_window.context_window_size,
        );
        self.report_usage_again(&refilled);
    }

    fn follow_output_tokens(&self, session_id: &str, output_grew: bool) {
        let state = self.engine.state_or_new(session_id);
        if !output_grew {
            return;
        }
        match state.activity {
            ActivityState::Thinking if !state.idle_hint_pending => {
                self.engine.mark_thinking_signal(session_id);
            }
            ActivityState::Idle if !state.idle_authoritative => {
                let idle_since = is_set(state.idle_timestamp);
                if idle_since
                    .is_some_and(|idle_since| self.timers.now_ms() - idle_since.get() > 1_000.0)
                {
                    self.engine.force_thinking(session_id, true);
                }
            }
            _ => {}
        }
    }

    // The agent's session id.

    fn reported_agent_id(&self, session_id: &str) -> Option<String> {
        self.reported_agent_ids.borrow().get(session_id).cloned()
    }

    fn reads_session_start_hooks(&self, session_id: &str) -> bool {
        self.parser(session_id)
            .is_some_and(|parser| parser.reads_session_start_hooks())
    }

    fn record_agent_id(&self, session_id: &str, agent_session_id: &str) {
        self.reported_agent_ids
            .borrow_mut()
            .insert(session_id.to_owned(), agent_session_id.to_owned());
        self.conversation_switches
            .borrow_mut()
            .adopt(session_id, agent_session_id);
    }

    fn report_agent_id(
        &self,
        session_id: &str,
        agent_session_id: &str,
        report: AgentSessionIdReport,
    ) {
        self.agent_id_checked
            .borrow_mut()
            .insert(session_id.to_owned());
        self.record_agent_id(session_id, agent_session_id);
        self.host
            .on_agent_session_id(session_id, agent_session_id, report);
    }

    /// Whether the search for the agent's session id is over.
    #[must_use]
    pub fn has_agent_session_id(&self, session_id: &str) -> bool {
        self.agent_id_checked.borrow().contains(session_id)
    }

    /// An id was found, by a way that is not a hook or the status line.
    pub fn notify_agent_session_id(
        &self,
        session_id: &str,
        agent_session_id: &str,
        source: SessionIdCaptureSource,
    ) {
        if !self.has_agent_session_id(session_id) {
            self.report_agent_id(
                session_id,
                agent_session_id,
                AgentSessionIdReport::from_source(source),
            );
        }
    }

    /// An id was worked out. The agent's own report is still waited for.
    pub fn notify_inferred_agent_session_id(&self, session_id: &str, inferred_id: &str) {
        if self.has_agent_session_id(session_id) {
            return;
        }
        let report = AgentSessionIdReport {
            inferred: true,
            ..AgentSessionIdReport::from_source(SessionIdCaptureSource::Index)
        };
        self.host
            .on_agent_session_id(session_id, inferred_id, report);
    }

    /// Looks for the agent's session id on new lines of the hook log.
    pub fn capture_hook_session_ids<Line: AsRef<str>>(&self, session_id: &str, lines: &[Line]) {
        let Some(parser) = self.parser(session_id) else {
            return;
        };
        for line in lines {
            if self.has_agent_session_id(session_id) {
                return;
            }
            let context =
                hook_line::hook_context_of(line.as_ref()).filter(|context| !context.is_empty());
            let captured = context
                .and_then(|context| parser.session_id_from_hook(&context))
                .filter(|id| !id.is_empty());
            if let Some(captured) = captured {
                let report = AgentSessionIdReport::from_source(SessionIdCaptureSource::Hook);
                self.report_agent_id(session_id, &captured, report);
            }
        }
    }

    /// Looks for a session start on new lines of the hook log. It can move the conversation to another id.
    pub fn note_session_start_hooks<Line: AsRef<str>>(&self, session_id: &str, lines: &[Line]) {
        let Some(parser) = self
            .parser(session_id)
            .filter(|parser| parser.reads_session_start_hooks())
        else {
            return;
        };
        for line in lines {
            let Some(start) = parser.session_start_of_line(line.as_ref()) else {
                continue;
            };
            let new_id = start.agent_session_id.as_str();
            if let Some(path) = set_text(start.transcript_path.as_deref()) {
                self.host
                    .on_session_start_transcript_path(session_id, new_id, path);
            }
            if !start.moves_conversation {
                continue;
            }
            let current_id = self.reported_agent_id(session_id);
            if parser.follows_session_start_moves() {
                let known_id = current_id.or_else(|| self.host.agent_session_id_of(session_id));
                if known_id.is_some_and(|known_id| known_id != new_id) {
                    self.record_agent_id(session_id, new_id);
                    let report = AgentSessionIdReport {
                        conversation_moved: true,
                        ..AgentSessionIdReport::from_source(SessionIdCaptureSource::Hook)
                    };
                    self.host.on_agent_session_id(session_id, new_id, report);
                }
                continue;
            }
            let checks_first = start.in_background_session && parser.confirms_background_moves();
            match current_id.filter(|current_id| checks_first && current_id != new_id) {
                Some(current_id) => {
                    let background_move = BackgroundMove {
                        session_id: session_id.to_owned(),
                        from: current_id,
                        to: new_id.to_owned(),
                    };
                    self.check_background_move(Rc::new(background_move), 0);
                }
                None => self.confirm_conversation_move(session_id, new_id),
            }
        }
    }

    fn confirm_conversation_move(&self, session_id: &str, agent_session_id: &str) {
        let current_id = self.reported_agent_id(session_id);
        let held_usage = self.conversation_switches.borrow_mut().confirm(
            session_id,
            agent_session_id,
            current_id.as_deref(),
        );
        if let Some(held_usage) = held_usage {
            self.process_status_update(session_id, held_usage);
        }
    }

    /// A background session started. It is the conversation gone on, or a copy beside it, and the files that
    /// tell the two apart come a little later.
    fn check_background_move(&self, background_move: Rc<BackgroundMove>, attempt: usize) {
        let BackgroundMove {
            session_id,
            from,
            to,
        } = &*background_move;
        let is_followed = self.parsers.borrow().contains_key(session_id);
        if !is_followed || self.reported_agent_id(session_id).as_ref() != Some(from) {
            return;
        }
        let (this, answered) = (self.this.clone(), background_move.clone());
        let done = Box::new(move |moved| {
            if let Some(telemetry) = this.upgrade() {
                telemetry.background_move_checked(answered, attempt, moved);
            }
        });
        self.host
            .confirm_background_move(session_id, from, to, done);
    }

    fn background_move_checked(
        &self,
        background_move: Rc<BackgroundMove>,
        attempt: usize,
        moved: bool,
    ) {
        if moved {
            let BackgroundMove {
                session_id,
                from,
                to,
            } = &*background_move;
            if self.reported_agent_id(session_id).as_ref() == Some(from) {
                self.confirm_conversation_move(session_id, to);
            }
            return;
        }
        let next = attempt + 1;
        if let Some(wait) = BACKGROUND_MOVE_CHECK_WAITS.get(next) {
            let this = self.this.clone();
            self.timers.after(*wait, move || {
                if let Some(telemetry) = this.upgrade() {
                    telemetry.check_background_move(background_move, next);
                }
            });
        }
    }

    // The terminal's output.

    /// The terminal printed something.
    pub fn notify_pty_data(&self, session_id: &str) {
        self.user_interrupts.cancel_idle_prompt(session_id);
        self.pty_tracker.on_data(session_id);
    }

    /// The agent's hooks wrote something.
    pub fn notify_hook_lines(&self, session_id: &str) {
        self.user_interrupts.cancel_idle_prompt(session_id);
    }

    /// The agent's prompt is on the screen.
    pub fn notify_pty_idle(&self, session_id: &str) {
        if !self.pty_tracker.is_suppressed(session_id) {
            self.pty_tracker.on_idle_detected(session_id);
            return;
        }
        let ends_turn = |parser: Rc<dyn SessionParser>| parser.idle_prompt_ends_open_turn();
        if self.parser(session_id).is_some_and(ends_turn) {
            self.user_interrupts
                .notify(session_id, UserInterruptReason::IdlePrompt);
        }
    }

    /// Whether the session's activity is read from its output now.
    #[must_use]
    pub fn is_activity_read_from_output(&self, session_id: &str) -> bool {
        let source = self
            .parser(session_id)
            .and_then(|parser| parser.activity_source());
        matches!(
            source,
            Some(ActivitySource::Pty | ActivitySource::HooksAndPty)
        ) && !self.pty_tracker.is_suppressed(session_id)
    }

    /// The session's output is not read any more.
    pub fn suppress_pty(&self, session_id: &str) {
        self.pty_tracker.suppress(session_id);
    }

    /// The user pressed Ctrl+C in the terminal.
    pub fn notify_user_interrupt(&self, session_id: &str) {
        self.user_interrupts
            .notify(session_id, UserInterruptReason::UserCtrlC);
    }

    fn pty_shows_thinking(&self, session_id: &str) {
        self.push_new_event(
            session_id,
            EventType::Prompt,
            PromptReason::PtyActivity.as_str(),
        );
        self.engine.force_thinking(session_id, false);
    }

    fn pty_shows_idle(&self, session_id: &str, reason: IdleReason) {
        self.push_new_event(session_id, EventType::Idle, reason.as_str());
        self.engine
            .force_idle(session_id, self.tracks_background_shells(session_id));
    }

    /// Sets the activity, for an agent whose own files say what it does.
    pub fn force_activity(&self, session_id: &str, activity: Activity) {
        match activity {
            Activity::Thinking => self.pty_shows_thinking(session_id),
            Activity::Idle if self.tracks_background_shells(session_id) => {
                let event = self.new_event(EventType::Idle, IdleReason::Prompt.as_str());
                self.ingest_events(session_id, vec![event], true);
            }
            Activity::Idle => {
                self.push_new_event(session_id, EventType::Idle, IdleReason::Prompt.as_str());
                self.engine.force_idle(session_id, false);
            }
        }
    }

    fn tracks_background_shells(&self, session_id: &str) -> bool {
        self.engine
            .state(session_id)
            .is_some_and(|state| state.shell_count() > 0)
    }

    // The usage.

    /// Merges a part of a report into the session's usage.
    pub fn set_session_usage(&self, session_id: &str, patch: SessionUsagePatch) {
        self.usage.borrow_mut().set_session_usage(session_id, patch);
        self.report_usage(session_id);
        let caught_up = self.usage.borrow_mut().take_sessions_caught_up_to_reset();
        self.report_usage_again(&caught_up);
    }

    /// The sizes of context windows that were learned before this run, by model id.
    pub fn hydrate_known_windows<'model>(
        &self,
        entries: impl IntoIterator<Item = (&'model str, Number)>,
    ) {
        let refilled = self.usage.borrow_mut().hydrate_known_windows(entries);
        self.report_usage_again(&refilled);
    }

    /// Says how many tool calls the session's earlier runs had.
    pub fn set_earlier_tool_call_count(&self, session_id: &str, count: Number) {
        let previous = self
            .earlier_tool_calls
            .borrow_mut()
            .insert(session_id.to_owned(), count);
        if previous.unwrap_or(Number::ZERO) != count {
            self.report_usage(session_id);
        }
    }

    /// Adds what the run counted before this app took it over.
    pub fn restore_run_totals(
        &self,
        session_id: &str,
        tool_breakdown: &[PerToolStat],
        compaction_count: Number,
    ) {
        self.usage
            .borrow_mut()
            .restore_run_totals(session_id, tool_breakdown, compaction_count);
    }

    /// Names the model the session was started with, until the agent reports its own.
    pub fn seed_model_if_unreported(&self, session_id: &str, model: SessionUsageModel) {
        let is_reported = {
            let held = self.usage.borrow();
            let usage = held.session_usage(session_id);
            usage.is_some_and(|usage| !usage.model.display_name.is_empty())
        };
        if !is_reported {
            let patch = SessionUsagePatch {
                model: Some(model),
                ..SessionUsagePatch::default()
            };
            self.set_session_usage(session_id, patch);
        }
    }

    /// Says how full the context is, until the agent reports it.
    pub fn seed_occupancy_if_unknown(&self, session_id: &str, used_percentage: f64) {
        if !used_percentage.is_finite() || used_percentage <= 0.0 {
            return;
        }
        let is_known = {
            let held = self.usage.borrow();
            let window = held
                .session_usage(session_id)
                .map(|usage| usage.context_window);
            window.is_some_and(|window| {
                is_context_occupancy_known(
                    window.context_window_size.get(),
                    window.used_tokens.get(),
                    window.used_percentage.get(),
                )
            })
        };
        if !is_known {
            let window = SessionUsagePatchContextWindow {
                used_percentage: Some(used_percentage.into()),
                ..SessionUsagePatchContextWindow::default()
            };
            let patch = SessionUsagePatch {
                context_window: Some(window),
                ..SessionUsagePatch::default()
            };
            self.set_session_usage(session_id, patch);
        }
    }

    fn all_tool_calls(&self, session_id: &str) -> Number {
        let earlier = self.earlier_tool_calls.borrow().get(session_id).copied();
        self.tool_call_count(session_id) + earlier.unwrap_or(Number::ZERO)
    }

    /// Reports the session's usage, with its tool calls counted now.
    fn report_usage(&self, session_id: &str) {
        let count = self.all_tool_calls(session_id);
        let usage = self
            .usage
            .borrow_mut()
            .stamp_tool_call_count(session_id, count)
            .cloned();
        if let Some(usage) = usage {
            self.host.on_usage_change(session_id, &usage);
        }
    }

    fn report_usage_again(&self, session_ids: &[String]) {
        for session_id in session_ids {
            self.report_usage(session_id);
        }
    }

    // The events.

    /// Takes the events the agent's hooks reported. `suppresses_pty` is `false` for events that do not prove
    /// the hooks work, so the session's output is read on.
    pub fn ingest_events(&self, session_id: &str, events: Vec<SessionEvent>, suppresses_pty: bool) {
        let admitted = events
            .into_iter()
            .flat_map(|event| self.plan_approvals.admit(session_id, event))
            .collect();
        self.process_admitted_events(session_id, admitted, suppresses_pty);
    }

    fn process_admitted_events(
        &self,
        session_id: &str,
        events: Vec<SessionEvent>,
        suppresses_pty: bool,
    ) {
        if events.is_empty() {
            return;
        }
        // Kept bug: a session that is removed by one of these events still reports the rest of them, and this
        // log is no longer its own by then.
        let log = self.event_log(session_id);
        let reads_output_first = suppresses_pty
            && self.parser(session_id).is_some_and(|parser| {
                parser.activity_source() == Some(ActivitySource::HooksAndPty)
            });
        for event in events {
            if self.ends_a_hold_that_never_opened(session_id, &event) {
                continue;
            }
            let event = Rc::new(event);
            log.borrow_mut().push_back(Rc::clone(&event));
            self.host.on_event(session_id, &event);
            if self.engine.is_internal_agent_event(session_id, &event) {
                self.engine.process_event(session_id, &event);
                continue;
            }
            self.read_event(session_id, &event, reads_output_first);
            self.follow_event(session_id, &event);
        }
        // Kept bug: the log is cut here and nowhere else, so it is longer within a batch.
        self.cut_log(session_id, &log);
    }

    /// Leaves the newest events of `log`. A batch that is still adding to it goes on with the uncut one, as in
    /// the original.
    fn cut_log(&self, session_id: &str, log: &EventLog) {
        let excess = log.borrow().len().saturating_sub(MAX_EVENTS_PER_SESSION);
        if excess == 0 {
            return;
        }
        let mut logs = self.events.borrow_mut();
        let is_kept = logs
            .get(session_id)
            .is_some_and(|kept| Rc::ptr_eq(kept, log));
        // The caller has the other one.
        if is_kept && Rc::strong_count(log) == 2 {
            log.borrow_mut().drain(..excess);
            return;
        }
        let newest = log.borrow().range(excess..).cloned().collect();
        logs.insert(session_id.to_owned(), Rc::new(RefCell::new(newest)));
    }

    /// What an event says besides the activity.
    fn read_event(&self, session_id: &str, event: &SessionEvent, reads_output_first: bool) {
        {
            let mut usage = self.usage.borrow_mut();
            usage.record_tool_event(session_id, event);
            if event.r#type == EventType::Compact {
                usage.record_compaction(session_id);
            }
        }
        if reads_output_first && starts_work(event) {
            self.pty_tracker.suppress(session_id);
        }
        self.plan_modes
            .borrow_mut()
            .note(session_id, event, self.timers.now_ms());
        if event.r#type == EventType::ToolEnd
            && event.tool.as_deref() == Some(AgentTool::ExitPlanMode.as_str())
        {
            self.host.on_plan_exit(session_id);
        }
        let is_pull_request =
            self.pull_requests
                .borrow_mut()
                .detect(session_id, event, &*self.commands);
        if is_pull_request {
            self.host.on_pull_request_candidate(session_id);
        }
        let pushed = self
            .pushes
            .borrow_mut()
            .detect(session_id, event, &*self.commands);
        if let Some(branch) = pushed {
            self.host.on_branch_pushed(session_id, &branch);
        }
        if let Some(urls) = event.urls.as_deref().filter(|urls| !urls.is_empty()) {
            self.host
                .on_artifact_published(session_id, urls, event.urls_title.as_deref());
        } else if event.urls_missing == Some(true) {
            self.host.on_artifact_published_without_link(session_id);
        }
    }

    /// Gives an event to the engine, and keeps the open work in step with it.
    fn follow_event(&self, session_id: &str, event: &SessionEvent) {
        let is_shell_start = event.r#type == EventType::BackgroundShellStart;
        // The engine closes the call that moved to the background, so this is asked before.
        let moved_from_foreground = is_shell_start
            && event.tool_id.as_ref().is_some_and(|tool_id| {
                let state = self.engine.state(session_id);
                state.is_some_and(|state| state.pending_tool_ids.contains(tool_id))
            });
        if event.r#type == EventType::Prompt
            && event.detail.as_deref() != Some(PromptReason::PtyActivity.as_str())
            && self
                .user_interrupts
                .note_prompt_submitted(session_id, event.ts.get())
        {
            self.open_work.borrow_mut().note_interrupted(session_id);
        }
        self.engine.process_event(session_id, event);
        self.open_work.borrow_mut().observe(session_id, event);
        let Some(shell_id) = named_shell_id_of(event).filter(|_| is_shell_start) else {
            if let Some(watcher) = &self.shell_watcher
                && (is_shell_start || event.r#type == EventType::ToolStart)
            {
                // The watcher may have seen this command's shell already.
                watcher.note_command_announced(session_id);
            }
            return;
        };
        let state = self.engine.state(session_id).unwrap_or_default();
        if state.background_shell_ids.contains(shell_id) {
            self.open_work.borrow_mut().note_holding_shell(
                session_id,
                shell_id,
                self.timers.now_ms(),
                event.expires_after_ms.map(Number::get),
            );
        }
        if let Some(path) = event
            .shell_output_path
            .as_ref()
            .filter(|path| !path.is_empty())
        {
            let mut outputs = self.reported_shell_outputs.borrow_mut();
            let of_session = outputs.entry(session_id.to_owned()).or_default();
            of_session.insert(shell_id.to_owned(), path.clone());
        }
        if let Some(watcher) = &self.shell_watcher {
            watcher.note_background_shell_started(session_id, shell_id, moved_from_foreground);
        }
    }

    /// An agent reports the end of its background work after every turn, also when there was none.
    fn ends_a_hold_that_never_opened(&self, session_id: &str, event: &SessionEvent) -> bool {
        if event.r#type != EventType::BackgroundShellEnd
            || event.detail.as_deref() != Some(BACKGROUND_HOLD_ID)
        {
            return false;
        }
        let is_tracked = |state: EngineState| state.tracks_shell(BACKGROUND_HOLD_ID);
        if self.engine.state(session_id).is_some_and(is_tracked) {
            return false;
        }
        let open = self.open_work.borrow().get(session_id).background_shells;
        !open.iter().any(|shell| shell.id == BACKGROUND_HOLD_ID)
    }

    fn event_log(&self, session_id: &str) -> EventLog {
        let mut logs = self.events.borrow_mut();
        logs.entry(session_id.to_owned()).or_default().clone()
    }

    fn new_event(&self, event_type: EventType, detail: &str) -> SessionEvent {
        SessionEvent {
            detail: Some(detail.to_owned()),
            ..new_event(self.timers.now_ms(), event_type)
        }
    }

    /// Writes an event the app made up to the log.
    fn push_new_event(&self, session_id: &str, event_type: EventType, detail: &str) {
        self.push_event(session_id, &self.new_event(event_type, detail));
    }

    fn push_event(&self, session_id: &str, event: &SessionEvent) {
        self.event_log(session_id)
            .borrow_mut()
            .push_back(Rc::new(event.clone()));
        if event.r#type == EventType::Interrupted {
            self.open_work.borrow_mut().note_interrupted(session_id);
        }
        self.host.on_event(session_id, event);
    }

    // Background shells.

    fn end_shell(&self, session_id: &str, shell_id: &str, source: Option<ShellEndSource>) {
        self.push_new_event(session_id, EventType::BackgroundShellEnd, shell_id);
        self.engine
            .mark_background_shell_ended(session_id, Some(shell_id), source);
    }

    fn close_shell(&self, session_id: &str, shell_id: &str) {
        self.open_work
            .borrow_mut()
            .close_shells(session_id, [shell_id]);
    }

    fn expired_holders(&self, session_id: &str) -> Vec<String> {
        let latest = self.timers.now_ms() - HOLDER_EXPIRY_GRACE_MS;
        self.open_work
            .borrow()
            .expired_shell_ids(session_id, latest)
    }

    /// While the session's computer cannot be reached, no end of a shell and no later limit can arrive.
    fn end_expired_holders(&self, session_id: &str) {
        if self.host.is_activity_held(session_id) {
            let now = self.timers.now_ms();
            self.open_work.borrow_mut().defer_expiry(session_id, now);
            return;
        }
        for shell_id in self.expired_holders(session_id) {
            let state = self.engine.state(session_id).unwrap_or_default();
            if state.tracks_shell(&shell_id) {
                self.end_shell(session_id, &shell_id, Some(ShellEndSource::Expired));
            }
            self.close_shell(session_id, &shell_id);
        }
    }

    /// The agent says that these shells are services, so they hold the session no longer.
    #[must_use]
    pub fn mark_background_shells_as_services(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>> {
        let outcomes = self
            .engine
            .mark_background_shells_as_services(session_id, shell_ids)?;
        // One the engine does not know closes too. The engine can have let it go while the list of open work kept it,
        // and one that has not started is not in that list.
        let named = shell_ids.iter().map(String::as_str);
        self.open_work.borrow_mut().close_shells(session_id, named);
        Some(outcomes)
    }

    /// The background shells that hold the session active.
    #[must_use]
    pub fn held_background_shell_ids(&self, session_id: &str) -> Vec<String> {
        let state = self.engine.state(session_id);
        state.unwrap_or_default().background_shell_ids
    }

    /// What the session has under way, without what must have ended by its own time limit.
    #[must_use]
    pub fn open_work(&self, session_id: &str) -> OpenWork {
        let mut work = self.open_work.borrow().get(session_id);
        let expired = self.expired_holders(session_id);
        work.background_shells
            .retain(|shell| !expired.contains(&shell.id));
        work
    }

    // Pull requests, pushes and plans.

    #[must_use]
    pub fn has_pending_pull_request_command(&self, session_id: &str) -> bool {
        self.pull_requests.borrow().has_pending(session_id)
    }

    pub fn clear_pending_pull_request_command(&self, session_id: &str) {
        self.pull_requests.borrow_mut().clear_pending(session_id);
    }

    /// The branch of a push whose end was not seen, which is then forgotten.
    pub fn take_pending_pushed_branch(&self, session_id: &str) -> Option<String> {
        self.pushes.borrow_mut().take_pending(session_id)
    }

    #[must_use]
    pub fn had_left_plan_mode_by(&self, session_id: &str, at_ms: f64) -> bool {
        self.plan_modes
            .borrow()
            .had_left_plan_mode_by(session_id, at_ms)
    }

    #[must_use]
    pub fn reported_plan_mode(&self, session_id: &str) -> Option<bool> {
        self.plan_modes.borrow().reported_plan_mode(session_id)
    }

    // What is known.

    /// Every session's usage, in the order the sessions first reported.
    #[must_use]
    pub fn usage_cache(&self) -> IndexMap<String, SessionUsage> {
        self.usage.borrow().usage_cache().clone()
    }

    /// One session's part of [`Self::usage_cache`].
    #[must_use]
    pub fn usage_of_session(&self, session_id: &str) -> Option<SessionUsage> {
        self.usage.borrow().session_usage(session_id).cloned()
    }

    #[must_use]
    pub fn reported_transcript_path(&self, session_id: &str) -> Option<String> {
        let held = self.usage.borrow();
        held.session_usage(session_id)?.transcript_path.clone()
    }

    /// The output file the agent named for a background command, as the agent wrote it.
    #[must_use]
    pub fn reported_shell_output_path(&self, session_id: &str, shell_id: &str) -> Option<String> {
        let outputs = self.reported_shell_outputs.borrow();
        outputs.get(session_id)?.get(shell_id).cloned()
    }

    #[must_use]
    pub fn first_reported_effort(&self, session_id: &str) -> Option<String> {
        let held = self.usage.borrow();
        held.first_reported_effort(session_id).map(str::to_owned)
    }

    #[must_use]
    pub fn tool_call_count(&self, session_id: &str) -> Number {
        self.usage.borrow().tool_call_count(session_id)
    }

    #[must_use]
    pub fn tool_breakdown(&self, session_id: &str) -> Vec<PerToolStat> {
        self.usage.borrow().tool_breakdown(session_id)
    }

    #[must_use]
    pub fn compaction_count(&self, session_id: &str) -> Number {
        self.usage.borrow().compaction_count(session_id)
    }

    #[must_use]
    pub fn activity_cache(&self) -> IndexMap<String, ActivityState> {
        let activity_of = |session_id: String| {
            let state = self.engine.state(&session_id)?;
            Some((session_id, state.activity))
        };
        self.engine
            .session_ids()
            .into_iter()
            .filter_map(activity_of)
            .collect()
    }

    #[must_use]
    pub fn activity_reasons_cache(&self) -> IndexMap<String, ActivityReason> {
        let reason_of = |session_id: String| {
            let reason = self.engine.activity_reason(&session_id)?;
            Some((session_id, reason))
        };
        self.engine
            .session_ids()
            .into_iter()
            .filter_map(reason_of)
            .collect()
    }

    #[must_use]
    pub fn session_activity(&self, session_id: &str) -> Option<ActivityState> {
        self.engine.state(session_id).map(|state| state.activity)
    }

    #[must_use]
    pub fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        self.engine.activity_reason(session_id)
    }

    #[must_use]
    pub fn activity_stats_snapshot(&self, session_id: &str) -> Option<ActivityStatsSnapshot> {
        self.engine.stats_snapshot(session_id)
    }

    /// Counts the events that started work, so a caller can tell one turn from the next.
    #[must_use]
    pub fn work_serial(&self, session_id: &str) -> Option<u32> {
        self.engine.state(session_id).map(|state| state.work_serial)
    }

    /// Whether the agent ended its turn, and only the background work it left holds the session.
    #[must_use]
    pub fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        self.engine.is_turn_held_by_background_work(session_id)
    }

    /// Whether the event is from an agent the CLI runs for itself.
    #[must_use]
    pub fn is_internal_agent_event(&self, session_id: &str, event: &SessionEvent) -> bool {
        self.engine.is_internal_agent_event(session_id, event)
    }

    /// Only a new turn may end this idle, and no growing token count.
    pub fn mark_idle_authoritative(&self, session_id: &str) {
        self.engine.mark_idle_authoritative(session_id);
    }

    /// Starts an idle session's idle time again. Gives back whether the session was idle.
    pub fn restart_idle_clock(&self, session_id: &str) -> bool {
        self.engine.restart_idle_clock(session_id)
    }

    /// The session's events, the oldest first.
    #[must_use]
    pub fn events_for_session(&self, session_id: &str) -> Vec<SessionEvent> {
        let log = self.events.borrow().get(session_id).cloned();
        log.map_or_else(Vec::new, |log| copies_of(&log))
    }

    /// The last of [`Self::events_for_session`], with no copy of the others.
    #[must_use]
    pub fn last_event(&self, session_id: &str) -> Option<SessionEvent> {
        let logs = self.events.borrow();
        let log = logs.get(session_id)?.borrow();
        log.back().map(|event| (**event).clone())
    }

    #[must_use]
    pub fn events_cache(&self) -> IndexMap<String, Vec<SessionEvent>> {
        let logs = self.events.borrow();
        logs.iter()
            .map(|(session_id, log)| (session_id.clone(), copies_of(log)))
            .collect()
    }

    fn write_debug_snapshot(&self, session_id: &str) {
        let Some(snapshots) = &self.debug_snapshots else {
            return;
        };
        let Some(folder) = snapshots
            .folder()
            .filter(|folder| !folder.as_os_str().is_empty())
        else {
            return;
        };
        if let Some(mut snapshot) = self.engine.stats_snapshot(session_id) {
            snapshot.recent_pty_chunks.clear();
            snapshots.write(&folder, session_id, snapshot);
        }
    }
}

fn copies_of(log: &EventLog) -> Vec<SessionEvent> {
    log.borrow().iter().map(|event| (**event).clone()).collect()
}

/// A moment, when there is one. The original reads a moment of `0` as none.
fn is_set(moment: Option<Number>) -> Option<Number> {
    moment.filter(|moment| *moment != 0.0)
}

/// A text, when there is one. The original reads an empty text as none.
fn set_text(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// The kinds of event the engine starts a turn for (`ActivityEngine.isTurnInitiatingEvent`). They are the
/// kinds the shared types call thinking.
fn starts_work(event: &SessionEvent) -> bool {
    event.r#type.known().and_then(EventType::activity) == Some(ActivityState::Thinking)
}
