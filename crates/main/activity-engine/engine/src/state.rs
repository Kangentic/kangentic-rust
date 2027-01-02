//! What the engine knows of one session, and the parts of it that are derived (`shapes.ts`,
//! `state-factory.ts`, `predicate.ts` and `counter-snapshot.ts`).

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use kangentic_activity_tracking::EngineState;
use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshotCompensationCounters,
    ActivityStatsSnapshotRecentPtyChunk, ActivityStatsSnapshotRecentTransition,
    ActivityStatsSnapshotRecentTransitionReasonKind as ReasonKind, Number, OrUnknown,
    PermissionWaitKind,
};
use serde::{Deserialize, Serialize};

/// How many transitions a session keeps.
const RECENT_TRANSITIONS: usize = 50;

/// How wide one count of terminal output is.
pub const PTY_CHUNK_BUCKET_MS: f64 = 100.0;

/// How long the counts of terminal output are kept.
pub const PTY_CHUNK_WINDOW_MS: f64 = 120_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum SubagentLifecycle {
    Live,
    Stopped,
}

/// A tool call that runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct PendingTool {
    pub(super) id: Option<String>,
    pub(super) name: String,
    pub(super) launches_subagent: bool,
}

/// What said that the turn is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum TurnEndSource {
    Stop,
    IdleHint,
}

/// `SessionEngineState`. The sets keep the order things came in, because the oldest goes first when one is
/// full, and because the ids are shown.
///
/// All of it is written down when another app goes on with the session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SessionState {
    pub(super) activity: ActivityState,
    pub(super) turn_active: bool,
    pub(super) pending_tool_count: u32,
    pub(super) subagent_depth: u32,
    pub(super) subagent_lifecycles: IndexMap<String, SubagentLifecycle>,
    /// Every subagent that was reported to start, live or not.
    pub(super) started_subagents: IndexSet<String>,
    /// The background shells with an id that hold the session active.
    pub(super) shells: IndexSet<String>,
    pub(super) anonymous_shell_count: u32,
    /// Those with an id that do not, such as a development server.
    pub(super) exempt_shells: IndexSet<String>,
    /// The tool calls whose command said that its shell holds nothing.
    pub(super) exempt_shell_tool_ids: IndexSet<String>,
    /// Shells that were marked as services before they were reported.
    pub(super) pending_service_shells: IndexSet<String>,
    pub(super) permission_pending: bool,
    pub(super) permission_awaited_tool_id: Option<String>,
    /// The other tool calls that ran when the agent asked. Their end answers nothing.
    pub(super) permission_sibling_tool_ids: IndexSet<String>,
    pub(super) permission_wait_kind: Option<OrUnknown<PermissionWaitKind>>,
    pub(super) last_signal_at: Option<f64>,
    pub(super) last_pty_output_at: Option<f64>,
    pub(super) current_tool: Option<String>,
    pub(super) pending_tools: Vec<PendingTool>,
    pub(super) idle_timestamp: Option<f64>,
    pub(super) needs_user_since: Option<f64>,
    pub(super) idle_authoritative: bool,
    pub(super) turn_end_source: Option<TurnEndSource>,
    pub(super) turn_started_at: Option<f64>,
    pub(super) work_serial: u32,
    /// The `work_serial` of the last turn that ended while background work held the session.
    pub(super) held_turn_end_serial: Option<u32>,
    pub(super) last_pushed_reason: Option<ActivityReason>,
    pub(super) turn_forced_by_heartbeat: bool,
    pub(super) pending_idle_at: Option<f64>,
    /// Since when only background shells hold the session. Only what shows that they still run moves it: a look
    /// at the processes, or a computer that can be reached again.
    pub(super) shell_hold_since: Option<f64>,
    pub(super) idle_hint_pending: bool,
    pub(super) retry_failure_pending: bool,
    pub(super) recent_transitions: VecDeque<Arc<ActivityStatsSnapshotRecentTransition>>,
    pub(super) compensation: ActivityStatsSnapshotCompensationCounters,
    pub(super) recent_pty_chunks: Vec<ActivityStatsSnapshotRecentPtyChunk>,
}

impl Default for SessionState {
    /// `createSessionEngineState`
    fn default() -> Self {
        Self {
            activity: ActivityState::Idle,
            turn_active: false,
            pending_tool_count: 0,
            subagent_depth: 0,
            subagent_lifecycles: IndexMap::new(),
            started_subagents: IndexSet::new(),
            shells: IndexSet::new(),
            anonymous_shell_count: 0,
            exempt_shells: IndexSet::new(),
            exempt_shell_tool_ids: IndexSet::new(),
            pending_service_shells: IndexSet::new(),
            permission_pending: false,
            permission_awaited_tool_id: None,
            permission_sibling_tool_ids: IndexSet::new(),
            permission_wait_kind: None,
            last_signal_at: None,
            last_pty_output_at: None,
            current_tool: None,
            pending_tools: Vec::new(),
            idle_timestamp: None,
            needs_user_since: None,
            idle_authoritative: false,
            turn_end_source: None,
            turn_started_at: None,
            work_serial: 0,
            held_turn_end_serial: None,
            last_pushed_reason: None,
            turn_forced_by_heartbeat: false,
            pending_idle_at: None,
            shell_hold_since: None,
            idle_hint_pending: false,
            retry_failure_pending: false,
            recent_transitions: VecDeque::new(),
            compensation: ActivityStatsSnapshotCompensationCounters {
                stale_thinking: Number::ZERO,
                bg_shell_hatch: Number::ZERO,
                stuck_pending_tools: Number::ZERO,
                force_thinking: Number::ZERO,
                force_idle: Number::ZERO,
                unmatched_bg_shell_end: Number::ZERO,
                ignored_inner_subagent_stop: Number::ZERO,
                duplicate_subagent_stop: Number::ZERO,
                duplicate_subagent_start: Number::ZERO,
                internal_agent_tool_event: Number::ZERO,
                stuck_subagent: Number::ZERO,
            },
            recent_pty_chunks: Vec::new(),
        }
    }
}

/// Adds one to a counter of [`ActivityStatsSnapshotCompensationCounters`].
pub(super) fn count(counter: &mut Number) {
    *counter += Number::new(1.0);
}

pub(super) const fn kind_of(reason: &ActivityReason) -> ReasonKind {
    match reason {
        ActivityReason::Idle { .. } => ReasonKind::Idle,
        ActivityReason::Permission { .. } => ReasonKind::Permission,
        ActivityReason::Tool { .. } => ReasonKind::Tool,
        ActivityReason::Subagent { .. } => ReasonKind::Subagent,
        ActivityReason::BackgroundShell { .. } => ReasonKind::BackgroundShell,
        ActivityReason::TurnActive => ReasonKind::TurnActive,
    }
}

impl SessionState {
    /// The background shells that hold the session active.
    pub(super) fn holding_shells(&self) -> u32 {
        u32::try_from(self.shells.len())
            .unwrap_or(u32::MAX)
            .saturating_add(self.anonymous_shell_count)
    }

    /// `derivePredicate`: what the session is doing, by what is open.
    pub(super) fn derived_activity(&self) -> ActivityState {
        if self.permission_pending {
            ActivityState::Permission
        } else if self.turn_active || self.subagent_depth > 0 || self.holding_shells() > 0 {
            ActivityState::Thinking
        } else {
            ActivityState::Idle
        }
    }

    /// `idleHintEndsTurn`
    pub(super) fn idle_hint_ends_turn(&self) -> bool {
        self.turn_active
            && self.pending_tool_count == 0
            && self.subagent_depth == 0
            && self.holding_shells() == 0
            && !self.permission_pending
    }

    /// The kind of [`Self::reason_for`], which copies no text.
    fn reason_kind_for(&self, activity: ActivityState) -> ReasonKind {
        match activity {
            ActivityState::Permission => ReasonKind::Permission,
            ActivityState::Idle => ReasonKind::Idle,
            ActivityState::Thinking if self.pending_tool_count > 0 => ReasonKind::Tool,
            ActivityState::Thinking if self.subagent_depth > 0 => ReasonKind::Subagent,
            ActivityState::Thinking if self.holding_shells() > 0 => ReasonKind::BackgroundShell,
            ActivityState::Thinking => ReasonKind::TurnActive,
        }
    }

    pub(super) fn reason_kind(&self) -> ReasonKind {
        self.reason_kind_for(self.activity)
    }

    /// The original reads an empty text as none.
    fn wait_kind(&self) -> Option<&OrUnknown<PermissionWaitKind>> {
        let reported = self.permission_wait_kind.as_ref();
        reported.filter(|kind| !kind.as_str().is_empty())
    }

    /// `deriveReasonForActivity`
    pub(super) fn reason_for(&self, activity: ActivityState, now: f64) -> ActivityReason {
        let since = Number::new(self.needs_user_since.unwrap_or(now));
        match self.reason_kind_for(activity) {
            ReasonKind::Permission => ActivityReason::Permission {
                since,
                wait_kind: self.wait_kind().cloned(),
            },
            ReasonKind::Idle => ActivityReason::Idle {
                since,
                in_own_call: None,
                stopped: None,
            },
            ReasonKind::Tool => ActivityReason::Tool {
                pending_count: self.pending_tool_count.into(),
                current_tool: self.current_tool.clone(),
            },
            ReasonKind::Subagent => ActivityReason::Subagent {
                depth: self.subagent_depth.into(),
            },
            ReasonKind::BackgroundShell => ActivityReason::BackgroundShell {
                count: self.holding_shells().into(),
                ids: self.shells.iter().cloned().collect(),
            },
            ReasonKind::TurnActive => ActivityReason::TurnActive,
        }
    }

    /// `sameReasonShape`, for the reason of now: a change inside a reason, such as one more tool, is not worth
    /// telling.
    pub(super) fn has_shape_of(&self, previous: &ActivityReason) -> bool {
        match previous {
            ActivityReason::Permission { wait_kind, .. } => {
                self.reason_kind() == ReasonKind::Permission
                    && wait_kind.as_ref() == self.wait_kind()
            }
            _ => self.reason_kind() == kind_of(previous),
        }
    }

    /// `deriveReason`
    pub(super) fn reason(&self, now: f64) -> ActivityReason {
        self.reason_for(self.activity, now)
    }

    /// `isHeldByBackgroundWork`: the agent ended its turn, and a background shell goes on.
    pub(super) fn is_held_by_background_work(&self) -> bool {
        self.activity == ActivityState::Thinking
            && self.turn_end_source == Some(TurnEndSource::Stop)
            && !self.turn_active
            && self.reason_kind() == ReasonKind::BackgroundShell
    }

    /// Forgets every open tool call.
    pub(super) fn drop_pending_tools(&mut self) {
        self.pending_tool_count = 0;
        self.pending_tools.clear();
        self.current_tool = None;
    }

    /// Names the newest open tool call. A count of none wins over the list, which can hold more.
    pub(super) fn settle_pending_tools(&mut self) {
        self.current_tool = self.pending_tools.last().map(|tool| tool.name.clone());
        if self.pending_tool_count == 0 {
            self.drop_pending_tools();
        }
    }

    /// `clearPermissionWait`
    pub(super) fn clear_permission_wait(&mut self) {
        self.permission_pending = false;
        self.permission_awaited_tool_id = None;
        self.permission_wait_kind = None;
        self.permission_sibling_tool_ids.clear();
    }

    /// `releaseSubagentSlots`: no subagent runs any more.
    pub(super) fn release_subagents(&mut self) {
        self.subagent_depth = 0;
        for lifecycle in self.subagent_lifecycles.values_mut() {
            *lifecycle = SubagentLifecycle::Stopped;
        }
    }

    /// Forgets the background shells that hold the session.
    pub(super) fn drop_holding_shells(&mut self) {
        self.shells.clear();
        self.anonymous_shell_count = 0;
    }

    /// `snapshotCounters`
    pub(super) fn counters(&self) -> Counters {
        Counters {
            tools: self.pending_tool_count,
            subagents: self.subagent_depth,
            shells: self.holding_shells(),
            turn_active: self.turn_active,
            permission_pending: self.permission_pending,
        }
    }

    pub(super) fn record(&mut self, transition: ActivityStatsSnapshotRecentTransition) {
        if self.recent_transitions.len() >= RECENT_TRANSITIONS {
            self.recent_transitions.pop_front();
        }
        self.recent_transitions.push_back(Arc::new(transition));
    }

    /// `markPtyChunk`
    pub(super) fn count_pty_chunk(&mut self, now: f64) {
        let bucket = (now / PTY_CHUNK_BUCKET_MS).floor() * PTY_CHUNK_BUCKET_MS;
        match self.recent_pty_chunks.last_mut() {
            Some(last) if last.ts_bucket == bucket => count(&mut last.count),
            _ => self
                .recent_pty_chunks
                .push(ActivityStatsSnapshotRecentPtyChunk {
                    ts_bucket: Number::new(bucket),
                    count: Number::new(1.0),
                }),
        }
        let oldest = now - PTY_CHUNK_WINDOW_MS;
        let chunks = &self.recent_pty_chunks;
        let old = chunks
            .iter()
            .take_while(|chunk| chunk.ts_bucket < oldest)
            .count();
        self.recent_pty_chunks.drain(..old);
    }

    /// What the rest of the app reads of it.
    pub(super) fn view(&self) -> EngineState {
        EngineState {
            activity: self.activity,
            turn_active: self.turn_active,
            pending_tool_count: self.pending_tool_count,
            subagent_depth: self.subagent_depth,
            background_shell_ids: self.shells.iter().cloned().collect(),
            exempt_background_shell_ids: self.exempt_shells.iter().cloned().collect(),
            anonymous_background_shell_count: self.anonymous_shell_count,
            pending_tool_ids: self
                .pending_tools
                .iter()
                .filter_map(|tool| tool.id.clone())
                .collect(),
            permission_pending: self.permission_pending,
            permission_awaited_tool_id: self.permission_awaited_tool_id.clone(),
            needs_user_since: self.needs_user_since.map(Number::new),
            idle_timestamp: self.idle_timestamp.map(Number::new),
            idle_hint_pending: self.idle_hint_pending,
            idle_authoritative: self.idle_authoritative,
            work_serial: self.work_serial,
        }
    }
}

/// `CountersSnapshot`: what one step can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Counters {
    pub(super) tools: u32,
    pub(super) subagents: u32,
    pub(super) shells: u32,
    pub(super) turn_active: bool,
    pub(super) permission_pending: bool,
}

impl Counters {
    /// `formatCounterDelta`: what changed since `self`, such as `tools +1, turn yes`. `None` when nothing did.
    pub(super) fn changes_to(self, after: Self) -> Option<String> {
        let counted = [
            ("tools", self.tools, after.tools),
            ("subagent", self.subagents, after.subagents),
            ("bg", self.shells, after.shells),
        ];
        let flags = [
            ("turn", self.turn_active, after.turn_active),
            ("perm", self.permission_pending, after.permission_pending),
        ];
        let mut changes = String::new();
        let mut separator = "";
        // Writing to a text cannot fail.
        for (name, before, after) in counted
            .into_iter()
            .filter(|(_, before, after)| before != after)
        {
            let _ = write!(
                changes,
                "{separator}{name} {:+}",
                i64::from(after) - i64::from(before)
            );
            separator = ", ";
        }
        for (name, _, after) in flags
            .into_iter()
            .filter(|(_, before, after)| before != after)
        {
            let _ = write!(
                changes,
                "{separator}{name} {}",
                if after { "yes" } else { "no" }
            );
            separator = ", ";
        }
        (!changes.is_empty()).then_some(changes)
    }
}
