//! What the phone sends when the person taps Confirm.
//!
//! It opens only when both sides heard the same handshake, so it carries no code of its own. There is no
//! message for "no": a phone that backs out closes the connection, and the desktop times out.

use crate::crypto::CryptoError;
use crate::crypto::cipher_state::CipherState;

const PLAINTEXT: &[u8] = b"kangentic-pairing-confirm-v1";

/// Seals the frame, under the pairing's
/// [`initiator_to_responder`](crate::crypto::handshake::FinishedHandshake::initiator_to_responder).
///
/// # Errors
/// When the nonces are used up, which one frame never does.
pub fn seal_pairing_confirm(
    initiator_to_responder: &mut CipherState,
) -> Result<Vec<u8>, CryptoError> {
    initiator_to_responder.encrypt_with_ad(&[], PLAINTEXT)
}

/// Whether `frame` is the phone's yes.
///
/// A no ends nothing. Anyone who can see the relay's address can send a bad frame, so the desktop ignores
/// it and waits on, and the state still opens the right one.
#[must_use]
pub fn open_pairing_confirm(initiator_to_responder: &mut CipherState, frame: &[u8]) -> bool {
    initiator_to_responder
        .decrypt_with_ad(&[], frame)
        .is_ok_and(|plaintext| plaintext == PLAINTEXT)
}
