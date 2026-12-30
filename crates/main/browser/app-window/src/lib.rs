//! The app's windows on Linux, and on macOS in a package. The Chromium that draws the Browser panes draws the app's own pages
//! too, so no WebKit is started.
//!
//! Tauri takes its windows and pages from a runtime, and [`Windows`] is one. The windows are of `tao`, as with Tauri's own.
//! A page is one of the `chromium` crate that fills its window. Its files, its calls and the app's channels go through the
//! messages of the browser, and nothing listens on the network for them.
//!
//! What the app does before the first window:
//!
//! - [`draw_with`] says which browser draws the pages. That one gets [`window_thread`].
//! - Tauri's builder gets [`CALLS`] as `invoke_system`, and [`send_to_channel`] as `channel_interceptor`.
//!
//! On Linux a window needs X11, because Chromium lays a page only into a window of X11. On a desktop with Wayland it goes
//! through `XWayland`.
#![cfg(any(target_os = "linux", target_os = "macos", test))]
#![cfg_attr(
    not(any(target_os = "linux", target_os = "macos")),
    allow(dead_code, reason = "Windows only tests it")
)]

mod calls;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod builder;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod page;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod runtime;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod shapes;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod system;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod window;

pub use calls::CALLS;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use page::{ChannelBody, Page, draw_with, page, send_to_channel};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use runtime::{Handle, Windows, window_thread};
