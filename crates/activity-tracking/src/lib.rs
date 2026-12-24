//! What each agent is doing, its background shells, and the usage totals: `src/main/activity-engine/` of
//! the original without its `engine/` folder, and `src/main/usage-stats/`.
//!
//! Nothing here reads a clock, starts a process or opens a file by itself. Each of those is a trait, and
//! the tests pass a fake.

mod activity_interval_recorder;
mod activity_interval_store;
pub mod background_shell;
mod command_detectors;
mod conversation_switch_gate;
mod engine;
mod events;
pub mod local_time;
mod open_work_ledger;
mod plan_approval_gate;
mod plan_mode_trail;
mod pty_activity_tracker;
mod rate_limit_ledger;
#[cfg(test)]
mod recordings;
mod session_telemetry;
mod timers;
mod tool_breakdown_replay;
mod trace_recorder;
mod usage_accumulator;
pub mod usage_stats;
mod user_interrupt_coordinator;

pub use activity_interval_recorder::{ActivityIntervalRecorder, IntervalHost, SEED_TRIGGER, StoreWork};
pub use activity_interval_store::{
    ActivityIntervalStore, ActivityTotals, IntervalAgent, IntervalError, IntervalSweep, OpenIntervalInput,
    SessionActivityInterval,
};
pub use command_detectors::{CommandReader, PrCommandDetector, PushCommandDetector};
pub use conversation_switch_gate::{ConversationSwitchGate, StatusIdVerdict};
pub use engine::{
    ActivityEngine, ActivityEngineHost, BackgroundShellServiceOutcome, EndedTurn, EngineState, ServiceMark,
    ShellEndSource, TurnEngine, TurnStartCause,
};
pub use open_work_ledger::{
    HOLDER_EXPIRY_GRACE_MS, OpenBackgroundShell, OpenSubagent, OpenToolCall, OpenWork, OpenWorkLedger,
};
pub use plan_approval_gate::{
    PLAN_APPROVAL_HOLD, PLAN_APPROVAL_MARKER_WINDOW, PlanApprovalGate, PlanApprovalHost, TOOL_APPROVAL_HOLD,
    TOOL_APPROVAL_MARKER_WINDOW, TOOL_APPROVAL_WAIT,
};
pub use plan_mode_trail::PlanModeTrail;
pub use pty_activity_tracker::{PtyActivityHost, PtyActivityTracker};
pub use rate_limit_ledger::{
    RATE_LIMIT_RESET_MIN_DROP_POINTS, RateLimitLedger, is_same_rate_limit_window, mark_rate_limits,
    with_rate_limit_agent,
};
pub use session_telemetry::{
    ActivitySource, AgentSessionIdReport, DebugSnapshots, SHELL_WATCHER_VARIABLE, SessionIdCaptureSource,
    SessionParser, SessionTelemetry, ShellWatch, TelemetryHost, TelemetryParts, watches_background_shells,
};
pub use timers::{Clock, SystemClock, TimerId, Timers};
pub use tool_breakdown_replay::{EventLogs, ToolBreakdownReplayResult, replay_tool_breakdowns};
pub use trace_recorder::{TRACE_FILE_MAX_BYTES, TraceFiles, TraceRecorder};
pub use usage_accumulator::UsageAccumulator;
pub use user_interrupt_coordinator::{InterruptHost, UserInterruptCoordinator, UserInterruptReason};
