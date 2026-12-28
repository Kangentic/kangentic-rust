//! The encryption between a phone and the desktop.
//!
//! Every cipher, hash and key exchange comes from a library. This module only puts them together the
//! way the phone does.

pub mod cipher_state;
pub mod handshake;
pub mod primitives;
pub mod push;
pub mod random;
pub mod sas;
pub mod secretstream;
pub mod slot;

use random::RandomError;

/// Why something could not be encrypted, decrypted, signed or agreed. The texts are the original's, the
/// ones its cryptography library raises included. Only `MessageTooLong`, `Random` and `Handshake` have
/// texts of their own, because the original has no such errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CryptoError {
    #[error("{label} must be {expected} bytes, got {got}")]
    Length {
        label: &'static str,
        expected: usize,
        got: usize,
    },
    /// A peer sent one of the few keys that give everyone the same shared secret.
    #[error("invalid private or public key received")]
    InvalidPublicKey,
    #[error("invalid tag")]
    InvalidTag,
    #[error("\"ciphertext\" expected length >= tagLength=16")]
    ShortCiphertext,
    #[error("the message is too long to encrypt")]
    MessageTooLong,
    #[error("hex string expected, got unpadded hex of length {0}")]
    HexLength(usize),
    #[error("hex string expected, got non-hex character \"{pair}\" at index {index}")]
    HexCharacter { pair: String, index: usize },
    #[error(transparent)]
    Random(#[from] RandomError),

    #[error("No more messages remain in this handshake pattern")]
    NoMoreMessages,
    #[error("Local \"{0}\" key required for this token but not available")]
    LocalKeyMissing(&'static str),
    #[error("Remote \"{0}\" key required for this token but not available")]
    RemoteKeyMissing(&'static str),
    #[error("Noise CipherState nonce space exhausted")]
    NonceExhausted,
    /// The handshake library refused something this crate gave it, which is a bug here.
    #[error("the handshake could not be set up: {0}")]
    Handshake(String),

    #[error("Secretstream frame is too short to contain a tag byte")]
    MissingFrameTag,
    #[error("Secretstream counter space exhausted; re-handshake required")]
    CounterExhausted,
}
