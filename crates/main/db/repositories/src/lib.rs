//! Every read and write of the global database and a project's database: `src/main/db/repositories/` of the
//! original.
//!
//! Each repository borrows an open connection and the [`Stamps`](kangentic_database::Stamps) that give new rows
//! their time and id. It holds nothing else, so make one where it is needed.
//!
//! - **A project's repositories** take the project's `&Connection`. The global database's take a
//!   [`GlobalDatabase`], because the dev port ledger has to answer even when that database does not open.
//! - **[`RepositoryError`]** has the original's texts. [`RepositoryError::Refused`] is its `RefusalError`.
//! - **What another part of the app does** is a trait in this crate: [`FailureLog`], [`ProjectRoots`],
//!   [`AttachmentFiles`].

mod error;
mod js;
mod outside;
mod paths;
mod sql;
mod string_list;

mod actions;
mod agent_accounts;
mod attachment_files;
mod attachments;
mod automation_runs;
mod automations;
mod background_calls;
mod backlog;
mod boards;
mod command_terminal_history;
mod design_agent_usage;
mod design_guide_deliveries;
mod dev_ports;
mod handoffs;
mod issue_links;
mod labels;
mod project_groups;
mod projects;
mod remote_command_terminals;
mod remote_item_cache;
mod sent_session_messages;
mod session_marks;
mod session_typed_messages;
mod sessions;
mod ssh_hosts;
mod swimlanes;
mod task_links;
mod task_moves;
mod tasks;
mod tool_breakdowns;
mod transcripts;
mod usage_history;
mod workflow_home_links;
mod workflows;

pub use actions::ActionRepository;
pub use agent_accounts::{
    AccountUsageSource, AgentAccountIdentityUpdate, AgentAccountInsert, AgentAccountRepository,
};
pub use attachment_files::{
    AttachmentFiles, FileToAttach, LocalAttachmentFiles, MAX_ATTACHMENT_BYTES,
    attachment_disk_name, attachment_from_bytes, attachment_too_large_message,
    media_type_for_filename, read_file_as_attachment, sanitize_attachment_filename,
};
pub use attachments::{
    AttachmentRepository, BacklogAttachmentRepository, NewAttachment, ReplacePathPrefix,
};
pub use automation_runs::{
    AUTOMATION_RUN_RETENTION, AUTOMATION_RUNS_LISTED, AutomationRunRepository, ColumnStop,
    ColumnStopCause, RunAutomation, RunConditionAnswer, RunFinalLineAnswer, RunRevisionResult,
    StartRunInput, TASK_RUNS_LISTED, WORKFLOW_RUNS_KEPT_AFTER_DONE_MS, WorkflowRecovery,
    WorkflowStall, WorkflowStepCheck, WorkflowTask, workflow_keeps_runs,
};
pub use automations::{
    AutomationRepository, column_name_key, is_whole_max_runs, normalize_condition,
    normalize_final_line, normalize_max_runs, rename_automation_column_references,
};
pub use background_calls::{
    BackgroundCallGroupRow, BackgroundCallRepository, RecordBackgroundCallInput,
    TaskBackgroundCallRow,
};
pub use backlog::{BacklogRepository, ExternalOrigin};
pub use boards::BoardRepository;
pub use command_terminal_history::{
    CommandTerminalHistoryRepository, CommandTerminalHistoryRow, RecordConversationInput,
    TerminalGrid,
};
pub use design_agent_usage::{
    DesignAgentUsageRepository, DesignAgentUsageRow, RecordDesignAgentUsageInput,
};
pub use design_guide_deliveries::{
    DesignGuideDeliveryRepository, GUIDE_DELIVERY_KEPT_MS, design_guide_key,
};
pub use dev_ports::{DevPortListener, DevPortListeners, DevPortRepository};
pub use error::RepositoryError;
pub use handoffs::{HandoffInput, HandoffRepository};
pub use issue_links::{
    ISSUE_LINKS_SELECT_COLUMN, IssueLinkOwner, IssueLinkRepository, UntitledIssueLink,
    parse_issue_links_column,
};
pub use outside::{FailureLog, GlobalDatabase, ProjectRoots, SoftAccess};
pub use project_groups::ProjectGroupRepository;
pub use projects::ProjectRepository;
pub use remote_command_terminals::{RemoteCommandTerminalRecord, RemoteCommandTerminalRepository};
pub use remote_item_cache::{CachedIssues, RemoteItemCacheRepository};
pub use sent_session_messages::{
    HeldMessageCaller, HeldSessionMessage, MessageTarget, SentSessionMessageRepository,
};
pub use session_marks::{
    CarriedOwnerTurn, HELD_PAUSE_SOURCES, OwedMessage, StoredTurnPosition,
    parse_carried_owner_turn, parse_stored_turn_position, serialize_owed_messages,
};
pub use session_typed_messages::{
    SessionTypedMessageRepository, TYPED_MESSAGES_KEPT_PER_SESSION, typed_message_key,
};
pub use sessions::{
    AppliedSettings, EarlierRunRecord, IsolatedRunRecord, LatestAgentSessionRecord, SessionInput,
    SessionMetricsInput, SessionRepository, StatusChange, TaskReportSessionRecord,
    resolve_own_session_record,
};
pub use ssh_hosts::SshHostRepository;
pub use string_list::parse_string_list;
pub use swimlanes::{SwimlanePlacement, SwimlaneRepository, delete_swimlane_row_with_references};
pub use task_links::{TaskLinkInput, TaskLinkRepository};
pub use task_moves::{CappedColumnTask, FinishedColumnVisits, TaskMoveRepository, TaskVisit};
pub use tasks::{
    DesignAgentConversation, ExclusiveFields, NewWorktree, RequestedExclusiveFields, TaskOverrides,
    TaskRepository, WorkflowOnBoard, WorktreeFolderUnderRoot, apply_profile_exclusivity,
};
pub use tool_breakdowns::{MergeToolBreakdowns, ToolCallTotals, parse_tool_breakdown};
pub use transcripts::{TranscriptRepository, TranscriptTail};
pub use usage_history::{
    DesignAgentGroupRow, RecordSessionUsageInput, RepresentedUsage, TurnWindow, UsageCostGroupRow,
    UsageHistoryGitStatsInput, UsageHistoryRepository, UsageRollupRow, UsageWindow,
    UsageWindowTotals,
};
pub use workflow_home_links::WorkflowHomeLinks;
pub use workflows::{
    SUPERSEDED_MOVE_REASON_PREFIX, UNTITLED_WORKFLOW, WORKFLOW_COLOR_SLOTS,
    WorkflowAgentConversation, WorkflowCreateInput, WorkflowRepository, parse_draft,
};
