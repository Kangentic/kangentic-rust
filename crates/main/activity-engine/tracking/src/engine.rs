//! What this crate needs of the activity engine (`src/main/activity-engine/engine/`), which another task
//! ports.
//!
//! [`SessionTelemetry`](crate::SessionTelemetry) owns the engine and is its [`ActivityEngineHost`]. A call
//! on the engine may call the host before it returns, and the host may then call the engine again. So the
//! engine holds no borrow of its state while it calls the host.

use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshot, Number, SessionEvent,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What the engine knows of one session, as far as this crate reads it.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    test,
    derive(Deserialize),
    serde(rename_all = "camelCase", deny_unknown_fields)
)]
pub struct EngineState {
    pub activity: ActivityState,
    pub turn_active: bool,
    pub pending_tool_count: u32,
    pub subagent_depth: u32,
    /// The background shells with an id that hold the session active.
    pub background_shell_ids: Vec<String>,
    /// Those with an id that do not, such as a development server.
    pub exempt_background_shell_ids: Vec<String>,
    pub anonymous_background_shell_count: u32,
    /// The ids of the tool calls that run now, for those that have one.
    pub pending_tool_ids: Vec<String>,
    pub permission_pending: bool,
    pub permission_awaited_tool_id: Option<String>,
    pub needs_user_since: Option<Number>,
    pub idle_timestamp: Option<Number>,
    pub idle_hint_pending: bool,
    pub idle_authoritative: bool,
    /// Counts the events that start work, so a caller can tell one turn from the next.
    pub work_serial: u32,
}

impl Default for EngineState {
    /// A session nothing was heard of.
    fn default() -> Self {
        Self {
            activity: ActivityState::Idle,
            turn_active: false,
            pending_tool_count: 0,
            subagent_depth: 0,
            background_shell_ids: Vec::new(),
            exempt_background_shell_ids: Vec::new(),
            anonymous_background_shell_count: 0,
            pending_tool_ids: Vec::new(),
            permission_pending: false,
            permission_awaited_tool_id: None,
            needs_user_since: None,
            idle_timestamp: None,
            idle_hint_pending: false,
            idle_authoritative: false,
            work_serial: 0,
        }
    }
}

impl EngineState {
    /// Whether the engine tracks this shell, holding the session or not.
    #[must_use]
    pub fn tracks_shell(&self, shell_id: &str) -> bool {
        let mut named = self
            .background_shell_ids
            .iter()
            .chain(&self.exempt_background_shell_ids);
        named.any(|id| id == shell_id)
    }

    /// How many background shells the engine tracks, of every kind.
    #[must_use]
    pub fn shell_count(&self) -> u32 {
        let named = self.background_shell_ids.len() + self.exempt_background_shell_ids.len();
        u32::try_from(named)
            .unwrap_or(u32::MAX)
            .saturating_add(self.anonymous_background_shell_count)
    }
}

/// Why a turn started (`TurnStartCause`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TurnStartCause {
    /// The session was started with a prompt.
    Seed,
    /// An idle session began to work.
    Idle,
    /// A plan was approved, and the agent carries it out.
    PlanApproval,
}

/// What came of marking one background shell as a service (`BackgroundShellServiceOutcome`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundShellServiceOutcome {
    pub shell_id: String,
    pub outcome: ServiceMark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServiceMark {
    Marked,
    AlreadyMarked,
    /// The shell was not reported yet. It is marked when it is.
    Pending,
}

/// How the end of a background shell was learned, when it was neither its process nor a hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShellEndSource {
    Transcript,
    /// Its own time limit passed.
    Expired,
}

/// The part of the engine that ends a turn the user stopped.
pub trait TurnEngine {
    fn state(&self, session_id: &str) -> Option<EngineState>;

    fn process_event(&self, session_id: &str, event: &SessionEvent);

    /// Forgets the open tool calls and subagents of a turn the user stopped, and reports nothing.
    fn discard_interrupted_turn_work(&self, session_id: &str);
}

/// Decides what each session is doing.
pub trait ActivityEngine: TurnEngine {
    /// Every session with a state, in the order they came.
    fn session_ids(&self) -> Vec<String>;

    /// The session's state, made now when it has none (`getOrCreateState`).
    fn state_or_new(&self, session_id: &str) -> EngineState;

    fn init_session(&self, session_id: &str, initial_turn_active: bool);

    /// All that the engine knows of the session, for the app that goes on with it. `None` without a state.
    fn carried_state(&self, session_id: &str) -> Option<Value>;

    /// Goes on where another engine was when it gave its [`Self::carried_state`], and reports what the session does. No
    /// turn starts by this. `false` when the state cannot be read, and then nothing has changed.
    fn take_over_session(&self, session_id: &str, carried: &Value) -> bool;

    fn delete_session(&self, session_id: &str);

    fn dispose(&self);

    /// Whether the event is from an agent the CLI runs for itself, which is logged and changes nothing.
    fn is_internal_agent_event(&self, session_id: &str, event: &SessionEvent) -> bool;

    fn force_thinking(&self, session_id: &str, forced_by_heartbeat: bool);

    fn force_idle(&self, session_id: &str, keep_background_shells: bool);

    /// The agent showed that it still works.
    fn mark_thinking_signal(&self, session_id: &str);

    /// Only a new turn may end this idle, and no growing token count.
    fn mark_idle_authoritative(&self, session_id: &str);

    /// Starts an idle session's idle time again, and reports it. Gives back whether the session was idle.
    fn restart_idle_clock(&self, session_id: &str) -> bool;

    /// Sets when an idle session became idle, and reports nothing. The original writes the field itself.
    fn set_idle_timestamp(&self, session_id: &str, at_ms: f64);

    /// A background shell ended. Without an id, it is one of those that have none.
    fn mark_background_shell_ended(
        &self,
        session_id: &str,
        shell_id: Option<&str>,
        source: Option<ShellEndSource>,
    );

    fn mark_background_shells_alive(&self, session_id: &str);

    /// `None` when the session has no state.
    fn mark_background_shells_as_services(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>>;

    fn mark_permission_rejected(&self, session_id: &str, tool_id: &str);

    /// Whether the agent ended its turn, and only the background work it left holds the session.
    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool;

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason>;

    fn stats_snapshot(&self, session_id: &str) -> Option<ActivityStatsSnapshot>;

    /// The terminal printed something.
    fn mark_pty_output(&self, session_id: &str);

    /// Counts a piece of output for the debug view. Only a development build keeps the count.
    fn mark_pty_chunk(&self, session_id: &str);
}

/// A turn the agent ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndedTurn {
    pub started_at: Option<Number>,
    pub work_serial: u32,
}

/// What the engine tells its owner, and asks it (`ActivityEngineCallbacks`, and the option `isHeld`).
pub trait ActivityEngineHost {
    fn on_activity_change(
        &self,
        session_id: &str,
        activity: ActivityState,
        reason: &ActivityReason,
    );

    /// The activity is the same, for another reason.
    fn on_reason_change(&self, session_id: &str, activity: ActivityState, reason: &ActivityReason);

    /// An event the engine made up, for the activity log.
    fn on_synthetic_event(&self, session_id: &str, event: &SessionEvent);

    /// A turn ended, and nothing holds the session any more. `held_reported` says that the same turn was
    /// given to [`Self::on_turn_ended_held`] before.
    fn on_turn_ended(&self, session_id: &str, turn: EndedTurn, held_reported: bool);

    /// The agent ended its turn, and the background work it left goes on.
    fn on_turn_ended_held(&self, session_id: &str, turn: EndedTurn);

    fn on_turn_started(&self, session_id: &str, started_at: Number, cause: TurnStartCause);

    /// Whether silence means nothing now, because the session's computer cannot be reached.
    fn is_held(&self, session_id: &str) -> bool;
}
