//! What the desktop app and a paired phone say to each other: the messages, the pairing ceremony and
//! the encryption around both.
//!
//! The crate opens no file, socket, thread or process, so a screen can use it in the window's page. What
//! it needs from outside is passed in: random bytes through
//! [`RandomSource`](crypto::random::RandomSource), and the time as an argument.

#[macro_use]
mod wire_enum;

pub mod capabilities;
pub mod crypto;
pub mod events;
pub mod pairing;
pub mod roster;
pub mod transport;
pub mod version;
pub mod wire;
