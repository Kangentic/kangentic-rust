//! The app's windows on Windows and Linux, and on macOS in a package. The Chromium that draws the Browser panes draws the app's own pages
//! too, so no other browser is started.
//!
//! Tauri takes its windows and pages from a runtime, and [`Windows`] is one. The windows are of `tao`, as with Tauri's own.
//! A page is one of the `chromium` crate that fills its window. Its files, its calls and the app's channels go through the
//! messages of the browser, and nothing listens on the network for them.
//!
//! What the app does before the first window:
//!
//! - [`draw_with`] says which browser draws the pages. That one gets [`window_thread`].
//! - [`keep_drawing`] says that somebody works in the pages while nobody sees their windows. Else they rest then, on Windows and Linux.
//! - Tauri's builder gets [`CALLS`] as `invoke_system`, and [`send_to_channel`] as `channel_interceptor`.
//!
//! On Linux a window needs X11, because Chromium lays a page only into a window of X11. On a desktop with Wayland it goes
//! through `XWayland`.

mod calls;

mod builder;
#[cfg(not(target_os = "macos"))]
mod cover;
mod page;
mod runtime;
mod shapes;
mod system;
mod window;

pub use calls::CALLS;
pub use page::{ChannelBody, Page, draw_with, keep_drawing, page, send_to_channel};
pub use runtime::{Handle, Windows, window_thread};
