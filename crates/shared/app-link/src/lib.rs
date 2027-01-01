//! What the page says to the core and hears from it beside the messages of the original, which are in
//! `kangentic-window-api`. What the core and the window's program say to each other is in `kangentic-window-link`.
//!
//! - [`messages`]: between the page and the core. [`page_logged`] is one more of them.
//! - [`pane_messages`]: about the page of a Browser pane.
//! - [`window_arguments`]: what a page is told when its window opens.
//! - [`start_list`]: what may run before the board can be used.
//! - [`dev`]: whether this build has the tools for developers.

pub mod dev;
pub mod messages;
pub mod page_logged;
pub mod pane_messages;
pub mod start_list;
pub mod window_arguments;
