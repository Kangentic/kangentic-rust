//! A browser pane inside the app's window, which agents drive.
//!
//! A [`PaneSystem`] makes the panes. The one of the app is in the crate `kangentic-chromium-pane`. [`UnavailablePanes`]
//! refuses to create a pane, for a build that has no browser.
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
mod error;
mod geometry;
mod pane;
mod profile;
mod protocol;
mod reply;
mod scroll_bars;
mod unavailable;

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
