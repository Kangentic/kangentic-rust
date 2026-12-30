//! Windows that open on their own: a part of the app, detached into a window of the operating system.
//!
//! [`PopOutWindowManager`] opens, finds and closes them, and keeps one built ahead of its open. It is the one
//! place that builds such a window. [`WindowBroadcast`] sends them what they listen for.
//!
//! All of it lives on the thread that owns the app's windows, and no type here is `Send`. In the original no
//! other code runs between two steps of an open, a close or a sweep, and a window built between the steps of a
//! sweep would keep the app from quitting. A caller on another thread posts its call to that thread. Only the
//! future of [`PopOutWindowManager::await_adoption`] may leave it.
//!
//! The window library is behind [`WindowSystem`] and [`PopOutWindow`]. It tells the manager what happens to a
//! window through [`PopOutWindowManager::window_event`]. The manager borrows nothing while it calls either
//! one, so a close, a move or a resize may be told inside the call that caused it. Building a window and
//! starting its page tell nothing before they return.

mod cascade;
mod displays;
mod manager;
mod placement;
mod window;
mod window_broadcast;

pub use cascade::{CASCADE_STEP_PX, cascade_pop_out_position};
pub use displays::display_matching;
pub use manager::{
    BoundsSaveHold, OpenContext, OpenOptions, PREWARM_BUILD_DELAY, PREWARM_FAILURE_LIMIT,
    PREWARM_LINGER, PopOutError, PopOutServices, PopOutWindowManager,
};
pub use placement::{Placement, PlacementInput, choose_pop_out_placement};
pub use window::{
    Display, MessageTarget, NewWindow, PopOutApp, PopOutPage, PopOutWindow, Rect, SavedBounds,
    WindowError, WindowEvent, WindowSystem,
};
pub use window_broadcast::{RecordPush, WindowBroadcast};
