//! The one place that calls the cryptography libraries, apart from the handshake, which `snow` does.
//!
//! Keys that arrive from a file or a peer are slices, and their length is checked here.

use std::fmt;
use std::fmt::Write as _;

use blake2::Blake2s256;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, XChaCha20Poly1305};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hkdf::SimpleHkdf;
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};

use super::CryptoError;
use super::random::{RandomSource, random_array};

pub const X25519_KEY_LENGTH: usize = 32;
pub const ED25519_KEY_LENGTH: usize = 32;
pub const ED25519_SIGNATURE_LENGTH: usize = 64;
pub const AEAD_KEY_LENGTH: usize = 32;
pub const XCHACHA_NONCE_LENGTH: usize = 24;
pub const AEAD_TAG_LENGTH: usize = 16;

/// `bytes` as an array, or the original's complaint about their number.
///
/// # Errors
/// When there are not exactly `N` bytes.
pub fn exact_length<const N: usize>(
    bytes: &[u8],
    label: &'static str,
) -> Result<[u8; N], CryptoError> {
    bytes.try_into().map_err(|_| CryptoError::Length {
        label,
        expected: N,
        got: bytes.len(),
    })
}

/// A device's key pair for the handshake.
#[derive(Clone, PartialEq, Eq)]
pub struct X25519KeyPair {
    pub secret_key: [u8; X25519_KEY_LENGTH],
    pub public_key: [u8; X25519_KEY_LENGTH],
}

/// A key pair for signing.
#[derive(Clone, PartialEq, Eq)]
pub struct Ed25519KeyPair {
    pub secret_key: [u8; ED25519_KEY_LENGTH],
    pub public_key: [u8; ED25519_KEY_LENGTH],
}

fn public_half(name: &str, public_key: &[u8], formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter
        .debug_struct(name)
        .field("public_key", &bytes_to_hex(public_key))
        .finish_non_exhaustive()
}

/// Leaves the secret out, so it cannot reach a log.
impl fmt::Debug for X25519KeyPair {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        public_half("X25519KeyPair", &self.public_key, formatter)
    }
}

/// Leaves the secret out, so it cannot reach a log.
impl fmt::Debug for Ed25519KeyPair {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        public_half("Ed25519KeyPair", &self.public_key, formatter)
    }
}

impl X25519KeyPair {
    #[must_use]
    pub fn from_secret_key(secret_key: [u8; X25519_KEY_LENGTH]) -> Self {
        Self {
            secret_key,
            public_key: x25519(secret_key, X25519_BASEPOINT_BYTES),
        }
    }

    /// # Errors
    /// When there are no random bytes.
    pub fn generate(random: &dyn RandomSource) -> Result<Self, CryptoError> {
        Ok(Self::from_secret_key(random_array(random)?))
    }
}

impl Ed25519KeyPair {
    #[must_use]
    pub fn from_secret_key(secret_key: [u8; ED25519_KEY_LENGTH]) -> Self {
        Self {
            secret_key,
            public_key: SigningKey::from_bytes(&secret_key)
                .verifying_key()
                .to_bytes(),
        }
    }

    /// # Errors
    /// When there are no random bytes.
    pub fn generate(random: &dyn RandomSource) -> Result<Self, CryptoError> {
        Ok(Self::from_secret_key(random_array(random)?))
    }
}

/// # Errors
/// When the key is not 32 bytes.
pub fn x25519_public_key_from(secret_key: &[u8]) -> Result<[u8; X25519_KEY_LENGTH], CryptoError> {
    Ok(X25519KeyPair::from_secret_key(exact_length(secret_key, "x25519 secret key")?).public_key)
}

/// The secret both sides reach from their own secret key and the other's public key.
///
/// # Errors
/// When a key is not 32 bytes, or the public key is one that gives everyone the same secret.
pub fn x25519_shared_secret(secret_key: &[u8], public_key: &[u8]) -> Result<[u8; 32], CryptoError> {
    let secret_key = exact_length(secret_key, "x25519 secret key")?;
    let public_key = exact_length(public_key, "x25519 public key")?;
    let shared = x25519(secret_key, public_key);
    if shared == [0; 32] {
        return Err(CryptoError::InvalidPublicKey);
    }
    Ok(shared)
}

/// # Errors
/// When the key is not 32 bytes.
pub fn ed25519_sign(
    message: &[u8],
    secret_key: &[u8],
) -> Result<[u8; ED25519_SIGNATURE_LENGTH], CryptoError> {
    let secret_key = exact_length(secret_key, "ed25519 secret key")?;
    Ok(SigningKey::from_bytes(&secret_key).sign(message).to_bytes())
}

/// Whether `public_key` signed `message`. A key or signature that is no point on the curve is a no.
///
/// The original's library multiplies by the curve's cofactor (ZIP 215), and this one does not, so a key or a
/// signature built by hand can pass there and fail here. One made by signing gets the same answer from both,
/// and the desktop checks only the roster file it signs itself.
///
/// # Errors
/// When the signature is not 64 bytes, or the key not 32.
pub fn ed25519_verify(
    signature: &[u8],
    message: &[u8],
    public_key: &[u8],
) -> Result<bool, CryptoError> {
    let signature = Signature::from_bytes(&exact_length(signature, "ed25519 signature")?);
    let public_key = exact_length(public_key, "ed25519 public key")?;
    Ok(VerifyingKey::from_bytes(&public_key)
        .is_ok_and(|key| key.verify(message, &signature).is_ok()))
}

/// A key of its own for one purpose, from a secret used for several. Each purpose has its own label, so
/// no two ever get the same key.
#[must_use]
pub fn derive_labeled_key<const N: usize>(secret: &[u8], label: &str) -> [u8; N] {
    const {
        assert!(N <= 255 * 32, "HKDF gives at most 255 blocks");
    }
    let mut key = [0; N];
    // `expand` fails only past the limit asserted above.
    let _ = SimpleHkdf::<Blake2s256>::new(Some(secret), &[]).expand(label.as_bytes(), &mut key);
    key
}

/// The handshake's nonce: 32 zero bits, then the counter, low byte first.
fn chacha_nonce(counter: u64) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&counter.to_le_bytes());
    nonce
}

const fn payload<'a>(associated_data: &'a [u8], message: &'a [u8]) -> Payload<'a, 'a> {
    Payload {
        msg: message,
        aad: associated_data,
    }
}

fn seal<C: Aead>(
    cipher: &C,
    nonce: &chacha20poly1305::aead::Nonce<C>,
    associated_data: &[u8],
    message: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    cipher
        .encrypt(nonce, payload(associated_data, message))
        .map_err(|_| CryptoError::MessageTooLong)
}

fn open<C: Aead>(
    cipher: &C,
    nonce: &chacha20poly1305::aead::Nonce<C>,
    associated_data: &[u8],
    message: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if message.len() < AEAD_TAG_LENGTH {
        return Err(CryptoError::ShortCiphertext);
    }
    cipher
        .decrypt(nonce, payload(associated_data, message))
        .map_err(|_| CryptoError::InvalidTag)
}

/// ChaCha20-Poly1305 with a counter for a nonce, as the Noise handshake uses it.
///
/// # Errors
/// When the message is over 256 GiB.
pub fn aead_encrypt(
    key: &[u8; AEAD_KEY_LENGTH],
    counter: u64,
    associated_data: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    seal(
        &ChaCha20Poly1305::new(key.into()),
        &chacha_nonce(counter).into(),
        associated_data,
        plaintext,
    )
}

/// # Errors
/// When the message was not sealed under this key, counter and associated data.
pub fn aead_decrypt(
    key: &[u8; AEAD_KEY_LENGTH],
    counter: u64,
    associated_data: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    open(
        &ChaCha20Poly1305::new(key.into()),
        &chacha_nonce(counter).into(),
        associated_data,
        ciphertext,
    )
}

/// XChaCha20-Poly1305, whose nonce is long enough to pick at random.
///
/// # Errors
/// When the message is over 256 GiB.
pub fn xaead_encrypt(
    key: &[u8; AEAD_KEY_LENGTH],
    nonce: &[u8; XCHACHA_NONCE_LENGTH],
    associated_data: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    seal(
        &XChaCha20Poly1305::new(key.into()),
        nonce.into(),
        associated_data,
        plaintext,
    )
}

/// # Errors
/// When the message was not sealed under this key, nonce and associated data.
pub fn xaead_decrypt(
    key: &[u8; AEAD_KEY_LENGTH],
    nonce: &[u8; XCHACHA_NONCE_LENGTH],
    associated_data: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    open(
        &XChaCha20Poly1305::new(key.into()),
        nonce.into(),
        associated_data,
        ciphertext,
    )
}

/// Bytes as lowercase hex.
#[must_use]
pub fn bytes_to_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut hex, byte| {
            // Writing to a `String` cannot fail.
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// Hex as bytes, in either case.
///
/// # Errors
/// When a digit is left over, or a character is not hex. Positions count UTF-16 units, as in the
/// original.
pub fn hex_to_bytes(hex: &str) -> Result<Vec<u8>, CryptoError> {
    let units: Vec<u16> = hex.encode_utf16().collect();
    if units.len() % 2 == 1 {
        return Err(CryptoError::HexLength(units.len()));
    }
    let digit =
        |unit: u16| char::from_u32(unit.into()).and_then(|character| character.to_digit(16));
    units
        .chunks_exact(2)
        .enumerate()
        .map(|(at, pair)| {
            digit(pair[0])
                .zip(digit(pair[1]))
                .and_then(|(high, low)| u8::try_from(high * 16 + low).ok())
                .ok_or_else(|| CryptoError::HexCharacter {
                    pair: String::from_utf16_lossy(pair),
                    index: at * 2,
                })
        })
        .collect()
}
