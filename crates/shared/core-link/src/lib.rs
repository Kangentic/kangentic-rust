//! The link between a window and the processes that outlive it.
//!
//! The core and the process that holds the terminals each [`claim`] an endpoint in the data folder and
//! serve it. A window [connects](Window::connect) to both, so a keystroke and its echo never pass
//! through the core. Closing or crashing a window ends neither process and no agent.
//!
//! - **Requests** ([`Request`]) are answered once, and start in the order they were sent.
//! - **State** ([`Topic`], [`SharedState`]) arrives whole, then change by change, in one order for every
//!   window.
//! - **Terminals** ([`Terminals`]) have a connection each. Output is numbered by byte, so a window that
//!   comes back continues at the byte after its last one.
//!
//! Nothing is sent twice after a connection is lost, typed input included. What was not answered fails
//! with [`LinkError::ConnectionLost`], and the caller decides.
//!
//! A screen runs in the window's page, where none of this exists. Built for wasm, the crate holds only
//! the message types.

mod message;
mod snapshot;

pub use message::{
    Failure, JoinFrom, PROTOCOL_VERSION, Request, Role, RunId, TerminalId, Topic, Update,
};
pub use snapshot::{SnapshotAfter, SnapshotOf, SnapshotOrFailure, TerminalPlace, TerminalSnapshot};

#[cfg(not(target_family = "wasm"))]
mod endpoint;
#[cfg(not(target_family = "wasm"))]
mod error;
#[cfg(not(target_family = "wasm"))]
mod frame;
#[cfg(not(target_family = "wasm"))]
mod output;
#[cfg(not(target_family = "wasm"))]
mod server;
#[cfg(not(target_family = "wasm"))]
mod start;
#[cfg(not(target_family = "wasm"))]
mod state;
#[cfg(not(target_family = "wasm"))]
mod window;

#[cfg(target_os = "linux")]
pub use self::endpoint::program_of;
#[cfg(not(target_family = "wasm"))]
pub use self::{
    error::LinkError,
    output::{OutputLimits, TerminalOutput},
    server::{Claim, OpenTerminal, Services, Terminals, WindowId, claim},
    start::{Detached, Ending, find_or_start, start_detached, start_watched},
    state::SharedState,
    window::{
        Follower, FollowerByName, TerminalEvent, TerminalInput, TerminalView, UpdateByName, Window,
    },
};
