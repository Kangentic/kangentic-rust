//! Where on the relay the two sides meet.
//!
//! The relay sees a slot id in the address, so an id is never a key or the pairing token itself. It is a
//! one-way hash of them.

use super::primitives::{bytes_to_hex, derive_labeled_key};

const SLOT_LENGTH: usize = 16;

/// The slot of a paired phone's sessions. Both sides know both static keys, so each works it out alone.
/// It never changes for a pairing.
#[must_use]
pub fn derive_session_slot_id(
    desktop_static_public_key: &[u8],
    phone_static_public_key: &[u8],
) -> String {
    let material = [desktop_static_public_key, phone_static_public_key].concat();
    bytes_to_hex(&derive_labeled_key::<SLOT_LENGTH>(
        &material,
        "kangentic-session-slot-v1",
    ))
}

/// The slot of one pairing.
#[must_use]
pub fn derive_pairing_slot_id(pairing_token: &[u8]) -> String {
    bytes_to_hex(&derive_labeled_key::<SLOT_LENGTH>(
        pairing_token,
        "kangentic-pairing-slot-v1",
    ))
}
