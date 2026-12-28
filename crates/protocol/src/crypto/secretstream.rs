//! The encryption of every message after the handshake.
//!
//! Each direction has its own key and nonce header, both derived from the handshake's chaining key, so
//! nothing more is sent to set it up. A message's nonce is the header with its last eight bytes XORed
//! with a counter that each side keeps for itself. A repeated, reordered or dropped message therefore
//! fails to open. There is no other check for it.

use super::CryptoError;
use super::primitives::{
    AEAD_KEY_LENGTH, XCHACHA_NONCE_LENGTH, derive_labeled_key, xaead_decrypt, xaead_encrypt,
};

/// What a frame is, sent in the open in front of it and authenticated with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameTag {
    Message,
    Rekey,
    Final,
    /// A tag this build does not know. Opening a frame does not check it.
    Unknown(u8),
}

impl From<u8> for FrameTag {
    fn from(byte: u8) -> Self {
        match byte {
            0 => Self::Message,
            1 => Self::Rekey,
            2 => Self::Final,
            other => Self::Unknown(other),
        }
    }
}

impl From<FrameTag> for u8 {
    fn from(tag: FrameTag) -> Self {
        match tag {
            FrameTag::Message => 0,
            FrameTag::Rekey => 1,
            FrameTag::Final => 2,
            FrameTag::Unknown(other) => other,
        }
    }
}

/// One direction of a session. It cannot be cloned, for the same reason as a
/// [`CipherState`](super::cipher_state::CipherState).
pub struct SecretstreamState {
    key: [u8; AEAD_KEY_LENGTH],
    nonce_header: [u8; XCHACHA_NONCE_LENGTH],
    counter: u64,
}

impl SecretstreamState {
    #[must_use]
    pub const fn new(key: [u8; AEAD_KEY_LENGTH], nonce_header: [u8; XCHACHA_NONCE_LENGTH]) -> Self {
        Self {
            key,
            nonce_header,
            counter: 0,
        }
    }

    fn next_nonce(&self) -> Result<[u8; XCHACHA_NONCE_LENGTH], CryptoError> {
        if self.counter == u64::MAX {
            return Err(CryptoError::CounterExhausted);
        }
        let mut nonce = self.nonce_header;
        for (byte, counted) in nonce[XCHACHA_NONCE_LENGTH - 8..]
            .iter_mut()
            .zip(self.counter.to_le_bytes())
        {
            *byte ^= counted;
        }
        Ok(nonce)
    }

    /// Seals the next frame.
    ///
    /// # Errors
    /// When the counter is used up.
    pub fn seal(&mut self, plaintext: &[u8], tag: FrameTag) -> Result<Vec<u8>, CryptoError> {
        let tag = [u8::from(tag)];
        let ciphertext = xaead_encrypt(&self.key, &self.next_nonce()?, &tag, plaintext)?;
        self.counter += 1;
        Ok([&tag, ciphertext.as_slice()].concat())
    }

    /// Opens the next frame. One that fails does not count, so the right one can still follow it.
    ///
    /// # Errors
    /// When it is not the frame the other side sealed next.
    pub fn open(&mut self, frame: &[u8]) -> Result<(FrameTag, Vec<u8>), CryptoError> {
        let (tag, ciphertext) = frame.split_first().ok_or(CryptoError::MissingFrameTag)?;
        let plaintext = xaead_decrypt(&self.key, &self.next_nonce()?, &[*tag], ciphertext)?;
        self.counter += 1;
        Ok((FrameTag::from(*tag), plaintext))
    }

    /// Moves on to a new key without a new handshake. The counter goes on from where it was.
    pub fn rekey(&mut self) {
        self.key = derive_labeled_key(&self.key, "kangentic-secretstream-rekey");
    }
}

/// Both directions, as one side sees them.
pub struct SecretstreamPair {
    pub send: SecretstreamState,
    pub receive: SecretstreamState,
}

/// Both directions of a session, from the chaining key of its finished handshake. What one side sends,
/// the side with the other `is_initiator` receives.
#[must_use]
pub fn derive_secretstream_pair(chaining_key: &[u8; 32], is_initiator: bool) -> SecretstreamPair {
    let initiator = SecretstreamState::new(
        derive_labeled_key(chaining_key, "kangentic-secretstream-key-initiator"),
        derive_labeled_key(chaining_key, "kangentic-secretstream-nonce-initiator"),
    );
    let responder = SecretstreamState::new(
        derive_labeled_key(chaining_key, "kangentic-secretstream-key-responder"),
        derive_labeled_key(chaining_key, "kangentic-secretstream-nonce-responder"),
    );
    if is_initiator {
        SecretstreamPair {
            send: initiator,
            receive: responder,
        }
    } else {
        SecretstreamPair {
            send: responder,
            receive: initiator,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_when_the_counter_is_used_up() {
        let mut state = SecretstreamState::new([1; 32], [2; 24]);
        state.counter = u64::MAX;
        assert_eq!(
            state.seal(b"", FrameTag::Message),
            Err(CryptoError::CounterExhausted)
        );
        assert_eq!(state.open(&[0; 17]), Err(CryptoError::CounterExhausted));
        assert_eq!(state.open(&[]), Err(CryptoError::MissingFrameTag));
    }
}
