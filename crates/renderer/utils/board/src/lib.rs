//! What the screens share for the board, focus, sounds, dictation and number formats: 52 files of
//! `src/renderer/utils/` in the original, one module each under the same name. The exceptions are
//! `dnd-sensor-options`, `hmr-flag` and `hmr-generation`. Of the first, the distance a drag starts at is in
//! [`dnd_accessibility`], and the keyboard's option, which is a function of the drag library, waits for the
//! screens' drag code. The other two only serve Vite's hot reload and are not ported.
//!
//! - **State a whole window shares** was a variable of its module, and is a type here, such as
//!   `diff_scroll_memory::DiffScrollMemory`. The window makes one of each when it starts and hands it to the
//!   screens. Each keeps its state behind `&self`, and holds no borrow while it calls out.
//! - **The page, the main process, the clock and the stores** come in as traits, values or closures. `page`
//!   has the shared ones, and `open` what waits for a part of the app that is not ported yet.
//! - **No screen library.** A React hook's logic is here as plain functions and types. The screen that uses it
//!   connects it.
//! - **No files, threads, processes or clock.** This crate runs in the window's page and builds for
//!   `wasm32-unknown-unknown`. A function that needs the time takes it.

mod js;
mod registration;

pub use registration::Registration;

pub mod open;
pub mod page;

pub mod account_cards;
pub mod activity_reason_start;
pub mod after_sign_in_saved;
pub mod agent_display_name;
pub mod agent_input_focus_guard;
pub mod agent_pane_open;
pub mod auto_focus;
pub mod board_drop_preview;
pub mod board_prompt_start;
pub mod board_task_filter;
pub mod board_task_index;
pub mod board_workflow;
pub mod browser_navigation_registry;
pub mod chunk_load_error;
pub mod chunk_loader;
pub mod column_run_groups;
pub mod command_terminal_panel;
pub mod crash_notice;
pub mod cycle_targets;
pub mod description_mentions;
pub mod dev_restart;
pub mod dictation_anchor;
pub mod dictation_hold;
pub mod dictation_sink;
pub mod dictation_target;
pub mod diff_clipboard;
pub mod diff_scroll_memory;
pub mod dnd_accessibility;
pub mod escape_ownership;
pub mod event_sound_player;
pub mod external_issue_link;
pub mod focus_top_board_terminal;
pub mod focused_sessions;
pub mod focused_terminals;
pub mod folding_edge_drag;
pub mod format_session;
pub mod format_tokens;
pub mod git_branches;
pub mod gpu_notice;
pub mod guest_text_target;
pub mod keybindings;
pub mod overlay_gate;
pub mod renderer_failure;
pub mod task_progress;
pub mod terminal_anchor_registry;
pub mod terminal_arrival_focus;
pub mod terminal_capture_registry;
pub mod terminal_grid_registry;
pub mod text_target;
