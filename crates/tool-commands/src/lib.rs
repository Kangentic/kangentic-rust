//! What each tool an agent calls does on a board: `src/main/agent/commands/` of the original.
//!
//! [`run`] takes a command's name, its arguments and a [`CommandContext`], which says for which project and for
//! whom it runs. The tool list and its argument checks are another crate's.
//!
//! **One thread.** Like `kangentic-workflow-core`, nothing here is `Send`: the original relies on nothing coming
//! between two lines unless there is an `await` between them. Arguments and answers are plain data, so a caller
//! on another thread sends them over.
//!
//! **A project's database** is a lock that other threads wait for, so no command holds one over an `.await`.
//!
//! **What another part of the app does** is a trait in [`app`], one for each part.

mod accounts;
mod activity_intervals;
pub mod app;
mod artifact_params;
mod artifacts;
mod attachments;
mod automations;
mod background;
mod backlog;
mod board_stats;
mod bounded_tail_read;
mod column_detail;
mod column_enums;
mod column_resolver;
mod column_task_order;
mod columns;
mod commands;
mod context;
mod design_guide;
mod dev_ports;
mod error;
mod handoffs;
mod inventory;
mod js;
mod label_and_priority;
mod params;
mod profiles;
mod prompts;
mod query_db;
mod response;
pub mod retrieval;
mod running_work_guard;
mod search;
mod session_files;
mod sessions;
mod structured_transcript;
mod task_edit_note;
mod task_knowledge_lines;
mod task_ordering;
mod task_report;
mod task_resolver;
mod tasks;
mod transcripts;
mod usage;
mod workflows;

#[cfg(test)]
mod tests;

pub use artifacts::local_artifacts_move_refusal;
pub use attachments::StagedAttachment;
pub use column_resolver::{ColumnChoice, ColumnResolution, list_active_swimlanes, resolve_column};
pub use commands::{COMMANDS, run};
pub use context::{Caller, CapturedKit, CommandContext};
pub use error::CommandError;
pub use inventory::ListedTask;
pub use kangentic_shared_content::board::task_description_limit::TASK_DESCRIPTION_MAX_LENGTH;
pub use profiles::{Values, find_profile};
pub use response::{CommandResponse, Picture, PictureType};
pub use search::{BacklogHit, BoardHit, SearchScope, TaskStatus};
pub use structured_transcript::{
    ConversationReader, ParsedTranscript, ReadError, SavedConversation, SavedFrom,
    render_structured_transcript,
};
pub use task_edit_note::{agent_can_run, column_with_agent_state};
pub use task_report::to_task_report_wire;
pub use task_resolver::resolve_task;
pub use tasks::move_task_to_project;

/// How long a message that goes with a move, or is sent to an agent, may be.
pub const MOVE_MESSAGE_MAX_CHARS: usize = 20_000;
