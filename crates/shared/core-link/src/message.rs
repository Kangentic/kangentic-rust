//! What crosses the link, as types. Plain data only, so a screen can use them too.

use std::fmt;

use kangentic_shared_types::SeenByCore;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Raised when the two ends could misread each other. The core outlives the window that started it, so
/// after an update a new window can meet an old core. It is refused with both numbers.
pub const PROTOCOL_VERSION: u32 = 1;

/// Which long-lived process an endpoint belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// Projects, tasks and everything else that is not a terminal.
    Core,
    /// The process that owns every terminal.
    Terminals,
}

impl Role {
    /// The name used for its files and its endpoint.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Terminals => "terminals",
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// One run of a core. Offsets, revisions and terminal ids mean nothing in another run.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RunId(pub(crate) String);

impl fmt::Display for RunId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// One spawn of a terminal. A session that starts again gets a new one, because its id can be reused
/// while the old terminal is still ending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TerminalId(pub(crate) u64);

impl fmt::Display for TerminalId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Where a window starts reading a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JoinFrom {
    /// The first byte the terminal wrote. When it is no longer held, the first thing the window reads is a gap up
    /// to the oldest byte that is.
    Oldest,
    /// The first byte the window does not have: how many it read before, or the offset a screen
    /// snapshot was taken at.
    Offset(u64),
}

/// A question a window asks, answered once. Its name is the message name on the wire.
pub trait Request: Serialize + DeserializeOwned + Send + 'static {
    const NAME: &'static str;
    type Answer: Serialize + DeserializeOwned + Send + 'static;
}

/// A state the core owns and windows copy.
pub trait Topic: Send + Sync + 'static {
    const NAME: &'static str;
    type State: Serialize + DeserializeOwned + Send + 'static;
    /// One change to it. A removal is a change of its own, never a new value of what was removed.
    type Change: Serialize + DeserializeOwned + Send + 'static;
}

/// What a window following a topic receives. The first is always `Whole`.
pub enum Update<T: Topic> {
    /// Replaces everything the window held. It comes again when the window fell too far behind.
    Whole { revision: u64, state: T::State },
    /// The next change. `revision` is one more than the update before it.
    Change { revision: u64, change: T::Change },
}

/// Why a request failed, in the words of whoever answered it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{message}")]
pub struct Failure {
    /// The error's class, which callers tell failures apart by (`TypeError`).
    pub name: String,
    pub message: String,
    /// A system error's code (`ENOENT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The page makes no report of what the core has seen.
    #[serde(default, skip_serializing_if = "SeenByCore::is_no")]
    pub seen: SeenByCore,
}

impl Failure {
    #[must_use]
    pub fn new(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            message: message.into(),
            code: None,
            seen: SeenByCore::No,
        }
    }
}
