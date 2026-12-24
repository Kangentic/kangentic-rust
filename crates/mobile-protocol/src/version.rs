//! The protocol version, which both sides mix into every handshake.

/// Raised on any change an older peer cannot follow: framing, message shapes, handshake patterns, or how
/// a relay slot id is made.
///
/// It is part of every handshake's prologue, so two peers on different versions fail the handshake
/// instead of quietly using the older one.
pub const PROTOCOL_VERSION: &str = "3";

/// The handshake prologue for `version`. Pass [`PROTOCOL_VERSION`] unless a test needs a mismatch.
#[must_use]
pub fn encode_protocol_version(version: &str) -> Vec<u8> {
    format!("kangentic-bridge-v{version}").into_bytes()
}
