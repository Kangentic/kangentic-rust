//! What the three programs of the app say to each other beside the messages of the original, which are in
//! `kangentic-artifact-viewer`: the page, the window's program and the core.
//!
//! - [`messages`]: between the page and the core. [`page_logged`] is one more of them.
//! - `window_messages`: between the window's program and the core. The page has none of it.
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
#[cfg(not(target_family = "wasm"))]
pub mod window_messages;
