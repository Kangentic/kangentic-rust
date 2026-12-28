//! Chromium inside the app itself, for macOS. No window of another program can sit inside one of the app there, so
//! the helper program of the other systems cannot draw a pane.
//!
//! The desk stays as it is. It starts a [`Launcher`](crate::app_side::Launcher) here too, and what it sends goes to
//! the same page code as in the helper, on the app's main thread and with no pipe between.
//!
//! What needs no Mac to be tested is in the files of this folder: the order of the work on the main thread, the turns
//! of Chromium's loop, the rule that Chromium starts once, the points of the screen and the folders of the bundle.
//! `mac` holds the rest.

pub(crate) mod bundle;
pub(crate) mod life;
#[cfg(all(target_os = "macos", feature = "engine"))]
pub(crate) mod mac;
pub(crate) mod points;
pub(crate) mod pump;
pub(crate) mod turns;
