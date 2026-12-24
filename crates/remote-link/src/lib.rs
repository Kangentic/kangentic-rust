//! The link between this computer and a remote host, for projects whose agents run there over SSH.
//!
//! - [`protocol`]: the frames, the stream that survives a dropped connection, and the messages.
//!
//! The state machines do no input or output of their own. They take what happened and the time, and hand
//! back what to do, so a test drives them without a network, a process or a clock.

pub mod error;
pub mod json;
pub mod protocol;

/// A time in milliseconds since 1970, as `Date.now()` gives it.
///
/// The wall clock and not a steady one: after this computer slept, a link has to see at once that the host
/// has been silent for too long.
pub type Millis = u64;
