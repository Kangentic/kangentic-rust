//! The state behind the screens: `src/renderer/stores/` in the original.
//!
//! `ui-stores-board` has the board, the panels of a task's window and the Command Terminal. This crate has the
//! rest, in the same shape. A [`Store`] holds a state and tells who listens which fields
//! changed. A change that touches nothing else is a function of the state, such as
//! [`agent_drive::AgentDriveState::set_agent_driving`]. An action that calls the main process is a function of
//! a handle, such as [`mobile::Mobile`], which asks the window through a trait and gives back a [`Running`].
//!
//! - **A handle is one store.** Its clones are the same store, so give each window one and hand out clones.
//! - **An error comes back** as `Running<Result<_, CaughtError>>` only where the original lets it through.
//!   Where the original catches it, the action reports it or drops it itself.
//! - **Nothing is kept for Vite's hot reload,** which `hmr-store-pin.ts` and the `import.meta.hot` parts of the
//!   originals are for. A Rust window has none.
//!
//! No screen library, files, threads or clock are in here, and it builds for `wasm32-unknown-unknown`.

pub mod accounts;
pub mod agent_drive;
pub mod announcements;
pub mod backlog;
pub mod config;
pub mod dictation;
pub mod features;
mod handle;
pub mod ids;
pub mod knowledge_graph;
pub mod leftover_processes;
pub mod local_artifacts;
pub mod mobile;
pub mod monitor;
pub mod monitor_rows;
pub mod next_project;
pub mod open;
pub mod pop_out;
pub mod pr_sign_in;
pub mod project_cache;
pub mod projects;
pub mod session_lifecycle_hooks;
pub mod sessions;
mod setting_ahead;
pub mod ssh;
pub mod toasts;
pub mod updater;
pub mod usage_dashboard;
pub mod workflows;
pub mod workflows_page;

/// The board. `board-store.ts` only puts its parts together, and [`Board`] has them all.
pub use kangentic_ui_stores_board::board::{Board, BoardField, BoardState};
pub use kangentic_ui_stores_board::{
    ById, Ids, Rows, Running, Shared, State, Store, Subscription, put, rows, start, take_out,
    toggle, window,
};
