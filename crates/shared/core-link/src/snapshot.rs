//! How a window finds the terminal of a session. The process that holds the terminals answers it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::message::{Failure, Request, TerminalId};

/// Asks what a session has printed, and where to join its terminal to go on from there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotOf {
    pub session_id: String,
    /// Wait for the redraw after a resize first.
    pub settle: bool,
    /// All that is kept. Without it a long output comes as its end alone, because a window shows that sooner.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
}

impl Request for SnapshotOf {
    const NAME: &'static str = "pty-host:snapshot";
    type Answer = TerminalSnapshot;
}

/// Asks the core something, and for the snapshot once the core has answered.
///
/// The window sends the second question by itself. A page would send it only after it has heard the first answer, and a
/// page that is drawing a window hears nothing until that is done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotAfter {
    /// The name of the message to the core, such as the one for a new size.
    pub name: String,
    pub params: Value,
    pub snapshot: SnapshotOf,
}

impl Request for SnapshotAfter {
    const NAME: &'static str = "pty-host:snapshotAfter";
    /// What the core said, and the snapshot. When the core refuses, nobody asks for a snapshot, and that failure is the
    /// answer.
    type Answer = (Value, SnapshotOrFailure);
}

/// The second half of the answer to [`SnapshotAfter`]. What the core said holds also when there is no snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SnapshotOrFailure {
    Snapshot(TerminalSnapshot),
    Failed { failure: Failure },
}

impl From<SnapshotOrFailure> for Result<TerminalSnapshot, Failure> {
    fn from(answer: SnapshotOrFailure) -> Self {
        match answer {
            SnapshotOrFailure::Snapshot(snapshot) => Ok(snapshot),
            SnapshotOrFailure::Failed { failure } => Err(failure),
        }
    }
}

/// What a window draws before it joins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSnapshot {
    pub data: String,
    /// Whether more is kept than `data` has. [`SnapshotOf::whole`] gives it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_cut: bool,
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
