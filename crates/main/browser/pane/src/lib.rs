//! A browser pane inside the app's window, which agents drive.
//!
//! [`browser_panes`] gives the [`PaneSystem`] of this computer. On Windows that is WebView2. macOS and
//! Linux get [`UnavailablePanes`], which refuses to create a pane.
//!
//! The app fills two traits: [`WindowThread`], which runs work on the thread that owns the windows, and
//! [`PaneClient`], which hears what a pane does and decides what its page may do. Everything else can be
//! called from any thread. Each call starts its work at once and answers with a [`Reply`], so a caller
//! that does not need the answer can drop it.
//!
//! A page that hangs or has crashed never answers a command, so the caller sets a time limit for each. Dialogs are
//! answered through [`PaneClient`], because an answer by a DevTools command comes too late.

mod certificate;
mod client;
#[cfg(any(windows, test))]
mod deleted;
mod error;
mod geometry;
mod pane;
mod profile;
mod protocol;
#[cfg(any(windows, test))]
mod queue;
mod reply;
mod scroll_bars;
#[cfg(any(windows, test))]
mod turns;
mod unavailable;
#[cfg(any(windows, test))]
mod waiting;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;
use std::sync::Arc;

pub use certificate::{CertificateAnswer, certificate_answer};
pub use client::{
    DialogAnswer, DialogKind, DialogRequest, DownloadRequest, KeyPress, NavigationError,
    NavigationRequest, PaneClient, PaneEvent, PermissionKind, PermissionRequest, PopupOpener,
    PopupRequest, ProcessFailure, ProcessFailureReason, ProcessKind,
};
pub use error::PaneError;
pub use geometry::Rect;
pub use pane::{
    Pane, PaneProcess, PaneSetup, PaneState, PaneSystem, Place, SavedProfile, Tint, WindowHandle,
    WindowThread, still_picture,
};
pub use profile::{ProfileName, ProfileNameRefused};
pub use protocol::{Answer, CdpEvent, CdpEventSender, CdpEvents, RawCdpEvent, cdp_events};
pub use reply::{Reply, ReplyTo, reply};
pub use scroll_bars::scroll_bars_back;
pub use unavailable::UnavailablePanes;
#[cfg(windows)]
pub use windows::{AppBrowser, PageWork, WithPage, own_page};

/// The browser panes of this computer, in a browser of their own. `data_dir` holds every profile's cookies and storage.
///
/// On Windows the app takes [`AppBrowser::panes`], because a second browser costs 120 MB and 200 ms at the first pane.
/// WebView2 refuses to open a pane of these in the folder that the app's own screen uses. A program without a window can
/// still ask which profiles are in there.
///
/// Nothing starts until the first pane is created.
#[must_use]
pub fn browser_panes(thread: Arc<dyn WindowThread>, data_dir: PathBuf) -> Arc<dyn PaneSystem> {
    #[cfg(windows)]
    {
        Arc::new(windows::WindowsPanes::apart(thread, &data_dir))
    }
    #[cfg(not(windows))]
    {
        let _ = (thread, data_dir);
        Arc::new(UnavailablePanes)
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn names_the_browser_of_this_computer() {
        // A Windows 11 always has one.
        let version = super::windows::browser_version().unwrap_or_default();
        let major = version
            .split('.')
            .next()
            .and_then(|major| major.parse::<u32>().ok());
        assert!(major.is_some_and(|major| major > 100), "{version}");
    }
}
