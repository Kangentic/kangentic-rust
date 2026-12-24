//! What a column does when a card enters, leaves or its agent ends a turn: `src/main/automations/` of the
//! original, with the messages that wait for an agent and the Stop script.
//!
//! **One thread.** Like `kangentic-workflow-core`, nothing here is `Send`: the original relies on nothing coming
//! between two lines unless there is an `await` between them. One thread owns it all, with one
//! [`Timers`](kangentic_activity_tracking::Timers).
//!
//! **What another part of the app does** is a trait in [`app`] or [`turn_app`], one for each part.

mod abort;
mod adapter;
pub mod adapters;
pub mod app;
mod automation_agent;
mod background_calls;
pub mod changes_comments;
mod column_message;
mod condition_check;
mod condition_prompt;
mod errors;
mod first_message_gate;
pub mod held_messages;
mod interpolate;
mod js;
mod move_message_outcome;
mod move_target;
mod registry;
mod reports;
pub mod row_guards;
mod run_outcome;
mod runner;
mod sent_message_runs;
mod started;
pub mod stop_script;
mod stopped_mark;
pub mod turn_app;
pub mod turn_end;

#[cfg(test)]
mod tests;

pub use abort::{AbortController, AbortListener, AbortReason, AbortSignal, Aborted};
pub use adapter::{
    AutomationAdapter, AutomationContext, AutomationOutcome, Call, HostScriptResult, HostScriptRun,
    MessageDelivery, MoveRequest, OnProgress, PendingPrompt, RunContext,
};
pub use automation_agent::{
    AutomationAgent, AutomationAgentGap, AutomationAgentGapCause, AutomationAgentJob, NamingCall,
    ResolvedAutomationAgent,
};
pub use background_calls::{BackgroundCallMeta, BackgroundCalls, RecordedCall};
pub use column_message::{
    ColumnMessageWriteAction, ColumnMessageWriteResult, set_column_message, set_column_message_mode,
    unique_name,
};
pub use condition_check::{
    ConditionAnswers, ConditionCheckCall, ConditionCheckGap, ConditionCheckGapCause, ConditionCheckJob,
    ConditionCheckLimits, ConditionCheckOutcome, ConditionChecks,
};
pub use condition_prompt::{
    ConditionAnswer, ConditionMove, ConditionPromptInput, ConditionPromptRow, ConditionTask,
    build_condition_prompt, parse_condition_reply,
};
pub use errors::{AutomationError, is_abort};
pub use first_message_gate::{
    FirstMessageGate, FirstMessageGateInput, FirstMessageTask, GateFailure, create_first_message_gate,
    first_message_condition_id,
};
pub use interpolate::{interpolate_automation_config, interpolate_text_match};
pub use move_message_outcome::{
    MoveMessageOutcome, move_message_outcome_detail, move_message_pending_detail,
};
pub use move_target::{column_name_key, resolve_move_target, route_of};
pub use registry::{AlreadyRegistered, AutomationRegistry};
pub use reports::ChokepointReports;
pub use run_outcome::{AutomationFailureNotices, FailureWindow};
pub use runner::{
    AGENT_PAUSED_REASON, AgentStartReport, AutomationRunOutcome, AutomationRunSummary, AutomationRunner,
    CONDITION_CHECK_WAIT_MS, CheckConditions, ConditionCheckResult, ConditionsUnchecked, JoinedCondition,
    RunAutomations, SENT_WITH_THE_MOVE, StartAgent, TEXT_MATCH_NO_TURN_REASON, condition_not_met_reason,
    text_match_not_met_reason,
};
pub use sent_message_runs::{
    OnOutcome, RunRevision, SUPERSEDED_BEFORE_SENT, SUPERSEDED_WHILE_SENDING, SentMessageRuns, WithRuns,
    sent_run_revision,
};
pub use started::Started;
pub use stopped_mark::{StoppedMarks, show_automation_notification};
