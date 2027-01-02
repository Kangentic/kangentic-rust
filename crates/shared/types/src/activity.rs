//! Session events, and what an agent is doing.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{Number, OrUnknown};

string_enum! {
    /// Top-level activity state.
    pub enum ActivityState {
        Thinking = "thinking",
        Idle = "idle",
        Permission = "permission",
    }
}

string_enum! {
    /// What a `'permission'` wait is waiting for, as the agent reported it: `'question'` when it
    /// asked the user something (a pick-an-option prompt from its question tool), `'approval'` when
    /// it wants a tool allowed or a plan approved.
    pub enum PermissionWaitKind {
        Question = "question",
        Approval = "approval",
    }
}

/// Why the activity engine reports its current state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ActivityReason {
    Idle {
        since: Number,
        /// Set by main on the idle that ends the turn in which the session moved its own task or
        /// paused its own workflow, while that call is still taking effect.
        #[serde(skip_serializing_if = "Option::is_none")]
        in_own_call: Option<bool>,
        /// Set by main while the board has stopped this session's task: its agent finished, and
        /// nothing will move the card until a person acts (`automations/stopped-mark.ts`).
        #[serde(skip_serializing_if = "Option::is_none")]
        stopped: Option<bool>,
    },
    Permission {
        since: Number,
        /// What the wait is for, when the agent reported it.
        #[serde(skip_serializing_if = "Option::is_none")]
        wait_kind: Option<OrUnknown<PermissionWaitKind>>,
    },
    Tool {
        pending_count: Number,
        /// Most recent ToolStart's tool name; null between tool calls.
        #[serde(deserialize_with = "required")]
        current_tool: Option<String>,
    },
    Subagent {
        depth: Number,
    },
    BackgroundShell {
        count: Number,
        /// Identity-aware shell ids when extracted from hooks; empty for anonymous shells.
        ids: Vec<String>,
    },
    TurnActive,
}

string_enum! {
    pub enum ActivityStatsSnapshotRecentTransitionReasonKind {
        Idle = "idle",
        Permission = "permission",
        Tool = "tool",
        Subagent = "subagent",
        BackgroundShell = "background-shell",
        TurnActive = "turn-active",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityStatsSnapshotRecentTransition {
    pub ts: Number,
    pub from: ActivityState,
    /// Same as `from` for non-transition events that mutated counters without changing activity.
    pub to: ActivityState,
    pub reason_kind: ActivityStatsSnapshotRecentTransitionReasonKind,
    /// Free-form trigger label - see TransitionTrigger in activity-engine.ts.
    pub trigger: String,
    /// Plain-text summary of which counters/flags changed during this step (e.g. "tools +1", "bg
    /// -1, turn no").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counter_delta: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityStatsSnapshotCompensationCounters {
    /// `timer:stale-thinking` watchdog fires (turnActive held alone).
    pub stale_thinking: Number,
    /// `timer:bg-shell-hatch` fires (orphan bg shell, watcher missed).
    pub bg_shell_hatch: Number,
    /// `timer:stuck-pending-tools` fires (Ctrl+C dropped PostToolUse).
    pub stuck_pending_tools: Number,
    /// Heartbeat-recovery / PTY-tracker forced thinking transitions.
    pub force_thinking: Number,
    /// PTY-silence / shutdown forced idle transitions.
    pub force_idle: Number,
    /// Unmatchable `background_shell_end` made a no-op (spurious end leaked).
    pub unmatched_bg_shell_end: Number,
    /// Empty-string `subagent_stop` (spurious inner-loop Stop) ignored, not counted.
    pub ignored_inner_subagent_stop: Number,
    /// Named `subagent_stop` for an already-stopped `subagentId` ignored (re-prompted subagent,
    /// task #759).
    pub duplicate_subagent_stop: Number,
    /// `subagent_start` for an already-live `subagentId` took no new slot (SendMessage re-task,
    /// task #835).
    pub duplicate_subagent_start: Number,
    /// Tool event from an agent that never started (an internal CLI agent) logged, not acted on.
    pub internal_agent_tool_event: Number,
    /// `timer:stuck-subagent` fired (a named SubagentStop was dropped, depth reclaimed).
    pub stuck_subagent: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityStatsSnapshotRecentPtyChunk {
    /// Bucket lower bound in wall-clock ms (floor to 100ms).
    pub ts_bucket: Number,
    /// Number of chunks observed during this bucket.
    pub count: Number,
}

/// Rich activity-engine state snapshot for the debug overlay (Developer tab toggle).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityStatsSnapshot {
    pub session_id: String,
    pub activity: ActivityState,
    pub reason: ActivityReason,
    pub pending_tool_count: Number,
    pub subagent_depth: Number,
    pub background_shell_ids: Vec<String>,
    pub anonymous_background_shell_count: Number,
    /// Named bg shells that do not hold the session active: their launching command carried
    /// `NO_ACTIVITY_HOLD_FLAG` (`/preview`'s watcher), or the agent marked them as services
    /// (`kangentic_mark_background_service`).
    pub exempt_background_shell_ids: Vec<String>,
    pub turn_active: bool,
    pub permission_pending: bool,
    /// The tool_use_id awaiting a permission decision when `permissionPending` is true, else null.
    #[serde(deserialize_with = "required")]
    pub permission_awaited_tool_id: Option<String>,
    /// What the pending wait is for when the agent reported it, else null (no wait, or an unknown
    /// kind).
    #[serde(deserialize_with = "required")]
    pub permission_wait_kind: Option<OrUnknown<PermissionWaitKind>>,
    #[serde(deserialize_with = "required")]
    pub ms_since_last_signal: Option<Number>,
    /// Wall-clock ms of the most recent thinking-signal.
    #[serde(deserialize_with = "required")]
    pub last_signal_at: Option<Number>,
    /// Wall-clock ms of the most recent PTY output chunk.
    #[serde(deserialize_with = "required")]
    pub last_pty_output_at: Option<Number>,
    /// ms since the most recent PTY output chunk, or null when no chunk yet.
    #[serde(deserialize_with = "required")]
    pub ms_since_pty_output: Option<Number>,
    pub pending_idle_armed: bool,
    /// Wall-clock ms since the session first needed the user (idle or permission), or null while
    /// thinking.
    #[serde(deserialize_with = "required")]
    pub needs_user_since: Option<Number>,
    /// True between an `idle_hint` ("waiting for your input") notification and the next genuine
    /// turn-initiating event.
    pub idle_hint_pending: bool,
    /// True while the session is held `thinking` through a live `turn_retrying` retry (a transient
    /// StopFailure error the agent is auto-retrying mid-turn).
    pub retry_failure_pending: bool,
    /// Shared with the engine that keeps them, so a snapshot copies none.
    pub recent_transitions: Vec<Arc<ActivityStatsSnapshotRecentTransition>>,
    /// Monotonic per-session tally of recovery / compensation events.
    pub compensation_counters: ActivityStatsSnapshotCompensationCounters,
    /// Bucketed PTY-chunk arrivals over the last ~120 seconds (100ms buckets).
    pub recent_pty_chunks: Vec<ActivityStatsSnapshotRecentPtyChunk>,
}

string_enum! {
    pub enum EventType {
        Prompt = "prompt",
        ToolStart = "tool_start",
        ToolEnd = "tool_end",
        Idle = "idle",
        Interrupted = "interrupted",
        TurnFailed = "turn_failed",
        TurnRetrying = "turn_retrying",
        SessionStart = "session_start",
        SessionEnd = "session_end",
        SubagentStart = "subagent_start",
        SubagentStop = "subagent_stop",
        Notification = "notification",
        IdleHint = "idle_hint",
        Compact = "compact",
        TeammateIdle = "teammate_idle",
        TaskCompleted = "task_completed",
        ConfigChange = "config_change",
        WorktreeCreate = "worktree_create",
        WorktreeRemove = "worktree_remove",
        BackgroundShellStart = "background_shell_start",
        BackgroundShellEnd = "background_shell_end",
        ModelStart = "model_start",
        ModelEnd = "model_end",
        ToolSelectionStart = "tool_selection_start",
        PlanApprovalSent = "plan_approval_sent",
        PlanAutoApproved = "plan_auto_approved",
        ToolApprovalSent = "tool_approval_sent",
    }
}

string_enum! {
    pub enum AgentTool {
        Bash = "Bash",
        ExitPlanMode = "ExitPlanMode",
    }
}

string_enum! {
    pub enum IdleReason {
        Permission = "permission",
        Timeout = "timeout",
        Prompt = "prompt",
        Silence = "silence",
        NaturalExit = "natural-exit",
    }
}

string_enum! {
    pub enum PromptReason {
        PtyActivity = "pty-activity",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    pub ts: Number,
    pub r#type: OrUnknown<EventType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Polymorphic context for the event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Optional correlation id for tool events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_id: Option<String>,
    /// Optional correlation id for `subagent_start` / `subagent_stop`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<String>,
    /// Whether the agent was in plan mode when it fired the hook, as the adapter classifies its own
    /// mode (`extractPlanMode`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_mode: Option<bool>,
    /// The launch a named `background_shell_start` reports carried `--kangentic-no-activity-hold`
    /// (`background-shell-hold.ts`), so the shell lands in the exempt set: tracked for liveness,
    /// never holding the session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_activity_hold: Option<bool>,
    /// On a named `background_shell_start`: the holder ends by itself this many ms after the app read
    /// the start, whatever its end notice says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_after_ms: Option<Number>,
    /// On a `tool_end`: the links a publish tool's result carried, for a tool the adapter's hooks
    /// name (Claude's `CLAUDE_ARTIFACT_PUBLISH_SPEC`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub urls: Option<Vec<String>>,
    /// The title the publish in `urls` was given, when the tool's input carried one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub urls_title: Option<String>,
    /// On a `tool_end`: the publish tool the adapter's hooks name ran a publish and its result
    /// carried no link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub urls_missing: Option<bool>,
    /// On a `tool_start`: the call starts a subagent (Claude's Agent tool), so a `subagent_start`
    /// may be its own approved call running.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launches_subagent: Option<bool>,
    /// On a `background_shell_start`: `detail` is the command, and not the id of a shell. A command of
    /// one word (`make`) looks like an id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_is_command: Option<bool>,
    /// On a named `background_shell_start`: the file the agent says the command writes its output to, as the agent
    /// wrote the path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell_output_path: Option<String>,
    /// On an `idle` with `detail: IdleReason.Permission`, what the wait is for: a question the
    /// agent asked or an approval it wants.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_kind: Option<OrUnknown<PermissionWaitKind>>,
    /// Optional per-tool telemetry on `tool_end` events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<Number>,
}

string_enum! {
    pub enum Activity {
        Thinking = "thinking",
        Idle = "idle",
    }
}

impl EventType {
    /// What the agent is doing after this event, or `None` for one that is only logged. An `idle_hint` and
    /// a `turn_retrying` depend on the rest of the session, so they are `None` too.
    #[must_use]
    pub const fn activity(self) -> Option<ActivityState> {
        match self {
            Self::ToolStart
            | Self::Prompt
            | Self::SubagentStart
            | Self::Compact
            | Self::WorktreeCreate
            | Self::BackgroundShellStart => Some(ActivityState::Thinking),
            Self::Idle | Self::Interrupted | Self::TurnFailed => Some(ActivityState::Idle),
            Self::Notification
            | Self::IdleHint
            | Self::TurnRetrying
            | Self::SubagentStop
            | Self::ToolEnd
            | Self::SessionStart
            | Self::SessionEnd
            | Self::TeammateIdle
            | Self::TaskCompleted
            | Self::ConfigChange
            | Self::WorktreeRemove
            | Self::BackgroundShellEnd
            | Self::ModelStart
            | Self::ModelEnd
            | Self::ToolSelectionStart
            | Self::PlanApprovalSent
            | Self::PlanAutoApproved
            | Self::ToolApprovalSent => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn maps_each_event_to_the_same_activity() {
        let cases = load(env!("CARGO_MANIFEST_DIR"), "event-type-activity");
        assert_eq!(cases.len(), EventType::ALL.len());
        for case in cases {
            case.assert_returns(&case.argument::<EventType>(0).activity());
        }
    }
}
