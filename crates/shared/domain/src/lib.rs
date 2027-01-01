//! The rules several parts of the app share: `src/shared/` of the original, by domain.
//!
//! Each module is one folder there. The types these rules work on are in `kangentic_shared_types`, and
//! are not exported again from here.
//!
//! - **A text the user reads** comes back as a `kangentic_i18n` message, or the function takes the
//!   language. The original hands a translator in, and English is its default.
//! - **[`js`]** holds what JavaScript does and Rust does not: `trim()`, lengths in UTF-16,
//!   `JSON.stringify`, `toFixed`. Use it in other crates too.
//!   `localeCompare` is `kangentic_i18n::compare_text`.
//! - **[`json_view`]** reads JSON that is dropped again, such as a line of a conversation, without copying it.
//! - **[`file_call`]** puts the call and the path into an error of the disk, and keeps what the system said.
//! - **[`missing_file`]** tells a file that is gone from a disk that does not answer.
//! - **No files, threads, processes or clock.** The screens use this crate, so it has to build for
//!   `wasm32-unknown-unknown`. A function that needs the time takes it.

pub mod activity_engine;
pub mod agent;
pub mod browser;
pub mod command_terminal;
pub mod config;
pub mod conversation;
pub mod dictation;
pub mod file_call;
pub mod git;
pub mod i18n;
pub mod issue_links;
pub mod js;
pub mod json_view;
pub mod missing_file;
pub mod mobile_bridge;
pub mod notifications;
pub mod pop_out;
pub mod project_boards;
pub mod pty;
pub mod release;
pub mod remote;
pub mod sessions;
pub mod templates;
pub mod terminal;
pub mod utils;
pub mod workflows;
