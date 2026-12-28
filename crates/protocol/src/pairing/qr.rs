//! What the pairing QR code holds.
//!
//! It only starts the pairing: the desktop's public key, a token that works once and not for long, the
//! relay's address and the protocol version. Anyone can make one, so every part has a size limit.

use std::fmt;

use crate::crypto::primitives::X25519_KEY_LENGTH;
use crate::pairing::relay_address::MAX_RELAY_ADDRESS_LENGTH;
use crate::wire::base64url::{Base64UrlError, base64_url_decode, base64_url_encode};
use crate::wire::json_value::decode_text;

pub const PAIRING_URI_SCHEME: &str = "kangentic-pair";
pub const PAIRING_TOKEN_LENGTH: usize = 32;

const PAYLOAD_VERSION: u8 = 1;
const MAX_PAYLOAD_LENGTH: usize = 4096;
const LENGTH_PREFIX: usize = 4;

#[derive(Clone, PartialEq, Eq)]
pub struct PairingQrPayload {
    pub desktop_static_public_key: [u8; X25519_KEY_LENGTH],
    pub pairing_token: [u8; PAIRING_TOKEN_LENGTH],
    pub relay_address: String,
    /// ISO 8601, for the phone to show. The desktop is what refuses a late token.
    pub expires_at: String,
    /// Lets the phone name a version difference before it tries. The handshake is what refuses one.
    pub protocol_version: String,
}

/// Leaves the token out, so it cannot reach a log.
impl fmt::Debug for PairingQrPayload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PairingQrPayload")
            .field("desktop_static_public_key", &self.desktop_static_public_key)
            .field("relay_address", &self.relay_address)
            .field("expires_at", &self.expires_at)
            .field("protocol_version", &self.protocol_version)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairingQrError {
    #[error("relayAddress exceeds {MAX_RELAY_ADDRESS_LENGTH} bytes")]
    RelayAddressTooLong,
    #[error("Pairing QR payload exceeds {MAX_PAYLOAD_LENGTH} bytes")]
    TooLargeToEncode,
    #[error("Not a kangentic pairing URI")]
    WrongScheme,
    #[error("Pairing QR payload is too large")]
    TooLarge,
    #[error("Pairing QR payload is too short")]
    TooShort,
    #[error(transparent)]
    Base64(#[from] Base64UrlError),
    #[error("Unsupported pairing QR payload version: {0}")]
    UnsupportedVersion(u8),
    #[error("Pairing QR payload has an invalid {0} length")]
    InvalidLength(&'static str),
    #[error("Pairing QR payload is missing {0}")]
    Missing(&'static str),
}

fn push_text(body: &mut Vec<u8>, text: &str) -> Result<(), PairingQrError> {
    let length = u32::try_from(text.len()).map_err(|_| PairingQrError::TooLargeToEncode)?;
    body.extend_from_slice(&length.to_be_bytes());
    body.extend_from_slice(text.as_bytes());
    Ok(())
}

/// The text the QR code shows.
///
/// # Errors
/// When the relay address or the whole payload is too long.
pub fn encode_pairing_qr_payload(payload: &PairingQrPayload) -> Result<String, PairingQrError> {
    if payload.relay_address.len() > MAX_RELAY_ADDRESS_LENGTH {
        return Err(PairingQrError::RelayAddressTooLong);
    }
    let mut body = vec![PAYLOAD_VERSION];
    body.extend_from_slice(&payload.desktop_static_public_key);
    body.extend_from_slice(&payload.pairing_token);
    push_text(&mut body, &payload.relay_address)?;
    push_text(&mut body, &payload.expires_at)?;
    push_text(&mut body, &payload.protocol_version)?;
    if body.len() > MAX_PAYLOAD_LENGTH {
        return Err(PairingQrError::TooLargeToEncode);
    }
    Ok(format!(
        "{PAIRING_URI_SCHEME}://{}",
        base64_url_encode(&body)
    ))
}

/// Takes a text off the front of `rest`: its length, then its bytes.
fn take_text(
    rest: &mut &[u8],
    limit: usize,
    no_length: PairingQrError,
    name: &'static str,
) -> Result<String, PairingQrError> {
    let (prefix, after) = rest.split_first_chunk::<LENGTH_PREFIX>().ok_or(no_length)?;
    let invalid = PairingQrError::InvalidLength(name);
    let Ok(length) = usize::try_from(u32::from_be_bytes(*prefix)) else {
        return Err(invalid);
    };
    if length > limit {
        return Err(invalid);
    }
    let (text, after) = after.split_at_checked(length).ok_or(invalid)?;
    *rest = after;
    Ok(decode_text(text).into_owned())
}

/// Reads the text of a scanned QR code. Bytes after the last part are ignored.
///
/// # Errors
/// When it is not a pairing code, or a part is missing, too long or cut short.
pub fn decode_pairing_qr_payload(uri: &str) -> Result<PairingQrPayload, PairingQrError> {
    let encoded = uri
        .strip_prefix(PAIRING_URI_SCHEME)
        .and_then(|rest| rest.strip_prefix("://"))
        .ok_or(PairingQrError::WrongScheme)?;
    if encoded.encode_utf16().count() > MAX_PAYLOAD_LENGTH * 2 {
        return Err(PairingQrError::TooLarge);
    }
    let body = base64_url_decode(encoded)?;
    if body.len() > MAX_PAYLOAD_LENGTH {
        return Err(PairingQrError::TooLarge);
    }
    if body.len() < 1 + X25519_KEY_LENGTH + PAIRING_TOKEN_LENGTH + LENGTH_PREFIX {
        return Err(PairingQrError::TooShort);
    }
    let (version, rest) = body.split_first().ok_or(PairingQrError::TooShort)?;
    if *version != PAYLOAD_VERSION {
        return Err(PairingQrError::UnsupportedVersion(*version));
    }
    let (public_key, rest) = rest
        .split_first_chunk::<X25519_KEY_LENGTH>()
        .ok_or(PairingQrError::TooShort)?;
    let (token, mut rest) = rest
        .split_first_chunk::<PAIRING_TOKEN_LENGTH>()
        .ok_or(PairingQrError::TooShort)?;
    Ok(PairingQrPayload {
        desktop_static_public_key: *public_key,
        pairing_token: *token,
        relay_address: take_text(
            &mut rest,
            MAX_RELAY_ADDRESS_LENGTH,
            PairingQrError::TooShort,
            "relay address",
        )?,
        expires_at: take_text(
            &mut rest,
            MAX_PAYLOAD_LENGTH,
            PairingQrError::Missing("an expiresAt length"),
            "expiresAt",
        )?,
        protocol_version: take_text(
            &mut rest,
            MAX_PAYLOAD_LENGTH,
            PairingQrError::Missing("a protocol version"),
            "protocolVersion",
        )?,
    })
}
