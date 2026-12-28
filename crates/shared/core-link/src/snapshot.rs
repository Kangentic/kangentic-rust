//! How a window finds the terminal of a session. The process that holds the terminals answers it.

use serde::{Deserialize, Serialize};

use crate::message::{Request, TerminalId};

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

/// What a window draws before it joins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSnapshot {
    pub data: String,
    /// `None` for a session that has had no terminal since the host started.
    pub place: Option<TerminalPlace>,
}

/// Where a window joins a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalPlace {
    pub terminal: TerminalId,
    /// The first byte that the scrollback does not have.
    pub offset: u64,
}
