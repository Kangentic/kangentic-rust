//! The app's root, its error handling, and the hooks around terminals.
//!
//! - **[`frame::Frame`] is what the hooks here work with:** the stores they read, the way to the main process, and
//!   what the original kept in variables of a module. Whoever starts the app makes one, keeps it in a
//!   `GlobalSignal` so that a live update does not reset it, and gives it to the root.
//! - **A hook has its original's name** in a module of that name below [`hooks`]. Its logic that needs no page
//!   is a function or a type beside it.

pub mod diff_viewer;
pub mod error_reporting;
pub mod frame;
pub mod hooks;

pub use frame::{Frame, FrameHost, FrameParts, use_frame, use_frame_provider};
