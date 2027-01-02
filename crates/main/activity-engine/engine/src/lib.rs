//! Decides from an agent's events what it is doing: `src/main/activity-engine/engine/` of the original.
//!
//! [`Engine`] is the [`ActivityEngine`] that `kangentic-activity-tracking` asks for, over that crate's
//! [`Timers`]. A watchdog ends work whose end was never reported.

mod events;
mod snapshot_writer;
mod state;
#[cfg(test)]
mod tests;
mod watchdog;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::{self, Display, Formatter};
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::{
    ActivityEngine, ActivityEngineHost, BackgroundShellServiceOutcome, EndedTurn, EngineState,
    ServiceMark, ShellEndSource, TimerId, Timers, TurnEngine, TurnStartCause,
};
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshot, ActivityStatsSnapshotRecentTransition,
    ActivityStatsSnapshotRecentTransitionReasonKind as ReasonKind, AgentTool, EventType,
    IdleReason, Number, OrUnknown, SessionEvent,
};
use serde::Deserialize as _;
use serde_json::Value;

pub use events::is_turn_initiating_event;
pub use snapshot_writer::{
    ActivitySnapshotWriter, DiskSnapshotFiles, SnapshotDumps, SnapshotFiles,
};
pub use state::{PTY_CHUNK_BUCKET_MS, PTY_CHUNK_WINDOW_MS};

use state::{Counters, SessionState, TurnEndSource, count};
use watchdog::Hold;

/// How soon the watchdog asks again, while the session's computer cannot be reached.
const HELD_RECHECK_MS: f64 = 5_000.0;

/// The longest wait a JavaScript timer has. It runs a longer one at once.
const LONGEST_TIMER_MS: f64 = 2_147_483_647.0;

/// `ActivityEngineOptions`, without what the engine's owner answers.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineOptions {
    /// How long a background shell with an id may hold a session alone. Open tool calls and subagents have the
    /// same limit.
    pub bg_shell_escape_hatch_ms: f64,
    /// The same for shells without an id.
    pub bg_shell_only_grace_ms: f64,
    pub stale_thinking_timeout_ms: f64,
    /// The limit once the agent's CLI said that it waits for the user.
    pub stale_after_idle_hint_ms: f64,
    /// The limit of a turn that only a growing token count started.
    pub stale_after_heartbeat_forced_ms: f64,
    /// How long a session has to stay idle before it is reported. `0` reports it at once.
    pub idle_stability_window_ms: f64,
    /// `__KANGENTIC_DEV__`. Without it no terminal output is counted.
    pub is_development: bool,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            bg_shell_escape_hatch_ms: 300_000.0,
            bg_shell_only_grace_ms: 30_000.0,
            stale_thinking_timeout_ms: 180_000.0,
            stale_after_idle_hint_ms: 180_000.0,
            stale_after_heartbeat_forced_ms: 30_000.0,
            idle_stability_window_ms: 400.0,
            is_development: false,
        }
    }
}

/// A session's state. A step that is under way goes on with the same one when a callback removes the session or
/// starts it again. So nothing here looks a session up twice.
type Session = Rc<RefCell<SessionState>>;

/// `ActivityEngine`. The owner may call it again from within a callback, so no state is borrowed during one.
pub struct Engine {
    this: Weak<Self>,
    host: Rc<dyn ActivityEngineHost>,
    timers: Rc<Timers>,
    options: EngineOptions,
    sessions: RefCell<IndexMap<String, Session>>,
    /// The timer of each session, when it has one. An id stays here for the next timer.
    armed: RefCell<HashMap<Rc<str>, Option<TimerId>>>,
    is_disposed: Cell<bool>,
}

impl Engine {
    #[must_use]
    pub fn new(
        host: Rc<dyn ActivityEngineHost>,
        timers: Rc<Timers>,
        options: EngineOptions,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            host,
            timers,
            options,
            sessions: RefCell::default(),
            armed: RefCell::default(),
            is_disposed: Cell::default(),
        })
    }

    /// `getActivityCache`: what every session is doing.
    #[must_use]
    pub fn activities(&self) -> IndexMap<String, ActivityState> {
        let sessions = self.sessions.borrow();
        sessions
            .iter()
            .map(|(id, session)| (id.clone(), session.borrow().activity))
            .collect()
    }

    /// `adoptAnonymousBackgroundShells`: shells found running that were never reported.
    pub fn adopt_anonymous_background_shells(&self, session_id: &str, count: u32) {
        if self.is_disposed.get() || count == 0 {
            return;
        }
        let session = self.session_or_new(session_id);
        self.change(session_id, &session, &"event:bg-shells-adopted", |state| {
            state.anonymous_shell_count = state.anonymous_shell_count.saturating_add(count);
        });
    }

    fn now(&self) -> f64 {
        self.timers.now_ms()
    }

    fn session(&self, session_id: &str) -> Option<Session> {
        self.sessions.borrow().get(session_id).cloned()
    }

    /// The session, unless the engine was disposed.
    fn live_session(&self, session_id: &str) -> Option<Session> {
        if self.is_disposed.get() {
            return None;
        }
        self.session(session_id)
    }

    fn session_or_new(&self, session_id: &str) -> Session {
        if let Some(session) = self.session(session_id) {
            return session;
        }
        let mut sessions = self.sessions.borrow_mut();
        sessions.entry(session_id.to_owned()).or_default().clone()
    }

    /// Changes the state, and then looks at what the session is doing now.
    fn change(
        &self,
        session_id: &str,
        session: &Session,
        trigger: &dyn Display,
        change: impl FnOnce(&mut SessionState),
    ) {
        let delta = changed_by(session, change);
        self.reevaluate(session_id, session, trigger, delta);
    }

    fn start_turn_again(&self, session_id: &str, session: &Session) {
        let now = self.now();
        session.borrow_mut().turn_started_at = Some(now);
        self.host
            .on_turn_started(session_id, Number::new(now), TurnStartCause::PlanApproval);
    }

    fn reevaluate(
        &self,
        session_id: &str,
        session: &Session,
        trigger: &dyn Display,
        delta: Option<String>,
    ) {
        let activity = session.borrow().derived_activity();
        let becomes_idle =
            activity == ActivityState::Idle && session.borrow().activity == ActivityState::Thinking;
        if !becomes_idle || self.options.idle_stability_window_ms <= 0.0 {
            self.commit(session_id, session, activity, trigger, delta);
            return;
        }
        let now = self.now();
        {
            let mut state = session.borrow_mut();
            if delta.is_some() {
                record_step(&mut state, now, trigger, delta);
            }
            state.pending_idle_at = Some(now + self.options.idle_stability_window_ms);
        }
        self.schedule(session_id, session);
    }

    /// `commitTransition`
    fn commit(
        &self,
        session_id: &str,
        session: &Session,
        activity: ActivityState,
        trigger: &dyn Display,
        delta: Option<String>,
    ) {
        let now = self.now();
        let from = session.borrow().activity;
        if from == activity {
            if delta.is_some() {
                record_step(&mut session.borrow_mut(), now, trigger, delta);
            }
            self.report_changed_reason(session_id, session);
            self.report_held_turn_end(session_id, session);
            self.schedule(session_id, session);
            return;
        }
        {
            let mut state = session.borrow_mut();
            state.activity = activity;
            state.pending_idle_at = None;
            state.idle_timestamp = (activity == ActivityState::Idle).then_some(now);
            if !requires_user_interaction(Some(activity)) {
                state.needs_user_since = None;
            } else if !requires_user_interaction(Some(from)) {
                state.needs_user_since = Some(now);
            }
            if activity == ActivityState::Thinking {
                state.turn_end_source = None;
            }
        }
        if activity == ActivityState::Thinking && from == ActivityState::Idle {
            session.borrow_mut().turn_started_at = Some(now);
            self.host
                .on_turn_started(session_id, Number::new(now), TurnStartCause::Idle);
        }
        // The callback may have changed the state, its activity too, and taken its time.
        let now = self.now();
        let reason = {
            let mut state = session.borrow_mut();
            let reason = state.reason(now);
            state.record(transition(
                now,
                (from, activity),
                state::kind_of(&reason),
                trigger,
                delta,
            ));
            state.last_pushed_reason = Some(reason.clone());
            reason
        };
        self.host.on_activity_change(session_id, activity, &reason);
        let stopped = session.borrow().turn_end_source == Some(TurnEndSource::Stop);
        if from == ActivityState::Thinking && activity == ActivityState::Idle && stopped {
            let (turn, held_reported) = {
                let mut state = session.borrow_mut();
                state.turn_end_source = None;
                let held_reported = state.held_turn_end_serial == Some(state.work_serial);
                (ended_turn(&state), held_reported)
            };
            self.host.on_turn_ended(session_id, turn, held_reported);
        }
        self.schedule(session_id, session);
    }

    fn report_held_turn_end(&self, session_id: &str, session: &Session) {
        let turn = {
            let mut state = session.borrow_mut();
            let is_reported = state.held_turn_end_serial == Some(state.work_serial);
            if is_reported || !state.is_held_by_background_work() {
                return;
            }
            state.held_turn_end_serial = Some(state.work_serial);
            ended_turn(&state)
        };
        self.host.on_turn_ended_held(session_id, turn);
    }

    fn report_changed_reason(&self, session_id: &str, session: &Session) {
        let (activity, reason) = {
            let mut state = session.borrow_mut();
            let last = state.last_pushed_reason.as_ref();
            if last.is_some_and(|last| state.has_shape_of(last)) {
                return;
            }
            let reason = state.reason(self.now());
            state.last_pushed_reason = Some(reason.clone());
            (state.activity, reason)
        };
        self.host.on_reason_change(session_id, activity, &reason);
    }

    /// `scheduleTimer`: the session's one timer, for whatever is due next.
    fn schedule(&self, session_id: &str, session: &Session) {
        self.clear_timer(session_id);
        if self.is_disposed.get() {
            return;
        }
        let now = self.now();
        let delay = {
            let mut state = session.borrow_mut();
            let is_thinking = state.activity == ActivityState::Thinking;
            let hold = is_thinking.then(|| Hold::of(&state)).flatten();
            if hold.is_some_and(Hold::is_shells) {
                state.shell_hold_since.get_or_insert(now);
            } else {
                state.shell_hold_since = None;
            }
            match (state.pending_idle_at, hold) {
                (Some(idle_at), _) => (idle_at - now).max(10.0),
                (None, Some(hold)) => {
                    let silence = now - hold.silent_since(&state, now);
                    (hold.threshold_ms(&state, &self.options) - silence).max(50.0)
                }
                (None, None) => return,
            }
        };
        self.arm(session_id, delay);
    }

    fn arm(&self, session_id: &str, delay_ms: f64) {
        let delay_ms = if delay_ms > LONGEST_TIMER_MS {
            1.0
        } else {
            delay_ms
        };
        let delay = Duration::try_from_secs_f64(delay_ms / 1000.0).unwrap_or_default();
        let mut armed = self.armed.borrow_mut();
        let known = armed.get_key_value(session_id).map(|(id, _)| Rc::clone(id));
        let id = known.unwrap_or_else(|| Rc::from(session_id));
        let (this, timed) = (self.this.clone(), Rc::clone(&id));
        let timer = self.timers.after(delay, move || {
            if let Some(engine) = this.upgrade() {
                engine.tick(&timed);
            }
        });
        // As in the original, a timer that is replaced here still runs. `is_held` can bring that about.
        armed.insert(id, Some(timer));
    }

    fn clear_timer(&self, session_id: &str) {
        let timer = self
            .armed
            .borrow_mut()
            .get_mut(session_id)
            .and_then(Option::take);
        if let Some(timer) = timer {
            self.timers.clear(timer);
        }
    }

    /// `onTick`
    fn tick(&self, session_id: &str) {
        if let Some(timer) = self.armed.borrow_mut().get_mut(session_id) {
            *timer = None;
        }
        let Some(session) = self.live_session(session_id) else {
            return;
        };
        let now = self.now();
        let pending_idle_at = session.borrow().pending_idle_at;
        if pending_idle_at.is_some_and(|idle_at| now >= idle_at) {
            session.borrow_mut().pending_idle_at = None;
            if session.borrow().derived_activity() == ActivityState::Idle {
                self.commit(
                    session_id,
                    &session,
                    ActivityState::Idle,
                    &"timer:stability",
                    None,
                );
            } else {
                self.schedule(session_id, &session);
            }
            return;
        }
        if session.borrow().activity != ActivityState::Thinking {
            return;
        }
        let expired = {
            let state = session.borrow();
            Hold::of(&state).filter(|hold| {
                now - hold.silent_since(&state, 0.0) >= hold.threshold_ms(&state, &self.options)
            })
        };
        match expired {
            None => self.schedule(session_id, &session),
            Some(_) if self.host.is_held(session_id) => self.arm(session_id, HELD_RECHECK_MS),
            Some(hold) => self.expire(session_id, &session, hold),
        }
    }

    /// Ends work that was silent for too long.
    fn expire(&self, session_id: &str, session: &Session, hold: Hold) {
        let before = session.borrow().counters();
        self.host
            .on_synthetic_event(session_id, &idle_timeout(self.now()));
        let delta = {
            let mut state = session.borrow_mut();
            hold.reset(&mut state);
            state.idle_authoritative = false;
            before.changes_to(state.counters())
        };
        let window = self.options.idle_stability_window_ms;
        if hold.waits_until_stable() && window > 0.0 {
            session.borrow_mut().pending_idle_at = Some(self.now() + window);
            self.schedule(session_id, session);
        } else {
            self.commit(
                session_id,
                session,
                ActivityState::Idle,
                &hold.trigger(),
                delta,
            );
        }
    }

    /// `applyRetryableFailureHold` and `applyInterruptedBypass`: the agent told that nothing runs any more.
    fn end_open_work(
        &self,
        session_id: &str,
        session: &Session,
        before: Counters,
        event: &SessionEvent,
        is_retrying: bool,
    ) {
        let delta = {
            let mut state = session.borrow_mut();
            state.pending_idle_at = None;
            state.drop_pending_tools();
            if !is_retrying {
                state.release_subagents();
            }
            state.drop_holding_shells();
            state.idle_hint_pending = false;
            state.retry_failure_pending = is_retrying;
            state.turn_end_source = None;
            before.changes_to(state.counters())
        };
        if is_retrying {
            self.reevaluate(session_id, session, &EventTrigger(event), delta);
        } else if event.r#type == EventType::Interrupted {
            self.commit(
                session_id,
                session,
                ActivityState::Idle,
                &"interrupted",
                delta,
            );
        } else {
            self.commit(
                session_id,
                session,
                ActivityState::Idle,
                &EventTrigger(event),
                delta,
            );
        }
    }
}

fn changed_by(session: &Session, change: impl FnOnce(&mut SessionState)) -> Option<String> {
    let mut state = session.borrow_mut();
    let before = state.counters();
    change(&mut state);
    before.changes_to(state.counters())
}

fn ended_turn(state: &SessionState) -> EndedTurn {
    EndedTurn {
        started_at: state.turn_started_at.map(Number::new),
        work_serial: state.work_serial,
    }
}

fn transition(
    now: f64,
    (from, to): (ActivityState, ActivityState),
    reason_kind: ReasonKind,
    trigger: &dyn Display,
    delta: Option<String>,
) -> ActivityStatsSnapshotRecentTransition {
    ActivityStatsSnapshotRecentTransition {
        ts: Number::new(now),
        from,
        to,
        reason_kind,
        trigger: trigger.to_string(),
        counter_delta: delta,
    }
}

/// Records a step that changed the counters and not the activity.
fn record_step(state: &mut SessionState, now: f64, trigger: &dyn Display, delta: Option<String>) {
    let activity = state.activity;
    let reason = state.reason_kind();
    state.record(transition(
        now,
        (activity, activity),
        reason,
        trigger,
        delta,
    ));
}

/// `eventTrigger`. It is only written out for a step that is recorded.
struct EventTrigger<'event>(&'event SessionEvent);

impl Display for EventTrigger<'_> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let kind = self.0.r#type.as_str();
        match self.0.detail.as_deref() {
            None | Some("") => write!(formatter, "event:{kind}"),
            Some(detail) => write!(formatter, "event:{kind}:{detail}"),
        }
    }
}

/// The event the watchdog adds to the activity log.
fn idle_timeout(now: f64) -> SessionEvent {
    SessionEvent {
        ts: Number::new(now),
        r#type: OrUnknown::Known(EventType::Idle),
        tool: None,
        detail: Some(IdleReason::Timeout.as_str().to_owned()),
        tool_id: None,
        subagent_id: None,
        plan_mode: None,
        no_activity_hold: None,
        expires_after_ms: None,
        urls: None,
        urls_title: None,
        urls_missing: None,
        launches_subagent: None,
        detail_is_command: None,
        shell_output_path: None,
        wait_kind: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
    }
}

/// Applies the flags an event sets, after its counters.
fn update_turn(state: &mut SessionState, event: &SessionEvent, kind: EventType) {
    // An agent also compacts its conversation between two turns.
    let starts_work =
        is_turn_initiating_event(kind) && (kind != EventType::Compact || state.turn_active);
    if starts_work {
        state.turn_active = true;
        state.work_serial += 1;
        state.turn_end_source = None;
        state.turn_forced_by_heartbeat = false;
        state.pending_idle_at = None;
        state.idle_hint_pending = false;
        state.retry_failure_pending = false;
    } else if events::ends_turn(kind) {
        if kind == EventType::Idle && state.subagent_depth > 0 {
            return;
        }
        state.turn_active = false;
        state.turn_forced_by_heartbeat = false;
        // The watchdog's own idle says nothing for sure.
        let is_watchdogs =
            kind == EventType::Idle && events::has_reason(event, IdleReason::Timeout);
        if !is_watchdogs {
            state.idle_authoritative = true;
        }
        let is_stop = kind == EventType::Idle && !is_watchdogs && !events::asks_permission(event);
        state.turn_end_source = is_stop.then_some(TurnEndSource::Stop);
    } else if kind == EventType::IdleHint {
        state.idle_hint_pending = true;
        if state.idle_hint_ends_turn() {
            state.turn_active = false;
            state.turn_forced_by_heartbeat = false;
            state.idle_authoritative = true;
            state.turn_end_source = Some(TurnEndSource::IdleHint);
        }
    }
}

impl TurnEngine for Engine {
    fn state(&self, session_id: &str) -> Option<EngineState> {
        Some(self.session(session_id)?.borrow().view())
    }

    fn process_event(&self, session_id: &str, event: &SessionEvent) {
        if self.is_disposed.get() {
            return;
        }
        let session = self.session_or_new(session_id);
        let kind = event.r#type.known();
        let ends_turn = kind.is_some_and(events::ends_turn);
        let (before, answered) = {
            let mut state = session.borrow_mut();
            if state.is_internal_agent_event(event) {
                count(&mut state.compensation.internal_agent_tool_event);
                return;
            }
            let before = state.counters();
            state.update_counters(event);
            state.update_permission(event);
            if !kind.is_some_and(events::is_log_only) {
                state.last_signal_at = Some(self.now());
            }
            if let Some(kind) = kind {
                update_turn(&mut state, event, kind);
            }
            let answered = before.permission_pending && !state.permission_pending && !ends_turn;
            if answered {
                state.turn_active = true;
                state.turn_forced_by_heartbeat = false;
                state.turn_end_source = None;
                state.pending_idle_at = None;
            }
            (before, answered)
        };
        let ends_plan = kind == Some(EventType::ToolEnd)
            && event.tool.as_deref() == Some(AgentTool::ExitPlanMode.as_str());
        if answered && ends_plan {
            self.start_turn_again(session_id, &session);
        }
        if kind == Some(EventType::PlanAutoApproved) && session.borrow().turn_active {
            self.start_turn_again(session_id, &session);
        }
        match kind {
            Some(EventType::TurnRetrying) => {
                let is_retrying = {
                    let mut state = session.borrow_mut();
                    let is_retrying = !state.idle_hint_pending && state.turn_active;
                    if !is_retrying {
                        state.turn_active = false;
                        state.turn_forced_by_heartbeat = false;
                        state.clear_permission_wait();
                        state.idle_authoritative = true;
                    }
                    is_retrying
                };
                self.end_open_work(session_id, &session, before, event, is_retrying);
            }
            Some(EventType::Interrupted | EventType::TurnFailed) => {
                self.end_open_work(session_id, &session, before, event, false);
            }
            _ => {
                let delta = before.changes_to(session.borrow().counters());
                self.reevaluate(session_id, &session, &EventTrigger(event), delta);
            }
        }
    }

    fn discard_interrupted_turn_work(&self, session_id: &str) {
        if let Some(session) = self.live_session(session_id) {
            let mut state = session.borrow_mut();
            state.drop_pending_tools();
            state.release_subagents();
            state.pending_idle_at = None;
            state.idle_hint_pending = false;
            state.retry_failure_pending = false;
        }
    }
}

impl ActivityEngine for Engine {
    fn session_ids(&self) -> Vec<String> {
        self.sessions.borrow().keys().cloned().collect()
    }

    fn state_or_new(&self, session_id: &str) -> EngineState {
        self.session_or_new(session_id).borrow().view()
    }

    fn init_session(&self, session_id: &str, initial_turn_active: bool) {
        if self.is_disposed.get() {
            return;
        }
        self.clear_timer(session_id);
        let now = self.now();
        let mut state = SessionState::default();
        if initial_turn_active {
            state.turn_active = true;
            state.last_signal_at = Some(now);
            state.turn_started_at = Some(now);
            self.host
                .on_turn_started(session_id, Number::new(now), TurnStartCause::Seed);
        } else {
            state.idle_timestamp = Some(now);
            state.needs_user_since = Some(now);
        }
        let activity = state.derived_activity();
        let reason = state.reason_for(activity, now);
        state.activity = activity;
        state.last_pushed_reason = Some(reason.clone());
        let session = Rc::new(RefCell::new(state));
        self.sessions
            .borrow_mut()
            .insert(session_id.to_owned(), session.clone());
        self.host.on_activity_change(session_id, activity, &reason);
        self.schedule(session_id, &session);
    }

    fn carried_state(&self, session_id: &str) -> Option<Value> {
        let session = self.session(session_id)?;
        // Plain data, which can always be written down. Without it nobody takes the session over.
        serde_json::to_value(&*session.borrow()).ok()
    }

    fn take_over_session(&self, session_id: &str, carried: &Value) -> bool {
        if self.is_disposed.get() {
            return false;
        }
        let Ok(mut state) = SessionState::deserialize(carried) else {
            return false;
        };
        self.clear_timer(session_id);
        let now = self.now();
        // Nobody listened meanwhile, so that time was no silence.
        for heard_at in [&mut state.last_signal_at, &mut state.shell_hold_since] {
            *heard_at = heard_at.map(|_| now);
        }
        let (activity, reason) = (state.activity, state.reason(now));
        state.last_pushed_reason = Some(reason.clone());
        let session = Rc::new(RefCell::new(state));
        self.sessions
            .borrow_mut()
            .insert(session_id.to_owned(), session.clone());
        self.host.on_activity_change(session_id, activity, &reason);
        self.schedule(session_id, &session);
        true
    }

    fn delete_session(&self, session_id: &str) {
        self.clear_timer(session_id);
        self.armed.borrow_mut().remove(session_id);
        self.sessions.borrow_mut().shift_remove(session_id);
    }

    fn dispose(&self) {
        if self.is_disposed.replace(true) {
            return;
        }
        for timer in self.armed.take().into_values().flatten() {
            self.timers.clear(timer);
        }
        self.sessions.borrow_mut().clear();
    }

    fn is_internal_agent_event(&self, session_id: &str, event: &SessionEvent) -> bool {
        match self.session(session_id) {
            Some(session) => session.borrow().is_internal_agent_event(event),
            None => SessionState::default().is_internal_agent_event(event),
        }
    }

    fn force_thinking(&self, session_id: &str, forced_by_heartbeat: bool) {
        if self.is_disposed.get() {
            return;
        }
        let session = self.session_or_new(session_id);
        let now = self.now();
        let delta = changed_by(&session, |state| {
            state.turn_active = true;
            state.turn_forced_by_heartbeat = forced_by_heartbeat;
            state.turn_end_source = None;
            state.last_signal_at = Some(now);
            state.clear_permission_wait();
            state.pending_idle_at = None;
            state.idle_hint_pending = false;
            state.retry_failure_pending = false;
            count(&mut state.compensation.force_thinking);
        });
        self.commit(
            session_id,
            &session,
            ActivityState::Thinking,
            &"force-thinking",
            delta,
        );
    }

    fn force_idle(&self, session_id: &str, keep_background_shells: bool) {
        if self.is_disposed.get() {
            return;
        }
        let session = self.session_or_new(session_id);
        let delta = changed_by(&session, |state| {
            state.turn_active = false;
            state.turn_forced_by_heartbeat = false;
            state.clear_permission_wait();
            state.drop_pending_tools();
            state.release_subagents();
            if !keep_background_shells {
                state.last_signal_at = None;
                state.last_pty_output_at = None;
                state.drop_holding_shells();
                state.exempt_shells.clear();
                state.exempt_shell_tool_ids.clear();
                state.pending_service_shells.clear();
            }
            state.pending_idle_at = None;
            state.idle_hint_pending = false;
            state.retry_failure_pending = false;
            state.idle_authoritative = false;
            state.turn_end_source = None;
            count(&mut state.compensation.force_idle);
        });
        if keep_background_shells {
            self.reevaluate(session_id, &session, &"force-idle", delta);
        } else {
            self.commit(
                session_id,
                &session,
                ActivityState::Idle,
                &"force-idle",
                delta,
            );
        }
    }

    fn mark_thinking_signal(&self, session_id: &str) {
        if let Some(session) = self.live_session(session_id) {
            session.borrow_mut().last_signal_at = Some(self.now());
            if session.borrow().activity == ActivityState::Thinking {
                self.schedule(session_id, &session);
            }
        }
    }

    fn mark_idle_authoritative(&self, session_id: &str) {
        if let Some(session) = self.live_session(session_id) {
            let mut state = session.borrow_mut();
            if state.activity == ActivityState::Idle {
                state.idle_authoritative = true;
            }
        }
    }

    fn restart_idle_clock(&self, session_id: &str) -> bool {
        let idle = self
            .live_session(session_id)
            .filter(|session| session.borrow().activity == ActivityState::Idle);
        let Some(session) = idle else {
            return false;
        };
        let now = self.now();
        let (activity, reason) = {
            let mut state = session.borrow_mut();
            state.idle_timestamp = Some(now);
            if state.needs_user_since.is_some() {
                state.needs_user_since = Some(now);
            }
            // Not the session's own activity, which can still be idle when a tool runs.
            let activity = state.derived_activity();
            let reason = state.reason_for(activity, now);
            state.last_pushed_reason = Some(reason.clone());
            (activity, reason)
        };
        self.host.on_activity_change(session_id, activity, &reason);
        true
    }

    fn set_idle_timestamp(&self, session_id: &str, at_ms: f64) {
        if let Some(session) = self.session(session_id) {
            session.borrow_mut().idle_timestamp = Some(at_ms);
        }
    }

    fn mark_background_shell_ended(
        &self,
        session_id: &str,
        shell_id: Option<&str>,
        source: Option<ShellEndSource>,
    ) {
        let Some(session) = self.live_session(session_id) else {
            return;
        };
        let before = session.borrow().counters();
        if !session.borrow_mut().remove_shell(shell_id) {
            let named = session.borrow().shells.len();
            if shell_id.is_none() && named > 0 {
                tracing::warn!(
                    "[activity-engine] ignoring ambiguous anonymous bg-shell decrement for {session_id}: anon=0, named={named}"
                );
            }
            return;
        }
        let ended_by = match source {
            Some(ShellEndSource::Transcript) => "transcript",
            Some(ShellEndSource::Expired) => "expired",
            None => shell_id.unwrap_or("watcher"),
        };
        let delta = before.changes_to(session.borrow().counters());
        self.reevaluate(
            session_id,
            &session,
            &format_args!("event:bg-shell-ended:{ended_by}"),
            delta,
        );
    }

    fn mark_background_shells_alive(&self, session_id: &str) {
        if let Some(session) = self.live_session(session_id) {
            {
                let mut state = session.borrow_mut();
                if state.activity != ActivityState::Thinking || state.shell_hold_since.is_none() {
                    return;
                }
                state.shell_hold_since = Some(self.now());
            }
            self.schedule(session_id, &session);
        }
    }

    fn mark_background_shells_as_services(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>> {
        let session = self.live_session(session_id)?;
        let mut outcomes = Vec::with_capacity(shell_ids.len());
        let delta = changed_by(&session, |state| {
            for shell_id in shell_ids {
                let outcome = if state.shells.shift_remove(shell_id) {
                    state.exempt_shells.insert(shell_id.clone());
                    ServiceMark::Marked
                } else if state.exempt_shells.contains(shell_id) {
                    ServiceMark::AlreadyMarked
                } else {
                    state.remember_service_shell(shell_id);
                    ServiceMark::Pending
                };
                outcomes.push(BackgroundShellServiceOutcome {
                    shell_id: shell_id.clone(),
                    outcome,
                });
            }
        });
        let told: Vec<String> = outcomes
            .iter()
            .map(|entry| format!("{}={}", entry.shell_id, mark_name(entry.outcome)))
            .collect();
        tracing::info!(
            "[activity-engine] background shells marked as services for {session_id}: {}",
            told.join(", ")
        );
        self.reevaluate(session_id, &session, &"event:bg-shell-service:mcp", delta);
        Some(outcomes)
    }

    fn mark_permission_rejected(&self, session_id: &str, tool_id: &str) {
        let waiting = self.live_session(session_id).filter(|session| {
            let state = session.borrow();
            state.permission_pending && state.permission_awaited_tool_id.as_deref() == Some(tool_id)
        });
        if let Some(session) = waiting {
            self.change(
                session_id,
                &session,
                &"event:permission-rejected:transcript",
                |state| {
                    state.clear_permission_wait();
                    state.drop_pending_tool(tool_id);
                },
            );
        }
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        self.session(session_id).is_some_and(|session| {
            let state = session.borrow();
            state.is_held_by_background_work()
                && state.held_turn_end_serial == Some(state.work_serial)
        })
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        Some(self.session(session_id)?.borrow().reason(self.now()))
    }

    fn stats_snapshot(&self, session_id: &str) -> Option<ActivityStatsSnapshot> {
        let session = self.session(session_id)?;
        let state = session.borrow();
        let now = self.now();
        let since = |moment: Option<f64>| moment.map(|moment| Number::new(now - moment));
        let texts = |ids: &indexmap::IndexSet<String>| ids.iter().cloned().collect();
        Some(ActivityStatsSnapshot {
            session_id: session_id.to_owned(),
            activity: state.activity,
            reason: state.reason(now),
            pending_tool_count: state.pending_tool_count.into(),
            subagent_depth: state.subagent_depth.into(),
            background_shell_ids: texts(&state.shells),
            anonymous_background_shell_count: state.anonymous_shell_count.into(),
            exempt_background_shell_ids: texts(&state.exempt_shells),
            turn_active: state.turn_active,
            permission_pending: state.permission_pending,
            permission_awaited_tool_id: state.permission_awaited_tool_id.clone(),
            permission_wait_kind: state.permission_wait_kind.clone(),
            ms_since_last_signal: since(state.last_signal_at),
            last_signal_at: state.last_signal_at.map(Number::new),
            last_pty_output_at: state.last_pty_output_at.map(Number::new),
            ms_since_pty_output: since(state.last_pty_output_at),
            pending_idle_armed: state.pending_idle_at.is_some(),
            needs_user_since: state.needs_user_since.map(Number::new),
            idle_hint_pending: state.idle_hint_pending,
            retry_failure_pending: state.retry_failure_pending,
            recent_transitions: state.recent_transitions.iter().cloned().collect(),
            compensation_counters: state.compensation.clone(),
            recent_pty_chunks: state.recent_pty_chunks.clone(),
        })
    }

    fn mark_pty_output(&self, session_id: &str) {
        if let Some(session) = self.live_session(session_id) {
            session.borrow_mut().last_pty_output_at = Some(self.now());
        }
    }

    fn mark_pty_chunk(&self, session_id: &str) {
        if !self.options.is_development {
            return;
        }
        if let Some(session) = self.live_session(session_id) {
            session.borrow_mut().count_pty_chunk(self.now());
        }
    }
}

const fn mark_name(mark: ServiceMark) -> &'static str {
    match mark {
        ServiceMark::Marked => "marked",
        ServiceMark::AlreadyMarked => "already-marked",
        ServiceMark::Pending => "pending",
    }
}
