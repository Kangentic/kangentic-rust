//! The app's root, its error handling, and the hooks around terminals.
//!
//! - **[`frame::Frame`] is what the hooks here work with:** the stores they read, the way to the main process, and
//!   what the original kept in variables of a module. Whoever starts the app makes one, keeps it in a
//!   `GlobalSignal` so that a live update does not reset it, and gives it to the root.
//! - **[`terminal_page::TerminalPage`] is the same for the hooks of a terminal:** what all terminals of a window share.
//! - **A hook has its original's name** in a module of that name below [`hooks`]. Its logic that needs no page
//!   is a function or a type beside it.

pub mod app;
pub mod app_window;
pub mod browser_page;
pub mod diff_viewer;
pub mod error_reporting;
pub mod frame;
mod helper_toasts;
pub mod hooks;
pub mod index;
pub mod main_window;
pub mod session_line;
pub mod terminal_page;

pub use app::App;
pub use app_window::{AppStores, AppWindow, AppWindowParts};
pub use frame::{Frame, FrameHost, FrameParts, use_frame, use_frame_provider};
pub use main_window::{MainWindow, MainWindowParts};
pub use terminal_page::{
    TerminalPage, TerminalPageParts, use_terminal_page, use_terminal_page_provider,
    use_terminal_presses,
};
