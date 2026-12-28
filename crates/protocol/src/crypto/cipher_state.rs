//! One direction of a finished handshake (Noise section 5.1).

use super::CryptoError;
use super::primitives::{AEAD_KEY_LENGTH, aead_decrypt, aead_encrypt};

/// A key and the number of messages it has carried. The handshake library keeps its own while the
/// handshake runs, so one without a key, which passes everything through, does not exist here.
///
/// It cannot be cloned: two that go on from the same count would seal two messages under one nonce.
pub struct CipherState {
    key: [u8; AEAD_KEY_LENGTH],
    nonce: u64,
}

impl CipherState {
    #[must_use]
    pub const fn new(key: [u8; AEAD_KEY_LENGTH]) -> Self {
        Self { key, nonce: 0 }
    }

    /// The last nonce is reserved, so it is never used.
    const fn next_nonce(&self) -> Result<u64, CryptoError> {
        match self.nonce {
            u64::MAX => Err(CryptoError::NonceExhausted),
            nonce => Ok(nonce),
        }
    }

    /// # Errors
    /// When the nonces are used up.
    pub fn encrypt_with_ad(
        &mut self,
        associated_data: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let ciphertext = aead_encrypt(&self.key, self.next_nonce()?, associated_data, plaintext)?;
        self.nonce += 1;
        Ok(ciphertext)
    }

    /// Moves on to the next message only when this one opens, so the right one can still arrive after
    /// any number of wrong ones.
    ///
    /// # Errors
    /// When the message is not the next one this key sealed, or the nonces are used up.
    pub fn decrypt_with_ad(
        &mut self,
        associated_data: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let plaintext = aead_decrypt(&self.key, self.next_nonce()?, associated_data, ciphertext)?;
        self.nonce += 1;
        Ok(plaintext)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_uses_the_reserved_nonce() {
        let at_the_last_nonce = || CipherState {
            key: [7; 32],
            nonce: u64::MAX - 1,
        };
        let sealed = at_the_last_nonce().encrypt_with_ad(b"", b"last").unwrap();
        let mut state = at_the_last_nonce();
        assert_eq!(state.decrypt_with_ad(b"", &sealed).unwrap(), b"last");
        assert_eq!(
            state.encrypt_with_ad(b"", b""),
            Err(CryptoError::NonceExhausted)
        );
        assert_eq!(
            state.decrypt_with_ad(b"", &sealed),
            Err(CryptoError::NonceExhausted)
        );
    }
}
