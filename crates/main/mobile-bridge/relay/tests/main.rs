//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod client_edges;
mod common;
mod pairing;
mod pairing_edges;
mod push;
mod relay_network;
mod transport;
mod uploads;
