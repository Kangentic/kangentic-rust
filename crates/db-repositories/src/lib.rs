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

mod actions;
mod attachment_files;
mod attachments;
mod background_calls;
mod command_terminal_history;
mod design_agent_usage;
mod design_guide_deliveries;
mod dev_ports;
mod handoffs;
mod project_groups;
mod projects;
mod remote_command_terminals;
mod sent_session_messages;
mod session_marks;
mod sessions;
mod ssh_hosts;
mod task_links;
mod task_moves;
mod tool_breakdowns;
mod transcripts;
mod usage_history;

pub use actions::ActionRepository;
pub use attachment_files::{
    AttachmentFiles, FileToAttach, LocalAttachmentFiles, MAX_ATTACHMENT_BYTES, attachment_disk_name,
    attachment_from_bytes, attachment_too_large_message, media_type_for_filename, read_file_as_attachment,
    sanitize_attachment_filename,
};
pub use attachments::{AttachmentRepository, BacklogAttachmentRepository, NewAttachment, ReplacePathPrefix};
pub use background_calls::{
    BackgroundCallGroupRow, BackgroundCallRepository, RecordBackgroundCallInput, TaskBackgroundCallRow,
};
pub use command_terminal_history::{
    CommandTerminalHistoryRepository, CommandTerminalHistoryRow, RecordConversationInput, TerminalGrid,
};
pub use design_agent_usage::{DesignAgentUsageRepository, DesignAgentUsageRow, RecordDesignAgentUsageInput};
pub use design_guide_deliveries::{DesignGuideDeliveryRepository, GUIDE_DELIVERY_KEPT_MS, design_guide_key};
pub use dev_ports::{DevPortListener, DevPortListeners, DevPortRepository};
pub use error::RepositoryError;
pub use handoffs::{HandoffInput, HandoffRepository};
pub use outside::{FailureLog, GlobalDatabase, ProjectRoots, SoftAccess};
pub use project_groups::ProjectGroupRepository;
pub use projects::ProjectRepository;
pub use remote_command_terminals::{RemoteCommandTerminalRecord, RemoteCommandTerminalRepository};
pub use sent_session_messages::{
    HeldMessageCaller, HeldSessionMessage, MessageTarget, SentSessionMessageRepository,
};
pub use session_marks::{
    CarriedOwnerTurn, HELD_PAUSE_SOURCES, OwedMessage, StoredTurnPosition, parse_carried_owner_turn,
    parse_stored_turn_position, serialize_owed_messages,
};
pub use sessions::{
    AppliedSettings, EarlierRunRecord, IsolatedRunRecord, LatestAgentSessionRecord, SessionInput,
    SessionMetricsInput, SessionRepository, StatusChange, TaskReportSessionRecord,
    resolve_own_session_record,
};
pub use ssh_hosts::SshHostRepository;
pub use task_links::{TaskLinkInput, TaskLinkRepository};
pub use task_moves::{CappedColumnTask, FinishedColumnVisits, TaskMoveRepository, TaskVisit};
pub use tool_breakdowns::{MergeToolBreakdowns, ToolCallTotals, parse_tool_breakdown};
pub use transcripts::{TranscriptRepository, TranscriptTail};
pub use usage_history::{
    DesignAgentGroupRow, RecordSessionUsageInput, RepresentedUsage, TurnWindow, UsageCostGroupRow,
    UsageHistoryGitStatsInput, UsageHistoryRepository, UsageRollupRow, UsageWindow, UsageWindowTotals,
};
