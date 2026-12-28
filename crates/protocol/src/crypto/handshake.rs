//! The two handshakes: one to pair a phone, and one at the start of every session after that.
//!
//! `snow` runs both. Three things are wrapped around its parts:
//!
//! - The message keys come from the handshake's chaining key, which `snow` keeps to itself. Its hash is
//!   handed that key, so [`WatchedHash`] writes it down.
//! - `snow` accepts a public key that gives everyone the same secret. The original refuses it, and so does
//!   [`CheckedDh`].
//! - `snow` rewinds after a message it cannot read, and takes another. The original does not, and the
//!   desktop counts on it: a frame that fails has used that handshake up.

use std::sync::{Arc, Mutex, PoisonError};

use snow::params::{CipherChoice, DHChoice, HashChoice};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::types::{Cipher, Dh, Hash, Random};

use super::CryptoError;
use super::cipher_state::CipherState;
use super::primitives::{AEAD_TAG_LENGTH, X25519_KEY_LENGTH, X25519KeyPair};
use super::random::RandomSource;
use crate::version::encode_protocol_version;

/// Both sides already know each other's static key.
const SESSION_PROTOCOL: &str = "Noise_KK_25519_ChaChaPoly_BLAKE2s";
/// The phone knows the desktop's static key from the QR code and sends its own. The pairing token is
/// mixed in first, so nothing opens for a peer without it.
const PAIRING_PROTOCOL: &str = "Noise_IKpsk0_25519_ChaChaPoly_BLAKE2s";

/// Room for everything a handshake message holds beside its payload: two keys and two tags.
const MESSAGE_OVERHEAD: usize = 2 * (X25519_KEY_LENGTH + AEAD_TAG_LENGTH);

/// What the last key derivation started from and gave. After the last message that is the chaining key,
/// and the key for each direction.
#[derive(Clone, Copy, Default)]
struct Derivation {
    chaining_key: [u8; 32],
    outputs: [[u8; 32]; 2],
}

type LastDerivation = Arc<Mutex<Derivation>>;

struct WatchedHash {
    hash: Box<dyn Hash>,
    last: LastDerivation,
}

fn first_32(bytes: &[u8]) -> [u8; 32] {
    bytes.first_chunk().copied().unwrap_or_default()
}

impl Hash for WatchedHash {
    fn name(&self) -> &'static str {
        self.hash.name()
    }
    fn block_len(&self) -> usize {
        self.hash.block_len()
    }
    fn hash_len(&self) -> usize {
        self.hash.hash_len()
    }
    fn reset(&mut self) {
        self.hash.reset();
    }
    fn input(&mut self, data: &[u8]) {
        self.hash.input(data);
    }
    fn result(&mut self, out: &mut [u8]) {
        self.hash.result(out);
    }
    fn hkdf(
        &mut self,
        chaining_key: &[u8],
        input_key_material: &[u8],
        outputs: usize,
        out1: &mut [u8],
        out2: &mut [u8],
        out3: &mut [u8],
    ) {
        self.hash
            .hkdf(chaining_key, input_key_material, outputs, out1, out2, out3);
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Derivation {
            chaining_key: first_32(chaining_key),
            outputs: [first_32(out1), first_32(out2)],
        };
    }
}

struct CheckedDh(Box<dyn Dh>);

impl Dh for CheckedDh {
    fn name(&self) -> &'static str {
        self.0.name()
    }
    fn pub_len(&self) -> usize {
        self.0.pub_len()
    }
    fn priv_len(&self) -> usize {
        self.0.priv_len()
    }
    fn set(&mut self, private_key: &[u8]) {
        self.0.set(private_key);
    }
    fn generate(&mut self, random: &mut dyn Random) -> Result<(), snow::Error> {
        self.0.generate(random)
    }
    fn pubkey(&self) -> &[u8] {
        self.0.pubkey()
    }
    fn privkey(&self) -> &[u8] {
        self.0.privkey()
    }
    fn dh(&self, public_key: &[u8], out: &mut [u8]) -> Result<(), snow::Error> {
        self.0.dh(public_key, out)?;
        if first_32(out) == [0; 32] {
            return Err(snow::Error::Dh);
        }
        Ok(())
    }
}

struct SuppliedRandom(Arc<dyn RandomSource>);

impl Random for SuppliedRandom {
    fn try_fill_bytes(&mut self, bytes: &mut [u8]) -> Result<(), snow::Error> {
        self.0.fill(bytes).map_err(|_| snow::Error::Rng)
    }
}

struct Resolver {
    random: Arc<dyn RandomSource>,
    last: LastDerivation,
}

impl CryptoResolver for Resolver {
    fn resolve_rng(&self) -> Option<Box<dyn Random>> {
        Some(Box::new(SuppliedRandom(Arc::clone(&self.random))))
    }
    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn Dh>> {
        Some(Box::new(CheckedDh(DefaultResolver.resolve_dh(choice)?)))
    }
    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn Hash>> {
        Some(Box::new(WatchedHash {
            hash: DefaultResolver.resolve_hash(choice)?,
            last: Arc::clone(&self.last),
        }))
    }
    fn resolve_cipher(&self, choice: &CipherChoice) -> Option<Box<dyn Cipher>> {
        DefaultResolver.resolve_cipher(choice)
    }
}

/// What a finished handshake leaves behind.
pub struct FinishedHandshake {
    /// Carries what the side that started the handshake sends.
    pub initiator_to_responder: CipherState,
    pub responder_to_initiator: CipherState,
    /// Where the keys of the messages that follow come from. See
    /// [`derive_secretstream_pair`](super::secretstream::derive_secretstream_pair).
    pub chaining_key: [u8; 32],
}

/// One side of a handshake: two messages, one each way.
///
/// Any failure uses it up. Start a new one for the next try. The hash and the other side's key say nothing
/// after a failure, and can differ from what the original has then.
pub struct Handshake {
    noise: snow::HandshakeState,
    protocol: &'static str,
    last: LastDerivation,
    failed: bool,
    keys_taken: bool,
}

struct Setup<'a> {
    protocol: &'static str,
    initiator: bool,
    local_static: &'a X25519KeyPair,
    remote_static: Option<&'a [u8; X25519_KEY_LENGTH]>,
    pairing_token: Option<&'a [u8; 32]>,
    protocol_version: &'a str,
}

fn setup_error(error: impl std::fmt::Display) -> CryptoError {
    CryptoError::Handshake(error.to_string())
}

impl Handshake {
    fn new(setup: &Setup<'_>, random: Arc<dyn RandomSource>) -> Result<Self, CryptoError> {
        let last = LastDerivation::default();
        let resolver = Resolver {
            random,
            last: Arc::clone(&last),
        };
        let prologue = encode_protocol_version(setup.protocol_version);
        let parameters = setup.protocol.parse().map_err(setup_error)?;
        let mut builder = snow::Builder::with_resolver(parameters, Box::new(resolver))
            .local_private_key(&setup.local_static.secret_key)
            .and_then(|builder| builder.prologue(&prologue))
            .map_err(setup_error)?;
        if let Some(remote_static) = setup.remote_static {
            builder = builder
                .remote_public_key(remote_static)
                .map_err(setup_error)?;
        }
        if let Some(pairing_token) = setup.pairing_token {
            builder = builder.psk(0, pairing_token).map_err(setup_error)?;
        }
        let noise = if setup.initiator {
            builder.build_initiator()
        } else {
            builder.build_responder()
        };
        Ok(Self {
            noise: noise.map_err(setup_error)?,
            protocol: setup.protocol,
            last,
            failed: false,
            keys_taken: false,
        })
    }

    /// Whether another message can be written or read.
    fn check_open(&self) -> Result<(), CryptoError> {
        if self.failed || self.noise.is_handshake_finished() {
            return Err(CryptoError::NoMoreMessages);
        }
        Ok(())
    }

    /// Writes the next message, with `payload` sealed inside.
    ///
    /// # Errors
    /// When it is the other side's turn, the handshake is over, or the payload does not fit the 65,535
    /// bytes a handshake message may have.
    pub fn write_message(&mut self, payload: &[u8]) -> Result<Vec<u8>, CryptoError> {
        self.check_open()?;
        let mut message = vec![0; payload.len() + MESSAGE_OVERHEAD];
        match self.noise.write_message(payload, &mut message) {
            Ok(length) => {
                message.truncate(length);
                Ok(message)
            }
            Err(error) => {
                self.failed = true;
                Err(match error {
                    // What the original's first missing key is when it writes out of turn.
                    snow::Error::State(_) => CryptoError::RemoteKeyMissing("re"),
                    snow::Error::Dh => CryptoError::InvalidPublicKey,
                    snow::Error::Input => CryptoError::MessageTooLong,
                    other => setup_error(other),
                })
            }
        }
    }

    /// Reads the other side's message and returns the payload sealed inside it.
    ///
    /// # Errors
    /// When the message was not written for this handshake: another key, token, version or turn, or a
    /// changed byte.
    pub fn read_message(&mut self, message: &[u8]) -> Result<Vec<u8>, CryptoError> {
        self.check_open()?;
        let mut payload = vec![0; message.len()];
        match self.noise.read_message(message, &mut payload) {
            Ok(length) => {
                payload.truncate(length);
                Ok(payload)
            }
            Err(error) => {
                self.failed = true;
                Err(match error {
                    // What the original's first missing key is when it reads out of turn.
                    snow::Error::State(_) => CryptoError::LocalKeyMissing("e"),
                    snow::Error::Dh => CryptoError::InvalidPublicKey,
                    snow::Error::Decrypt | snow::Error::Input => {
                        self.unreadable_message_error(message.len())
                    }
                    other => setup_error(other),
                })
            }
        }
    }

    /// The original cuts a short message into short pieces and fails on the first that is too short to
    /// use, so the length says which error it gives. Only a message with a second fault can differ: a
    /// static key that does not open, in front of a payload that is too short.
    fn unreadable_message_error(&self, length: usize) -> CryptoError {
        let Some(mut left) = length.checked_sub(X25519_KEY_LENGTH) else {
            return CryptoError::Length {
                label: "x25519 public key",
                expected: X25519_KEY_LENGTH,
                got: length,
            };
        };
        if self.reads_static_key() && left >= AEAD_TAG_LENGTH {
            match left.checked_sub(X25519_KEY_LENGTH + AEAD_TAG_LENGTH) {
                Some(payload) => left = payload,
                None => return CryptoError::InvalidTag,
            }
        }
        if left < AEAD_TAG_LENGTH {
            CryptoError::ShortCiphertext
        } else {
            CryptoError::InvalidTag
        }
    }

    /// Whether the message being read carries the phone's sealed static key.
    fn reads_static_key(&self) -> bool {
        self.protocol == PAIRING_PROTOCOL && !self.noise.is_initiator()
    }

    /// Everything both sides said, as one hash. Both sides have the same one, unless somebody in the
    /// middle spoke to each of them.
    #[must_use]
    pub fn handshake_hash(&self) -> [u8; 32] {
        first_32(self.noise.get_handshake_hash())
    }

    /// The other side's static key: known from the start, or learned from its pairing message.
    #[must_use]
    pub fn remote_static_key(&self) -> Option<[u8; X25519_KEY_LENGTH]> {
        self.noise.get_remote_static()?.try_into().ok()
    }

    /// The keys, once both messages are through. They are given out once, because two copies would seal two
    /// messages under one nonce.
    #[must_use]
    pub fn take_finished(&mut self) -> Option<FinishedHandshake> {
        if self.failed || self.keys_taken || !self.noise.is_handshake_finished() {
            return None;
        }
        self.keys_taken = true;
        let Derivation {
            chaining_key,
            outputs: [initiator_to_responder, responder_to_initiator],
        } = *self.last.lock().unwrap_or_else(PoisonError::into_inner);
        Some(FinishedHandshake {
            initiator_to_responder: CipherState::new(initiator_to_responder),
            responder_to_initiator: CipherState::new(responder_to_initiator),
            chaining_key,
        })
    }
}

/// The handshake that starts every session between a paired phone and the desktop.
pub struct SessionHandshakeOptions<'a> {
    pub initiator: bool,
    pub local_static: &'a X25519KeyPair,
    /// The peer's static key, from the signed roster.
    pub remote_static: &'a [u8; X25519_KEY_LENGTH],
    /// [`PROTOCOL_VERSION`](crate::version::PROTOCOL_VERSION), outside a test.
    pub protocol_version: &'a str,
}

/// # Errors
/// Only when the handshake library refuses the setup, which is a bug here.
pub fn create_session_handshake(
    options: &SessionHandshakeOptions<'_>,
    random: Arc<dyn RandomSource>,
) -> Result<Handshake, CryptoError> {
    let setup = Setup {
        protocol: SESSION_PROTOCOL,
        initiator: options.initiator,
        local_static: options.local_static,
        remote_static: Some(options.remote_static),
        pairing_token: None,
        protocol_version: options.protocol_version,
    };
    Handshake::new(&setup, random)
}

/// The phone's side of pairing.
pub struct PairingInitiatorOptions<'a> {
    pub local_static: &'a X25519KeyPair,
    /// The desktop's static key, from the QR code.
    pub remote_static: &'a [u8; X25519_KEY_LENGTH],
    /// The QR code's token, good for one pairing.
    pub pairing_token: &'a [u8; 32],
    /// [`PROTOCOL_VERSION`](crate::version::PROTOCOL_VERSION), outside a test.
    pub protocol_version: &'a str,
}

/// # Errors
/// Only when the handshake library refuses the setup, which is a bug here.
pub fn create_pairing_initiator_handshake(
    options: &PairingInitiatorOptions<'_>,
    random: Arc<dyn RandomSource>,
) -> Result<Handshake, CryptoError> {
    let setup = Setup {
        protocol: PAIRING_PROTOCOL,
        initiator: true,
        local_static: options.local_static,
        remote_static: Some(options.remote_static),
        pairing_token: Some(options.pairing_token),
        protocol_version: options.protocol_version,
    };
    Handshake::new(&setup, random)
}

/// The desktop's side of pairing.
pub struct PairingResponderOptions<'a> {
    /// The key pair whose public half the QR code shows.
    pub local_static: &'a X25519KeyPair,
    pub pairing_token: &'a [u8; 32],
    /// [`PROTOCOL_VERSION`](crate::version::PROTOCOL_VERSION), outside a test.
    pub protocol_version: &'a str,
}

/// # Errors
/// Only when the handshake library refuses the setup, which is a bug here.
pub fn create_pairing_responder_handshake(
    options: &PairingResponderOptions<'_>,
    random: Arc<dyn RandomSource>,
) -> Result<Handshake, CryptoError> {
    let setup = Setup {
        protocol: PAIRING_PROTOCOL,
        initiator: false,
        local_static: options.local_static,
        remote_static: None,
        pairing_token: Some(options.pairing_token),
        protocol_version: options.protocol_version,
    };
    Handshake::new(&setup, random)
}
