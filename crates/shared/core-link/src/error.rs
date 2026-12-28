use std::io;

use kangentic_run_guard::RunRefused;

use crate::message::{Failure, PROTOCOL_VERSION, Role};

/// Why the link could not do what it was asked.
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error(transparent)]
    Refused(#[from] RunRefused),
    #[error("the {role} is already running for this data folder")]
    AlreadyRunning { role: Role },
    #[error("the {role} is not running")]
    NotRunning { role: Role },
    #[error("the program that answered for the {role} belongs to another user")]
    NotOurs { role: Role },
    #[error(
        "the {role} speaks version {theirs} of the link and this window speaks {}",
        PROTOCOL_VERSION
    )]
    OtherProtocol { role: Role, theirs: u64 },
    #[error("that terminal belongs to an earlier run")]
    OtherRun,
    #[error("no such terminal")]
    UnknownTerminal,
    #[error("the terminal has written {end} bytes, and byte {asked} was asked for")]
    PastEnd { asked: u64, end: u64 },
    /// Sent or not, it was not answered, and it may have been carried out.
    #[error("the connection was lost before the answer")]
    ConnectionLost,
    #[error(transparent)]
    Failed(#[from] Failure),
    #[error("nothing answers to {name}")]
    UnknownName { name: String },
    #[error("two services are both called {name}")]
    DuplicateName { name: &'static str },
    #[error("a message of {bytes} bytes is over the limit of {limit}")]
    TooLarge { bytes: usize, limit: usize },
    #[error("the other end broke the protocol: {0}")]
    Malformed(&'static str),
    #[error("a message could not be written or read: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}
