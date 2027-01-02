//! What each tool an agent calls does on a board: `src/main/agent/commands/` of the original.
//!
//! [`run`] takes a command's name, its arguments and a [`CommandContext`], which says for which project and for
//! whom it runs. The tool list and its argument checks are another crate's.
//!
//! **One thread.** Like `kangentic-workflows`, nothing here is `Send`: the original relies on nothing coming
//! between two lines unless there is an `await` between them. Arguments and answers are plain data, so a caller
//! on another thread sends them over.
//!
//! **A project's database** is a lock that other threads wait for, so no command holds one over an `.await`.
//!
//! **What another part of the app does** is a trait in [`app`], one for each part.

pub mod app;
mod artifacts;
mod automations;
mod board;
mod board_resolver;
mod columns;
mod commands;
mod context;
mod error;
mod js;
mod params;
mod response;
pub mod retrieval;
mod sessions;
mod tasks;
mod workflows;

#[cfg(test)]
mod tests;

pub use artifacts::local_artifacts_move_refusal;
pub use board::inventory::ListedTask;
pub use board::search::{BacklogHit, BoardHit, SearchScope, TaskStatus};
pub use board_resolver::{BoardAsked, require_board};
pub use columns::column_resolver::{ColumnChoice, ColumnResolution, resolve_column};
pub use columns::profiles::{Values, find_profile};
pub use commands::{COMMANDS, run};
pub use context::{Caller, CapturedKit, CommandContext};
pub use error::CommandError;
pub use kangentic_shared_content::board::task_description_limit::TASK_DESCRIPTION_MAX_LENGTH;
pub use response::{CommandResponse, Picture, PictureType};
pub use sessions::structured_transcript::{
    ConversationReader, ParsedTranscript, ReadError, SavedConversation, SavedFrom,
    render_structured_transcript,
};
pub use tasks::attachments::StagedAttachment;
pub use tasks::task_edit_note::{agent_can_run, column_with_agent_state};
pub use tasks::task_report::to_task_report_wire;
pub use tasks::task_resolver::resolve_task;
pub use tasks::{AskedMove, ProjectInMove, describe_project_move, move_task_to_project};

/// How long a message that goes with a move, or is sent to an agent, may be.
pub const MOVE_MESSAGE_MAX_CHARS: usize = 20_000;
