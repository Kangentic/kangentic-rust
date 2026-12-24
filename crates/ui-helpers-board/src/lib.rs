//! What the screens share for the board, focus, sounds, dictation and number formats: 52 files of
//! `src/renderer/utils/` in the original, one module each under the same name.
//!
//! - **State a whole page shares** is a type with `page()`, such as `DiffScrollMemory::page()`. It was a
//!   variable of its module.
//! - **No screen library.** A React hook's logic is here as plain functions and types. The screen that uses it
//!   connects it.
//! - **No files, threads, processes or clock.** This crate runs in the window's page and builds for
//!   `wasm32-unknown-unknown`. A function that needs the time takes it.

mod js;
mod page_wide;

pub mod account_cards;
pub mod agent_display_name;
pub mod board_task_index;
pub mod chunk_load_error;
pub mod command_terminal_panel;
pub mod description_mentions;
pub mod diff_scroll_memory;
pub mod dnd_accessibility;
pub mod external_issue_link;
pub mod folding_edge_drag;
pub mod format_session;
pub mod gpu_notice;
