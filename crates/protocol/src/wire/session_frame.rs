//! The one byte in front of every frame of an ongoing session.
//!
//! A session repeats its handshake on the connection that also carries its messages. Without the byte a
//! handshake message and a sealed message look the same. Pairing never mixes the two, so it has none.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SessionFrameKind {
    Handshake = 0,
    Application = 1,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionFrameError {
    #[error("Session frame is too short to contain a kind byte")]
    TooShort,
    #[error("Unknown session frame kind: {0}")]
    UnknownKind(u8),
}

#[must_use]
pub fn wrap_session_frame(kind: SessionFrameKind, payload: &[u8]) -> Vec<u8> {
    let mut wrapped = Vec::with_capacity(payload.len() + 1);
    wrapped.push(kind as u8);
    wrapped.extend_from_slice(payload);
    wrapped
}

/// Splits a frame into its kind and the rest.
///
/// # Errors
/// When the frame is empty, or its first byte is not a kind.
pub fn unwrap_session_frame(frame: &[u8]) -> Result<(SessionFrameKind, &[u8]), SessionFrameError> {
    match frame.split_first() {
        None => Err(SessionFrameError::TooShort),
        Some((0, payload)) => Ok((SessionFrameKind::Handshake, payload)),
        Some((1, payload)) => Ok((SessionFrameKind::Application, payload)),
        Some((kind, _)) => Err(SessionFrameError::UnknownKind(*kind)),
    }
}
