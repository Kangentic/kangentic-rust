//! The Browser panes in the windows of the app: the pages themselves, the windows that they open, and what the browser's
//! parts ask of the windows, the disk and the databases.
//!
//! The real panes are in the window's program. What is here speaks to them through `PaneSystem` and `Pane` of
//! `kangentic-browser-pane`, and does not know which browser draws them.

pub mod messages;
pub mod outside;
pub mod popups;
pub mod seat;
pub mod shown;
pub mod windows;
mod without_windows;

#[cfg(not(windows))]
pub use crate::browser::panes::without_windows::chromium_panes;
pub use crate::browser::panes::without_windows::{
    BROWSER_FOLDER, PANES_FOLDER, panes_without_windows,
};
