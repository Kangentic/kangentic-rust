//! The terminal host over `core-link`: what the app and the windows ask it, and both ends of the app's side.
//!
//! The original's two processes post messages to each other. `core-link` has questions with one answer, so:
//! - What the app says goes out as [`TellHost`], in order, and the answer only says that it was heard.
//! - What the host says waits in its [`Outbox`]. The app asks for it with [`NextNews`], over and over. The host
//!   keeps each item until the app says that it has it, so none is lost, and answers as soon as there is one.
//!
//! A window asks for a [`SnapshotOf`] a session and joins its terminal on its own.

mod launcher;
mod outbox;

use kangentic_core_link::Request;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::core::windows::TerminalSnapshot;
use crate::protocol::ToHost;

pub(crate) use self::launcher::CONNECT_WAIT;
pub use self::launcher::{LauncherParts, LinkLauncher};
pub use self::outbox::{Outbox, OutboxItem};

/// What the app tells the host, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TellHost(pub Vec<ToHost>);

impl Request for TellHost {
    const NAME: &'static str = "pty-host:tell";
    type Answer = ();
}

/// Asks for what the host said after the first `after` items. Answered once there is something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextNews {
    pub after: u64,
}

impl Request for NextNews {
    const NAME: &'static str = "pty-host:news";
    /// Each is an [`OutboxItem`].
    type Answer = Vec<Box<RawValue>>;
}

/// Asks which process this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPid;

impl Request for HostPid {
    const NAME: &'static str = "pty-host:pid";
    type Answer = u32;
}

/// Asks what a session has printed, and where to join its terminal to go on from there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotOf {
    pub session_id: String,
    /// Wait for the redraw after a resize first.
    pub settle: bool,
}

impl Request for SnapshotOf {
    const NAME: &'static str = "pty-host:snapshot";
    type Answer = TerminalSnapshot;
}
