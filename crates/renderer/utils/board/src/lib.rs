//! What the screens share for the board, focus, sounds, dictation and number formats: 52 files of
//! `src/renderer/utils/` in the original, one module each under the same name. The exceptions are
//! `dnd-sensor-options`, `hmr-flag` and `hmr-generation`. Of the first, the distance a drag starts at is in
//! [`input::dnd_accessibility`], and the keyboard's option, which is a function of the drag library, waits for the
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

pub mod board;
pub mod browser;
pub mod dictation;
pub mod format;
pub mod input;
mod js;
mod registration;
pub mod terminal;

pub use registration::Registration;

pub mod open;
pub mod page;

pub mod board_task_index;
pub mod chunk_loader;
pub mod dev_restart;
pub mod diff_scroll_memory;
pub mod git_branches;
pub mod renderer_failure;
